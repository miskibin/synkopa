// Shorts video prototype renderer. Data comes from the `shorts_data` engine example (see README.md).
//   node render.mjs <data_dir> sections
//   node render.mjs <data_dir> stills <tpl,..> <bar,..>
//   node render.mjs <data_dir> video <tpl> <fromBar> <toBar>
// Templates: splitTop, playlist, object, cover, notes. Bars are 0-based. Output goes to <data_dir>/out.
import { createRequire } from 'node:module';
const { chromium } = createRequire(new URL('../../ui/package.json', import.meta.url))('@playwright/test');
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';

const dir = path.dirname(fileURLToPath(import.meta.url));
const types = { '.html': 'text/html', '.json': 'application/json', '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp' };
const dataDir = path.resolve(process.argv[2]);
const srv = http.createServer((q, r) => { const rel = decodeURIComponent(q.url.split('?')[0]); let f = path.join(dataDir, rel); if (!fs.existsSync(f)) f = path.join(dir, rel); if (!fs.existsSync(f)) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { 'content-type': types[path.extname(f)] ?? 'application/octet-stream' }); fs.createReadStream(f).pipe(r); }).listen(0);
const port = srv.address().port;
const b = await chromium.launch(); const pg = await b.newPage({ viewport: { width: 1080, height: 1920 } });
pg.on('console', m => console.log('page:', m.text())); pg.on('pageerror', e => console.log('ERR', e.message));
await pg.goto(`http://localhost:${port}/proto.html`); const info = await pg.evaluate(() => init());
const fps = info.fps, bpm = info.bpm, frameOf = bar => Math.round(bar * 4 * 60 / bpm * fps);
const [mode, a, b1, c1] = process.argv.slice(3);
fs.mkdirSync(path.join(dataDir, 'out'), { recursive: true });
if (mode === 'sections') console.log(JSON.stringify(info.sections));
if (mode === 'stills') for (const tpl of a.split(',')) for (const bar of b1.split(',')) {
  const url = await pg.evaluate(([t, f]) => { draw(t, f); return document.getElementById('c').toDataURL('image/png'); }, [tpl, frameOf(+bar)]);
  fs.writeFileSync(path.join(dataDir, 'out', `${tpl}-bar${bar}.png`), Buffer.from(url.split(',')[1], 'base64'));
}
if (mode === 'video') {
  const f0 = frameOf(+b1), f1 = frameOf(+c1), t0 = f0 / fps;
  const ff = spawn('ffmpeg', ['-y', '-loglevel', 'error', '-f', 'image2pipe', '-framerate', String(fps), '-c:v', 'mjpeg', '-i', '-', '-ss', String(t0), '-t', String((f1 - f0) / fps), '-i', path.join(dataDir, 'mix.wav'),
    '-map', '0:v', '-map', '1:a', '-c:v', 'libx264', '-preset', 'medium', '-crf', '20', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '192k', '-shortest', path.join(dataDir, 'out', `${a}.mp4`)], { stdio: ['pipe', 'inherit', 'inherit'] });
  for (let f = f0; f < f1; f++) {
    const url = await pg.evaluate(f => { draw(window.__tpl, f); return document.getElementById('c').toDataURL('image/jpeg', 0.93); }, (await pg.evaluate(t => window.__tpl = t, a), f));
    if (!ff.stdin.write(Buffer.from(url.split(',')[1], 'base64'))) await new Promise(r => ff.stdin.once('drain', r));
  }
  ff.stdin.end(); await new Promise(r => ff.on('close', r));
}
await b.close(); srv.close();
