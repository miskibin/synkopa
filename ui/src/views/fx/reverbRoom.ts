// The room the Reverb simulates, drawn to be dragged: a cutaway box with its measures, the source, the
// listener and the first reflections between them. Everything on it is the DSP's own number
// (lib/reverbSpace): the box is the network's equivalent room, the walls are the material that gives
// such a room this decay, the paths are as strong as Early. The room lights up with the level of the
// tail itself. One neutral drawing, one accent colour: the material shows in the walls' pattern.
import type { Fx } from '../../api/types';
import { clamp } from '../../lib/format';
import { t as tr, type TranslationKey } from '../../lib/i18n';
import { derive, place, PLATE, roomDims, roomM, walls, type Walls } from '../../lib/reverbSpace';
import { rgba, SANS11, T } from './common';

type P2 = [number, number];
type P3 = [number, number, number];
type Params = Record<string, number | undefined>;

/** Pixels per side grow slower than metres, so a closet and a cathedral both fit. */
const GROW = 0.2;
const COS = 0.9, SIN = 0.3;

/** Where the room is on a canvas area of W × H (top-left at 0, 0). */
export function roomGeom(p: Params, W: number, H: number) {
  const m = roomM(p), [l, w, h] = roomDims(p), plate = derive(p).space === PLATE;
  // the biggest room fills the area
  const ppm = 0.6 * H * Math.pow(m / 80, GROW) / m;
  const wide = (l + w) * COS * ppm, tall = (l + w) * SIN * ppm + h * ppm;
  // centred box: `o` is the far floor corner
  const ox = W / 2 - (l - w) * COS * ppm / 2, oy = H * 0.5 - tall / 2 + h * ppm;
  const at = (x: number, y: number, z: number): P2 => [ox + (x - y) * COS * ppm, oy + (x + y) * SIN * ppm - z * ppm];
  // the plate hangs in the same area, a flat sheet as wide as the room is long
  const pw = clamp(wide * 0.95, 60, Math.min(W * 0.6, H * 1.5)), ph = pw * 0.42;
  const box = plate ? { x: W / 2 - pw / 2, y: H * 0.5 - ph / 2, w: pw, h: ph } : { x: W / 2 - wide / 2, y: H * 0.5 - tall / 2, w: wide, h: tall };
  const handle: P2 = plate ? [box.x + box.w, box.y + box.h] : at(l, 0, 0);
  return { l, w, h, m, ppm, at, plate, box, cx: W / 2, cy: box.y + box.h / 2, handle };
}
export type RoomGeom = ReturnType<typeof roomGeom>;

/** Whether (x, y) is on the room (or just beside it). */
export const onRoom = (G: RoomGeom, x: number, y: number) =>
  x > G.box.x - 14 && x < G.box.x + G.box.w + 14 && y > G.box.y - 12 && y < G.box.y + G.box.h + 12;

/** How many times bigger the room gets when what was grabbed at (x0, y0) is dragged to (x, y): away from the middle is bigger. */
export function dragFactor(G: RoomGeom, x0: number, y0: number, x: number, y: number): number {
  let ux = x0 - G.cx, uy = y0 - G.cy;
  const d = Math.hypot(ux, uy);
  // grabbed near the middle: right and up are bigger, as on a knob
  if (d < 24) { ux = Math.SQRT1_2; uy = -Math.SQRT1_2; } else { ux /= d; uy /= d; }
  const r = Math.max(60, d);
  return Math.pow(Math.max(0.1, (r + (x - x0) * ux + (y - y0) * uy) / r), 1 / GROW);
}

const metres = (v: number) => (v < 10 ? v.toFixed(1) : String(Math.round(v)));
/** "Concert hall", "Plate". */
export const placeName = (p: Params) => (derive(p).space === PLATE ? tr('c.verb.plate') : tr(('c.verb.place.' + place(p)) as TranslationKey));
export const wallName = (p: Params) => tr(('c.verb.walls.' + walls(p)) as TranslationKey);
/** "8.7 × 6.4 × 3.9 m". */
export const sizeText = (p: Params) => roomDims(p).map(metres).join(' × ') + ' m';
/** One line for the status bar. */
export const roomText = (p: Params) =>
  placeName(p) + ' · ' + (derive(p).space === PLATE ? '' : sizeText(p) + ' · ') + derive(p).tMid.toFixed(2) + ' s';

/** The walls' tone per material: greys, a little warmer or cooler. */
const TONE: Record<Walls, string> = { stone: '#aab2bb', plaster: '#b9b8b4', wood: '#c0ab92', soft: '#a9a3ad' };

