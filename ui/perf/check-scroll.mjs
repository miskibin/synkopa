// Check composited frames during real wheel input. A red/green/blue clip on every other bar
// gives two independent references in the shipped UI: the track stripe and the ruler ticks.
// Run from ui with "node perf/check-scroll.mjs". PERF_CHROME can select a local Chromium.
import { writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { generate } from './gen.mjs';
import { App } from './lib/app.mjs';
import { launch } from './lib/browser.mjs';
import { buildUi, previewUi } from './lib/serve.mjs';

const ui = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const out = resolve(ui, 'perf/.cache/dist-scroll');
const project = generate('large');
const colors = ['#ff2020', '#20ff20', '#2020ff'];
project.loop = null;
project.patterns = colors.map((color, i) => ({ ...project.patterns[i], color, name: 'Bar', len: 4, notes: [] }));
const template = project.clips.find(c => c.kind === 'pat');
project.clips = [];
project.tracks.forEach((track, i) => {
  const pattern = project.patterns[i % colors.length];
  Object.assign(track, { h: 46 + i % 3 * 8, color: pattern.color, muted: false, solo: false });
  for (let j = 0; j < 35; j++) project.clips.push({ ...template, id: project.nextId++, track: i, ref: pattern.id, start: j * 8, len: 4, offset: 0, muted: false });
});

// Runs in a separate page after the gesture. Reading pixels never slows the app's wheel handler.
async function inspect({ png, bounds }) {
  const image = new Image();
  image.src = 'data:image/png;base64,' + png;
  await image.decode();
  const g = new OffscreenCanvas(image.width, image.height).getContext('2d');
  g.drawImage(image, 0, 0);
  const bytes = g.getImageData(0, 0, image.width, image.height).data;
  const { left, right, top, bottom, stripe, ruler } = bounds;
  const pixel = (x, y) => 4 * (y * image.width + x);
  const primary = (x, y, minRange) => {
    const k = pixel(x, y), r = bytes[k], g = bytes[k + 1], b = bytes[k + 2];
    return Math.max(r, g, b) - Math.min(r, g, b) < minRange ? -1 : r > g && r > b ? 0 : g > b ? 1 : 2;
  };
  const ticks = [];
  for (let x = left; x < right; x++) {
    // At this height only bar lines stand out against the plain ruler background.
    if (bytes[pixel(x, ruler)] > 80) ticks.push(x);
  }
  const centers = [];
  let from = top;
  for (let y = top + 1; y <= bottom; y++) {
    const channel = primary(stripe, from, 90);
    if (y < bottom && primary(stripe, y, 90) === channel) continue;
    if (channel >= 0 && y - from >= 30) centers.push([(from + y) >> 1, channel]);
    from = y;
  }
  if (ticks.length < 3 || centers.length < 2) throw Error('Ruler or track headers missing from frame');
  let worst = 0;
  for (const [y, ch] of centers) {
    // Check the whole bar interior. A narrow playhead or label can cross a sample, so use
    // a majority of five nearby pixels. Alternating bars must have opposite occupancy.
    const filled = x => [-4, -2, 0, 2, 4].filter(dx => primary(x + dx, y, 19) === ch).length >= 3;
    for (let i = 1; i < ticks.length - 1; i++) {
      const t = ticks[i];
      if (filled(t - 8) === filled(t + 8)) throw Error('Missing or misplaced clip at bar line x=' + t + ', y=' + y);
      const leftFilled = filled(t - 8);
      let edge = t - 7;
      while (edge <= t + 8 && filled(edge) === leftFilled) edge++;
      worst = Math.max(worst, Math.abs(edge - t));
      if (worst > 4) throw Error('Clip edge differs from the ruler by ' + worst + ' px at y=' + y);
      const mid = Math.round((t + ticks[i + 1]) / 2);
      if (filled(mid) !== filled(t + 8)) throw Error('Unexpected gap or stale pixels within a bar');
    }
  }
  return { worst, position: ticks.slice(0, 3).join(',') + '/' + centers.slice(0, 2).join(',') };
}

await buildUi(ui, out, { perfHook: true });
const server = await previewUi(ui, out);
const { browser } = await launch({ gpu: !process.argv.includes('--software') });
try {
  const app = new App(browser, {});
  await app.open(server.url, project);
  await app.ev(() => window.__perf.setU({ mixMin: true, mixView: false }));
  await app.frames(3);
  const bounds = await app.ev(() => {
    const rect = s => document.querySelector(s).getBoundingClientRect();
    const grid = rect('.gridArea'), sc = window.__perf.geom.scroll.getBoundingClientRect();
    return { left: Math.ceil(grid.left) + 12, right: Math.floor(sc.right) - 55, top: Math.ceil(grid.top),
      bottom: Math.floor(sc.bottom) - 25, stripe: Math.ceil(rect('.lane .stripe').left) + 1,
      ruler: Math.ceil(rect('.ruler:not(.tpstrip):not(.mkstrip)').top) + 2 };
  });
  const reader = await browser.newPage();
  const { page, cdp } = app;
  let frames = [];
  cdp.on('Page.screencastFrame', ({ data, sessionId }) => {
    frames.push(data);
    void cdp.send('Page.screencastFrameAck', { sessionId }).catch(() => {});
  });
  await page.mouse.move((bounds.left + bounds.right) / 2, (bounds.top + bounds.bottom) / 2);
  for (const mode of ['vertical', 'horizontal', 'zoom']) {
    frames = [];
    await cdp.send('Page.startScreencast', { format: 'png', everyNthFrame: 1 });
    if (mode === 'zoom') await page.keyboard.down('Control');
    for (const direction of [1, -1]) {
      for (let i = 0; i < 6; i++) {
        const d = direction * (mode === 'zoom' ? -100 : 120);
        await page.mouse.wheel(mode === 'horizontal' ? d : 0, mode === 'horizontal' ? 0 : d);
        await app.frame();
      }
    }
    if (mode === 'zoom') await page.keyboard.up('Control');
    await app.frames(3);
    await cdp.send('Page.stopScreencast');
    const captured = frames.slice(), positions = new Set();
    let worst = 0;
    for (const [i, png] of captured.entries()) {
      try {
        const r = await reader.evaluate(inspect, { png, bounds });
        positions.add(r.position); worst = Math.max(worst, r.worst);
      } catch (e) {
        const path = resolve(ui, 'perf/.cache', mode + '-frame-' + i + '.png');
        writeFileSync(path, Buffer.from(png, 'base64'));
        throw Error(mode + ' frame ' + i + ' (' + path + '): ' + e.message);
      }
    }
    if (positions.size < 3) throw Error(mode + ' did not capture enough distinct positions');
    console.log(mode + ': ' + captured.length + ' captured frames, ' + positions.size + ' positions, max edge error ' + worst + ' px');
  }
  if (app.errors.length) throw Error(app.errors.join('\n'));
} finally {
  await browser.close(); await server.close();
}
