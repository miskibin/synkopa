// Same 1080-unit composition and clocks as crates/video/src/scenes/lighthouse.rs.
// The lamp faces you on every downbeat, the bass raises the sea, the highs light the stars and
// the ship sails to the harbour over the length of the song.
import { T } from '../ui/theme';
import type { SceneLive, SceneOpts } from './backdropScenes';
import { disc, noise } from './trainScene';

const INK = '#070b16', PALE = '#dfe8f2', LAMP = '#ffd98a', SEA = '#1f7c8c';
const HORIZON = 600, LAMP_Y = 236, BEAM = 1500;

const tintOf = (o: SceneOpts) => (o.trackColors ? SEA : T.blue);
const lampOf = (o: SceneOpts) => (o.trackColors ? LAMP : T.blueHi);

// Glows and beams in unit coordinates, scaled into place, so one gradient per colour serves every frame.
const beams = new Map<string, CanvasGradient>(), glows = new Map<string, CanvasGradient>();
function gradient(g: CanvasRenderingContext2D, cache: Map<string, CanvasGradient>, col: string, mid: string): CanvasGradient {
  let gr = cache.get(col);
  if (!gr) {
    if (cache.size > 16) cache.clear();
    gr = cache === beams ? g.createLinearGradient(0, 0, 1, 0) : g.createRadialGradient(0, 0, 0, 0, 0, 1);
    gr.addColorStop(0, col + '8c');
    gr.addColorStop(0.4, col + mid);
    gr.addColorStop(1, col + '00');
    cache.set(col, gr);
  }
  return gr;
}

function glow(g: CanvasRenderingContext2D, x: number, y: number, rx: number, ry: number, col: string, a: number) {
  if (a <= 0.003) return;
  g.save();
  g.translate(x, y);
  g.scale(rx, ry);
  g.globalAlpha = Math.min(1, a);
  g.fillStyle = gradient(g, glows, col, '33');
  disc(g, 0, 0, 1);
  g.restore();
}

/** How much of the sea's colour each row of the swell keeps, back to front. */
const ROWS = [0.36, 0.25, 0.17, 0.12, 0.08, 0.05];
let rowTint = '', rowCols: string[] = [];
function rowColours(tint: string): string[] {
  if (tint !== rowTint) {
    const ch = (hex: string, at: number) => parseInt(hex.slice(at, at + 2), 16);
    rowTint = tint;
    rowCols = ROWS.map(k => `rgb(${[1, 3, 5].map(at => Math.round(ch(INK, at) + (ch(tint, at) - ch(INK, at)) * k)).join()})`);
  }
  return rowCols;
}
const rowY = (i: number) => HORIZON + 28 + i * 34 + i * i * 9;
const rowAmp = (i: number, low: number) => (3 + i * 4) * (0.6 + 2 * low);

/** The beam at `angle`: `facing` 1 points at you, -1 out to sea. */
function beam(g: CanvasRenderingContext2D, x: number, angle: number, col: string, a: number) {
  const side = Math.cos(angle), facing = Math.sin(angle);
  if (Math.abs(side) < 0.02) return;
  const spread = 70 + 130 * Math.max(0, facing), drop = 60 + facing * 150;
  g.save();
  g.translate(x, LAMP_Y);
  g.scale(side * BEAM, 1);
  g.globalAlpha = Math.min(1, a * (0.7 + 0.3 * facing));
  g.fillStyle = gradient(g, beams, col, '40');
  g.beginPath();
  g.moveTo(0, -7); g.lineTo(1, drop - spread); g.lineTo(1, drop + spread); g.lineTo(0, 7);
  g.fill();
  g.restore();
}

