import type { VelocityCurve } from '../api/types';

/** The keyboard's velocity unchanged (crates/midi-in `VelocityCurve::default`). */
export const LINEAR_CURVE: VelocityCurve = { curve: 0, min: 1, max: 127 };

const clampInt = (v: number, lo: number, hi: number, dflt = lo) => Math.min(hi, Math.max(lo, Math.round(Number.isFinite(v) ? v : dflt)));

/** In range: curve -100..100, 1 <= min <= max <= 127 (a reversed range is swapped), as the engine stores it. */
export function sanitizeCurve(c: VelocityCurve): VelocityCurve {
  const a = clampInt(c.min, 1, 127), b = clampInt(c.max, 1, 127, 127);
  return { curve: clampInt(c.curve, -100, 100, 0), min: Math.min(a, b), max: Math.max(a, b) };
}

export const isLinear = (c: VelocityCurve) => c.curve === 0 && c.min === 1 && c.max === 127;

/** The velocity an instrument gets for a key struck at `v` (1..127): the same arithmetic as
 *  crates/midi-in `VelocityCurve::map` (`x = (v-1)/126`, `x ^ 4^(-curve/100)`, scaled into min..max). */
export function mapVelocity(c: VelocityCurve, v: number): number {
  const s = sanitizeCurve(c);
  const x = (clampInt(v, 1, 127) - 1) / 126;
  const y = Math.pow(x, Math.pow(4, -s.curve / 100));
  return Math.min(s.max, Math.max(s.min, Math.round(s.min + (s.max - s.min) * y)));
}

/** How the curve reads in one word: soft (light playing comes out louder), linear or hard. */
export const curveWord = (curve: number): 'soft' | 'hard' | 'linear' => (curve > 0 ? 'soft' : curve < 0 ? 'hard' : 'linear');

/** The curve as an SVG polyline in a `w`×`h` box (input left→right, output bottom→top, 1..127). */
export function curvePoints(c: VelocityCurve, w: number, h: number): string {
  const pts: string[] = [];
  for (let v = 1; v <= 127; v += 2) pts.push(`${(((v - 1) / 126) * w).toFixed(1)},${(h - ((mapVelocity(c, v) - 1) / 126) * h).toFixed(1)}`);
  return pts.join(' ');
}