const path = (g: CanvasRenderingContext2D, pts: P2[]) => { g.beginPath(); pts.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); };

/** A surface with light falling off from `from` to `to`. */
function surface(g: CanvasRenderingContext2D, pts: P2[], tone: string, from: P2, to: P2, a: number, b: number) {
  const s = g.createLinearGradient(...from, ...to);
  s.addColorStop(0, rgba(tone, a)); s.addColorStop(1, rgba(tone, b));
  path(g, pts); g.fillStyle = s; g.fill();
}

/** The pattern on a wall `len` × `h` metres, `at(u, z)` → pixels; lines are kept a readable distance apart. */
function wallPattern(g: CanvasRenderingContext2D, kind: Walls, len: number, h: number, ppm: number, at: (u: number, z: number) => P2) {
  const line = (a: P2, b: P2) => { g.moveTo(...a); g.lineTo(...b); };
  const step = (m: number, px: number) => { while (m * ppm < px) m *= 2; return m; };
  g.beginPath();
  if (kind === 'wood') {
    const dz = step(0.35, 11);
    for (let z = dz; z < h - dz * 0.3; z += dz) line(at(0, z), at(len, z));
  } else if (kind === 'stone') {
    const dz = step(0.4, 12), du = dz * 2;
    let row = 0;
    for (let z = 0; z < h - dz * 0.3; z += dz, row++) {
      if (z) line(at(0, z), at(len, z));
      for (let u = row % 2 ? du / 2 : du; u < len; u += du) line(at(u, z), at(u, Math.min(h, z + dz)));
    }
  } else if (kind === 'soft') {
    const du = step(0.2, 7);
    for (let u = du; u < len; u += du) line(at(u, 0), at(u, h));
  }
  g.stroke();
}

/** Everything that depends on the parameters only (cached by the caller). */
export function drawRoom(g: CanvasRenderingContext2D, W: number, H: number, fx: Fx, hot: boolean, accent: string) {
  const p = fx.params, G = roomGeom(p, W, H), d = derive(p);
  g.lineJoin = 'round';
  if (G.plate) drawPlate(g, G);
  else {
    const { l, w, h, ppm, at } = G, kind = walls(p), tone = TONE[kind];
    const left: P2[] = [at(0, 0, 0), at(0, w, 0), at(0, w, h), at(0, 0, h)];
    const right: P2[] = [at(0, 0, 0), at(l, 0, 0), at(l, 0, h), at(0, 0, h)];
    const floor: P2[] = [at(0, 0, 0), at(l, 0, 0), at(l, w, 0), at(0, w, 0)];
    // darkest in the far corner, where the least light gets
    surface(g, left, tone, at(0, 0, h / 2), at(0, w, h / 2), 0.08, 0.2);
    surface(g, right, tone, at(0, 0, h / 2), at(l, 0, h / 2), 0.12, 0.3);
    surface(g, floor, tone, at(0, 0, 0), at(l, w, 0), 0.07, 0.24);
    g.lineWidth = 1; g.strokeStyle = rgba(tone, 0.16);
    wallPattern(g, kind, w, h, ppm, (u, z) => at(0, u, z));
    wallPattern(g, kind, l, h, ppm, (u, z) => at(u, 0, z));
    // the first reflections off the two walls and the ceiling (the image of the source in each)
    const s: P3 = [l * 0.24, w * 0.6, Math.min(h * 0.4, 1.5)], q: P3 = [l * 0.74, w * 0.6, Math.min(h * 0.4, 1.5)];
    const early = d.sp.erGain * clamp((p.early ?? 50) / 50, 0, 2);
    if (early > 0) {
      const via = (axis: 0 | 1 | 2, wall: number): P3 => {
        const a = Math.abs(s[axis] - wall), b = Math.abs(q[axis] - wall), k = a / Math.max(1e-6, a + b);
        const r: P3 = [s[0] + (q[0] - s[0]) * k, s[1] + (q[1] - s[1]) * k, s[2] + (q[2] - s[2]) * k];
        r[axis] = wall;
        return r;
      };
      g.lineWidth = 1.2; g.strokeStyle = rgba(accent, clamp(0.12 + 0.5 * early, 0, 0.8));
      for (const r of [via(0, 0), via(1, 0), via(2, h)]) { g.beginPath(); g.moveTo(...at(...s)); g.lineTo(...at(...r)); g.lineTo(...at(...q)); g.stroke(); }
    }
    for (const [at3, col] of [[s, accent], [q, T.fgHi]] as const) { g.beginPath(); g.arc(...at(...at3), 4, 0, Math.PI * 2); g.fillStyle = col; g.fill(); }
    // edges
    g.strokeStyle = rgba(tone, hot ? 1 : 0.75); g.lineWidth = hot ? 1.6 : 1.2;
    for (const pts of [left, right, floor]) { path(g, pts); g.stroke(); }
    // the open sides, only hinted
    g.strokeStyle = rgba(tone, 0.22); g.lineWidth = 1; g.beginPath();
    for (const [a, b] of [[at(l, 0, h), at(l, w, h)], [at(l, w, h), at(0, w, h)], [at(l, w, 0), at(l, w, h)]]) { g.moveTo(...a); g.lineTo(...b); }
    g.stroke();
    // its measures, at the edges they belong to
    g.font = SANS11; g.fillStyle = T.fg3;
    const mid = (a: P2, b: P2): P2 => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
    const f = mid(at(0, w, 0), at(l, w, 0)), r = mid(at(l, 0, 0), at(l, w, 0)), v = mid(at(0, w, 0), at(0, w, h));
    g.textAlign = 'right'; g.fillText(metres(l) + ' m', f[0] - 4, f[1] + 16); g.fillText(metres(h) + ' m', v[0] - 8, v[1] + 4);
    g.textAlign = 'left'; g.fillText(metres(w) + ' m', r[0] + 4, r[1] + 16);
  }
  handle(g, G, hot);
  // what it is, top left
  g.textAlign = 'left';
  g.font = '600 18px "Geist Variable", Geist, sans-serif'; g.fillStyle = T.fgHi; g.fillText(placeName(p), 16, 30);
  g.font = '400 12px "Geist Variable", Geist, sans-serif'; g.fillStyle = T.fg3;
  g.fillText(G.plate ? tr('c.verb.plateNote') : tr('c.verb.wallsAre', { walls: wallName(p) }), 16, 49);
}

