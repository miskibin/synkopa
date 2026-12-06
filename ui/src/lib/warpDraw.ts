// Warp's Draw and Erase tools: one shape stamped into every grid cell a drag covers, written as
// map points (the engine reads them like any other map, dsp::warp). Pure, so tests pin them.
import type { AutoPoint } from '../api/types';
import { valueAt } from './automation';
import { clamp } from './format';
import { BAR, DEPTH } from './warp';

export type Bank = 'time' | 'vol';
/** steps: each cell holds the level drawn there (time: how far back, volume: gain).
 *  repeat: every cell replays the first cell of the drag (a stutter). reverse / half: each cell
 *  plays backwards / at half speed. gate: on for the first half of each cell. fadeIn / fadeOut. */
export type DrawShape = 'steps' | 'repeat' | 'reverse' | 'half' | 'gate' | 'fadeIn' | 'fadeOut';
export const DRAW_SHAPES: Record<Bank, DrawShape[]> = { time: ['steps', 'repeat', 'reverse', 'half'], vol: ['steps', 'gate', 'fadeIn', 'fadeOut'] };
/** Grid cell widths, beats (1/8T and 1/16T divide the bar into 12 and 24). */
export const GRIDS: { label: string; beats: number }[] = [
  { label: '1/4', beats: 1 }, { label: '1/8', beats: 0.5 }, { label: '1/16', beats: 0.25 }, { label: '1/32', beats: 0.125 },
  { label: '1/8T', beats: 1 / 3 }, { label: '1/16T', beats: 1 / 6 },
];
/** dsp::warp / model.rs WARP_POINTS */
export const MAX_POINTS = 256;
const EPS = 1e-9;

export const cellCount = (grid: number) => Math.max(1, Math.round(BAR / grid));
export const cellAt = (t: number, grid: number) => clamp(Math.floor(t / grid + EPS), 0, cellCount(grid) - 1);

/** The points of one cell (from `c0` to `c1`, map units) of `shape`. `first` = the drag's first
 *  cell (repeat replays it), `level` = the value drawn in this cell (steps), `scale` = real beats
 *  per map unit (the effect's Length; time shapes move in real beats). */
export function cellPoints(shape: DrawShape, c0: number, c1: number, first: number, level: number, scale = 1): AutoPoint[] {
  const w = c1 - c0, m = c0 + w / 2, rb = w * scale;
  switch (shape) {
    case 'steps': return [{ t: c0, v: level }, { t: c1, v: level }];
    // the read position stays on the first cell: Y = c0 − first, constant in the cell
    case 'repeat': { const v = clamp(1 - (c0 - first) * scale / DEPTH, 0, 1); return [{ t: c0, v }, { t: c1, v }]; }
    // Y grows 2 beats per beat (backwards at normal speed) / ½ beat per beat (half speed)
    case 'reverse': return [{ t: c0, v: 1 }, { t: c1, v: clamp(1 - 2 * rb / DEPTH, 0, 1) }];
    case 'half': return [{ t: c0, v: 1 }, { t: c1, v: clamp(1 - 0.5 * rb / DEPTH, 0, 1) }];
    case 'gate': return [{ t: c0, v: 1 }, { t: m, v: 1 }, { t: m, v: 0 }, { t: c1, v: 0 }];
    case 'fadeIn': return [{ t: c0, v: 0 }, { t: c1, v: 1 }];
    case 'fadeOut': return [{ t: c0, v: 1 }, { t: c1, v: 0 }];
  }
}

/** `pts` with `t0..t1` replaced by `inner` (which starts at t0 and ends at t1): the map keeps its
 *  value up to t0 and from t1 on, jumping into and out of the new part. Null when the map would
 *  hold more points than the engine takes. */
export function stamp(pts: AutoPoint[], t0: number, t1: number, inner: AutoPoint[]): AutoPoint[] | null {
  const vb = valueAt(pts, t0 - 1e-6) ?? 1, va = valueAt(pts, t1 + 1e-6) ?? 1;
  const out: AutoPoint[] = pts.filter(p => p.t < t0 - EPS);
  if (t0 > EPS) out.push({ t: t0, v: vb });
  out.push(...inner);
  if (t1 < BAR - EPS) out.push({ t: t1, v: va });
  out.push(...pts.filter(p => p.t > t1 + EPS));
  // drop repeats (a jump to the same value is no jump)
  const clean = out.filter((p, i) => i === 0 || p.t !== out[i - 1].t || p.v !== out[i - 1].v);
  return clean.length > MAX_POINTS ? null : clean;
}

/** The map after drawing `shape` over cells `a..b` (either order) of `grid` map units. `levels`:
 *  the value drawn per cell (steps; other shapes ignore it). */
export function drawCells(pts: AutoPoint[], shape: DrawShape, a: number, b: number, grid: number, levels: Map<number, number>, scale = 1): AutoPoint[] | null {
  const k0 = Math.min(a, b), k1 = Math.max(a, b), first = k0 * grid;
  const inner: AutoPoint[] = [];
  for (let k = k0; k <= k1; k++) {
    const c0 = k * grid, c1 = Math.min(BAR, (k + 1) * grid);
    inner.push(...cellPoints(shape, c0, c1, first, levels.get(k) ?? 1, scale));
  }
  return stamp(pts, k0 * grid, Math.min(BAR, (k1 + 1) * grid), inner);
}

/** Erase: cells `a..b` back to "no change" (time: now, volume: full). */
export function eraseCells(pts: AutoPoint[], a: number, b: number, grid: number): AutoPoint[] | null {
  const t0 = Math.min(a, b) * grid, t1 = Math.min(BAR, (Math.max(a, b) + 1) * grid);
  return stamp(pts, t0, t1, [{ t: t0, v: 1 }, { t: t1, v: 1 }]);
}

/** Whether a map is "no change" (empty slot): flat at 1. */
export const isNeutral = (pts: AutoPoint[]) => pts.every(p => p.v >= 0.9999);