// Sky, moon, stars, the far coast and still water are cached by the backdrop layer.
export function lighthouseStatic(g: CanvasRenderingContext2D, width: number, h: number, o: SceneOpts) {
  const scale = h / 1080, w = width / scale, tint = tintOf(o);
  g.save();
  g.scale(scale, scale);
  g.fillStyle = INK;
  g.fillRect(0, 0, w, 1080);
  const sky = g.createLinearGradient(0, 0, 0, HORIZON);
  sky.addColorStop(0, tint + '0a');
  sky.addColorStop(0.55, tint + '46');
  sky.addColorStop(1, tint + 'd2');
  g.fillStyle = sky;
  g.fillRect(0, 0, w, HORIZON);
  g.fillStyle = PALE;
  for (let i = 1; i <= 140; i++) {
    g.globalAlpha = 0.15 + 0.4 * noise(i * 7);
    disc(g, noise(i) * w, noise(i * 31) * 470, 0.8 + noise(i * 13));
  }
  const moon = w * 0.26;
  glow(g, moon, 190, 330, 330, PALE, 0.5);
  g.fillStyle = PALE;
  g.globalAlpha = 0.95;
  disc(g, moon, 190, 58);
  g.fillStyle = tint;
  g.globalAlpha = 0.18;
  disc(g, moon - 18, 178, 13); disc(g, moon + 16, 204, 18); disc(g, moon + 14, 166, 7);
  // the far coast
  g.fillStyle = INK;
  g.globalAlpha = 0.45;
  g.beginPath();
  g.moveTo(0, HORIZON);
  for (let x = 0; x <= w * 0.5; x += 30) g.lineTo(x, HORIZON - (26 + 30 * noise(x + 5)) * (1 - x / (w * 0.5)));
  g.lineTo(w * 0.5, HORIZON);
  g.fill();
  g.globalAlpha = 1;
  const sea = g.createLinearGradient(0, HORIZON, 0, 1080);
  sea.addColorStop(0, tint + '96');
  sea.addColorStop(1, tint + '28');
  g.fillStyle = sea;
  g.fillRect(0, HORIZON, w, 1080 - HORIZON);
  g.restore();
}

function ship(g: CanvasRenderingContext2D, x: number, y: number, lamp: string) {
  g.fillStyle = INK;
  g.beginPath();
  g.moveTo(x - 62, y - 17); g.lineTo(x + 70, y - 20); g.lineTo(x + 54, y + 5); g.lineTo(x - 52, y + 5);
  g.fill();
  g.fillRect(x - 46, y - 36, 62, 20);
  g.fillRect(x - 34, y - 50, 32, 15);
  g.fillRect(x - 12, y - 68, 12, 20);
  g.fillRect(x + 36, y - 62, 3, 44);
  g.fillStyle = lamp;
  for (let i = 0; i < 5; i++) g.fillRect(x - 40 + i * 11, y - 30, 6, 6);
  disc(g, x + 37.5, y - 63, 3.5);
}

function tower(g: CanvasRenderingContext2D, x: number, w: number, stripe: string, lamp: string) {
  g.fillStyle = INK;
  g.beginPath();
  g.moveTo(x - 250, 790); g.lineTo(x - 196, 662); g.lineTo(x - 142, 612); g.lineTo(x - 118, 560); g.lineTo(x - 62, 522);
  g.lineTo(x + 74, 514); g.lineTo(x + 150, 548); g.lineTo(Math.max(w, x + 160) + 10, 578); g.lineTo(Math.max(w, x + 160) + 10, 790);
  g.fill();
  // the keeper's house
  g.fillRect(x + 52, 474, 84, 48);
  g.beginPath(); g.moveTo(x + 44, 476); g.lineTo(x + 94, 446); g.lineTo(x + 144, 476); g.fill();
  g.fillStyle = lamp;
  g.fillRect(x + 70, 490, 12, 14); g.fillRect(x + 104, 490, 12, 14);
  // five bands from the rock to the gallery, narrowing
  for (let i = 0; i < 5; i++) {
    const y0 = 522 - i * 50, y1 = y0 - 50, a = 36 - i * 2.6, b = a - 2.6;
    g.fillStyle = i % 2 ? stripe : '#aab6c6';
    g.beginPath(); g.moveTo(x - a, y0); g.lineTo(x + a, y0); g.lineTo(x + b, y1); g.lineTo(x - b, y1); g.fill();
    // the side turned from the moon
    g.fillStyle = INK;
    g.globalAlpha = 0.5;
    g.beginPath(); g.moveTo(x + a * 0.1, y0); g.lineTo(x + a, y0); g.lineTo(x + b, y1); g.lineTo(x + b * 0.1, y1); g.fill();
    g.globalAlpha = 1;
  }
  g.fillStyle = INK;
  g.fillRect(x - 34, 262, 68, 11);
  g.fillRect(x - 20, 206, 40, 58);
  g.beginPath(); g.moveTo(x - 26, 208); g.lineTo(x, 178); g.lineTo(x + 26, 208); g.fill();
  g.fillRect(x - 1.5, 160, 3, 22);
  g.fillStyle = lamp;
  g.fillRect(x - 15, 213, 30, 45);
  g.fillStyle = INK;
  g.fillRect(x - 6, 213, 2, 45); g.fillRect(x + 4, 213, 2, 45);
}

