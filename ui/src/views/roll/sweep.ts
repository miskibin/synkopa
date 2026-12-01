// A right-drag (or the eraser) sweeps a path, but the pointer only reports where it is once per
// event: a fast flick jumps tens of pixels and used to skip every note in between (FL removes
// everything the stroke crosses). The points in between are filled in so nothing is missed.
import type { RollGeo } from '../patternDraw';
import type { Pt } from './types';

/** Spacing (px) of the filled-in points: under a note row and under a short note's width. */
export const SWEEP_STEP_PX = 3;

/** The grid point at canvas (x, y), as the roll's own pointer mapping computes it. */
export function ptAt(G: RollGeo, x: number, y: number): Pt {
  return { x, y, step: (x - G.kw + G.sx) / G.pps, key: Math.min(127, Math.max(0, 127 - Math.floor((y + G.sy) / G.rowH))) };
}

/** The points from `a` (exclusive) to `b` (inclusive), at most `SWEEP_STEP_PX` apart. */
export function sweepPts(G: RollGeo, a: Pt, b: Pt): Pt[] {
  const dx = b.x - a.x, dy = b.y - a.y;
  const n = Math.max(1, Math.ceil(Math.hypot(dx, dy) / Math.min(SWEEP_STEP_PX, G.rowH / 2)));
  const out: Pt[] = [];
  for (let i = 1; i < n; i++) out.push(ptAt(G, a.x + dx * i / n, a.y + dy * i / n));
  out.push(b);
  return out;
}