/** The tail's level (0..1) as light in the room (or on the plate), drawn over it. */
export function drawGlow(g: CanvasRenderingContext2D, W: number, H: number, fx: Fx, level: number, accent: string) {
  if (level < 0.01) return;
  const G = roomGeom(fx.params, W, H), light = rgba(accent, 0.3 * level);
  if (G.plate) { g.fillStyle = light; g.fillRect(G.box.x, G.box.y, G.box.w, G.box.h); return; }
  const { l, w, h, at } = G;
  // walls and floor as one outline: no seams where they meet
  path(g, [at(0, w, 0), at(0, w, h), at(0, 0, h), at(l, 0, h), at(l, 0, 0), at(l, w, 0)]); g.fillStyle = light; g.fill();
}

/** A steel sheet hanging in its frame. */
function drawPlate(g: CanvasRenderingContext2D, G: RoomGeom) {
  const { x, y, w, h } = G.box, f = 14, steel = '#aab2bb';
  g.lineWidth = 1.2; g.strokeStyle = rgba(steel, 0.35); g.strokeRect(x - f, y - f, w + 2 * f, h + 2 * f);
  g.beginPath();
  for (const [cx, cy, dx, dy] of [[x, y, -1, -1], [x + w, y, 1, -1], [x, y + h, -1, 1], [x + w, y + h, 1, 1]]) { g.moveTo(cx, cy); g.lineTo(cx + dx * f, cy + dy * f); }
  g.stroke();
  const s = g.createLinearGradient(x, y, x + w, y + h);
  s.addColorStop(0, rgba(steel, 0.34)); s.addColorStop(0.5, rgba(steel, 0.12)); s.addColorStop(1, rgba(steel, 0.26));
  g.fillStyle = s; g.fillRect(x, y, w, h);
  g.strokeStyle = rgba(steel, 0.75); g.strokeRect(x, y, w, h);
}

/** The corner to drag, and what that does. */
function handle(g: CanvasRenderingContext2D, G: RoomGeom, hot: boolean) {
  const [x, y] = G.handle;
  g.beginPath(); g.arc(x, y, hot ? 8 : 6, 0, Math.PI * 2);
  g.fillStyle = '#ffffff'; g.fill(); g.strokeStyle = 'rgba(0,0,0,0.45)'; g.lineWidth = 1.5; g.stroke();
  g.font = SANS11; g.textAlign = 'left'; g.fillStyle = hot ? T.fgHi : T.fg3;
  g.fillText(tr('c.verb.dragHint'), x + 15, y + 4);
}