/** `progress`: the playhead's place in the song, 0..1. */
export function lighthouseOverlay(g: CanvasRenderingContext2D, width: number, h: number, live: SceneLive, o: SceneOpts, progress: number) {
  const scale = h / 1080, w = width / scale, tint = tintOf(o), lamp = lampOf(o);
  const sec = Math.max(0, live.sec) * (o.calm ? 0.45 : 1);
  const low = Math.min(1, live.low * o.intensity), high = Math.min(1, live.high * o.intensity);
  const power = (0.65 + 0.35 * Math.min(1, live.master)) * Math.min(1.2, 0.4 + 0.6 * o.intensity);
  // half a turn a bar (a quarter in calm motion): one of the two beams faces you on the downbeat
  const angle = Math.PI * ((live.bar + live.barFrac) * (o.calm ? 0.5 : 1) + 0.5);
  const x = w * 0.76, moon = w * 0.26;
  g.save();
  g.scale(scale, scale);

  g.fillStyle = PALE;
  for (let i = 1; i <= 40; i++) {
    g.globalAlpha = Math.min(1, high * 1.6) * (0.5 + 0.5 * Math.sin(sec * (2 + 3 * noise(i)) + i));
    disc(g, noise(i * 3 + 500) * w, noise(i * 17 + 40) * 440, 1.6 + 1.6 * noise(i * 5));
  }
  g.globalAlpha = 1;
  const from = w * 0.06;
  ship(g, from + (Math.max(from, x - 300) - from) * Math.min(1, Math.max(0, progress)), HORIZON + 2 + Math.sin(sec * 1.7) * (1 + 4 * low), lamp);

  const far = Math.sin(angle) < 0 ? angle : angle + Math.PI;
  beam(g, x, far, lamp, power);
  const near = far + Math.PI, facing = Math.sin(near);

  // the swell: rows of water, nearer ones larger, faster and darker, each opaque and
  // only as deep as the next one hides
  const cols = rowColours(tint);
  for (let i = 0; i < 6; i++) {
    const y = rowY(i), amp = rowAmp(i, low), len = 26 + i * 15, drift = sec * (0.5 + i * 0.13) * (i % 2 ? -1 : 1);
    if (i === 3) { g.globalAlpha = 1; tower(g, x, w, o.trackColors ? '#c8553d' : T.blue, lamp); }
    g.beginPath();
    for (let q = -24; q <= w + 24; q += 24) {
      const yy = y - amp * (Math.sin(q / len + drift + i * 2.1) + 0.45 * Math.sin(q / (len * 0.43) - drift * 1.7 + i));
      if (q < 0) g.moveTo(q, yy); else g.lineTo(q, yy);
    }
    g.strokeStyle = tint;
    g.lineWidth = 2 + i * 0.5;
    g.globalAlpha = Math.min(1, 0.35 + 0.6 * low);
    g.stroke();
    const foot = i < 5 ? rowY(i + 1) + rowAmp(i + 1, low) * 1.45 + 2 : 1090;
    g.lineTo(w + 48, foot); g.lineTo(-24, foot);
    g.fillStyle = cols[i];
    g.globalAlpha = 1;
    g.fill();
  }

  // the moon's path on the water
  g.fillStyle = PALE;
  for (let i = 0; i < 15; i++) {
    const len = (24 + 90 * noise(i * 11 + 3)) * (1 + 0.6 * high) * (0.6 + i / 12);
    g.globalAlpha = 0.34 - i * 0.018;
    g.fillRect(moon + Math.sin(sec * 1.4 + i * 1.9) * (8 + i * 2) - len / 2, HORIZON + 10 + i * 23, len, 2.5 + i * 0.22);
  }
  // where the near beam lands on the water
  glow(g, x + Math.cos(near) * 760, 840, 420, 80, lamp, 0.55 * facing * power);
  beam(g, x, near, lamp, power);
  glow(g, x, LAMP_Y, 120, 120, lamp, power);
  // the flash as a beam swings past you
  const flash = facing ** 24;
  glow(g, x, LAMP_Y, 130 + 230 * flash, 130 + 230 * flash, lamp, flash * power);
  g.restore();
}
