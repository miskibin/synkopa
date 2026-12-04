// The automation LFO tool (issue #478): generates the envelope points an LFO writes over a
// region. Plain data — the engine plays it through the ordinary envelope path, the points
// stay hand-editable afterwards, and the dialog's preview draws exactly these. The shapes
// are the roll tool's (`transforms.ts` `lfoShapeAt`, mirroring `transform.rs` `lfo_at`), so
// a lane LFO and a velocity LFO with the same settings look and play the same.
import type { AutoPoint } from '../api/types';
import { lfoShapeAt, SplitMix64 } from './transforms';

/** LFO tool parameters. `center`/`depth` are normalized 0..1 like automation values (the
 * dialog shows the target's own units around them); `rate` is beats per cycle. */
export interface LfoParams {
  shape: 'sine' | 'tri' | 'sawUp' | 'sawDown' | 'square' | 'random';
  rate: number;
  depth: number;
  center: number;
  /** Cycle offset 0..1 (0 = the shape starts at its low). */
  phase: number;
  /** Beats of depth ramp-in from the region start (0 = none). */
  fade: number;
  /** Seeds the `random` shape's per-cycle draws. */
  seed: number;
}

/** Cycle rates the tool offers: a 1/16 note up to 12 bars. */
export const LFO_RATES: readonly { b: number; note: string }[] = [
  { b: 0.25, note: '1/16' }, { b: 1 / 3, note: '1/8T' }, { b: 0.5, note: '1/8' }, { b: 2 / 3, note: '1/4T' },
  { b: 1, note: '1/4' }, { b: 4 / 3, note: '1/2T' }, { b: 1.5, note: '1/4.' }, { b: 2, note: '1/2' },
  { b: 3, note: '1/2.' }, { b: 4, note: '1/1' }, { b: 8, note: '2 bars' }, { b: 12, note: '3 bars' },
  { b: 16, note: '4 bars' }, { b: 24, note: '6 bars' }, { b: 32, note: '8 bars' }, { b: 48, note: '12 bars' },
];

/** Guard: points are plain data, but a 1/16 LFO over a 500-bar region would write tens of
 * thousands. Past this the tool asks for a longer cycle or a shorter region instead. */
export const LFO_MAX_POINTS = 4000;

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const EPS = 1e-9;

/** One draw per cycle, seed XOR cycle index — the roll verb's exact scheme
 * (`transform.rs` `lfo` runs the same splitmix stream). */
export function lfoRand(seed: number, cycle: number): number {
  return new SplitMix64(Number(BigInt(Math.max(0, Math.floor(seed))) ^ BigInt(Math.max(0, cycle)))).unit();
}

/** The normalized value at beats `t` into the region: the shape around `center`, scaled by
 * `depth` and the fade-in. The roll tool's per-note formula, as a function of time. */
export function lfoValueAt(p: LfoParams, t: number): number {
  const rate = Number.isFinite(p.rate) && p.rate > 0 ? Math.max(0.25, p.rate) : 1;
  const u = t / rate + clampPhase(p.phase);
  const k = Math.max(0, Math.floor(u));
  const s = lfoShapeAt(p.shape, u - k, lfoRand(p.seed, k));
  const amp = p.fade > 0 ? Math.min(1, t / Math.max(0, p.fade)) : 1;
  return clamp01(clamp01(p.center) + (s - 0.5) * clamp01(p.depth) * amp);
}

const clampPhase = (x: number) => (Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : 0);
const frac = (x: number) => x - Math.floor(x);

/** The envelope points an LFO writes over `len` beats (envelope-local: t 0..len), or `[]`
 * past the point guard. Half-cycle extrema for the continuous shapes (a `wave` segment per
 * half cycle carries the sine; straight lines carry the triangle), a linear run plus a
 * same-beat `hold` jump per cycle for the saws, a `hold` per step for square and random.
 * Every point is an ordinary envelope point afterwards — editable, undoable, playable. */
export function lfoPoints(len: number, p: LfoParams): AutoPoint[] {
  const rate = Number.isFinite(p.rate) && p.rate > 0 ? Math.max(0.25, p.rate) : 1;
  const depth = clamp01(p.depth);
  const center = clamp01(p.center);
  const phase = clampPhase(p.phase);
  const fade = Number.isFinite(p.fade) ? Math.max(0, p.fade) : 0;
  const shape = p.shape;
  const seed = Math.max(0, Math.floor(p.seed));
  const cycles = len / rate;
  if (!Number.isFinite(cycles) || cycles * (shape === 'random' ? 1 : 2) > LFO_MAX_POINTS) return [];

  const pts: AutoPoint[] = [];
  const amp = (t: number) => (fade > 0 ? Math.min(1, t / fade) : 1);
  // the value the shape holds at beats t (exact at hold boundaries too)
  const vAt = (t: number) => {
    const u = t / rate + phase;
    const k = Math.max(0, Math.floor(u));
    const s = lfoShapeAt(shape, u - k, lfoRand(seed, k));
    return clamp01(center + (s - 0.5) * depth * amp(t));
  };
  const at = (t: number, v: number, extra?: Partial<AutoPoint>) =>
    pts.push({ t, v: clamp01(v), ...extra });
  // shape boundaries in u space (multiples of `div` past the phase), so no float drift
  // accumulates along the region; a boundary that lands on the region's end is kept, so
  // a hold flip / saw jump at the end keeps its shape
  const boundaries = (div: number) => {
    const out: number[] = [];
    for (let u = Math.ceil((phase + EPS) / div) * div; ; u += div) {
      const t = (u - phase) * rate;
      if (t > len + EPS) break;
      if (t > EPS) out.push(t);
    }
    return out;
  };
  at(0, vAt(0));

  if (shape === 'sine' || shape === 'tri') {
    // extrema every half cycle: m odd peaks, m even troughs; the wave segment (one half
    // cosine, tension −1) or the straight line carries the curve between them
    for (const t of boundaries(0.5)) {
      const u = t / rate + phase;
      const high = Math.floor(u * 2 + EPS) % 2 === 1;
      const v = center + (high ? 0.5 : -0.5) * depth * amp(t);
      at(t, v, shape === 'sine' ? { shape: 'wave', tension: -1 } : undefined);
    }
  } else if (shape === 'sawUp' || shape === 'sawDown') {
    // a linear run to the cycle line, then a `hold` jump back at the same beat
    for (const t of boundaries(1)) {
      const side = center + (shape === 'sawUp' ? 0.5 : -0.5) * depth * amp(t);
      const back = center - (shape === 'sawUp' ? 0.5 : -0.5) * depth * amp(t);
      at(t, side);
      at(t, back, { shape: 'hold' });
    }
  } else {
    // square: a hold per half cycle (the flip). random: one seeded draw per cycle
    const div = shape === 'square' ? 0.5 : 1;
    for (const t of boundaries(div)) at(t, vAt(t), { shape: 'hold' });
  }
  // while the fade-in ramps, the amplitude moves inside each cycle: between boundaries the
  // segments would otherwise hold a stale amplitude for a whole (slow) cycle, so sample the
  // formula at quarter-fade steps (with fade 0 none of this runs and holds stay pure holds)
  if (fade > 0) {
    for (let k = 1; k < 4; k++) {
      const t = (fade * k) / 4;
      if (t >= len - EPS) break;
      if (pts.some(q => Math.abs(q.t - t) < EPS)) continue;
      const at = pts.findIndex(q => q.t > t + EPS);
      const point: AutoPoint = { t, v: clamp01(center + (lfoShapeAt(shape, frac(t / rate + phase), lfoRand(seed, Math.max(0, Math.floor(t / rate + phase)))) - 0.5) * depth * Math.min(1, t / fade)) };
      if (at === -1) pts.push(point);
      else pts.splice(at, 0, point);
    }
  }
  // the envelope ends at its value (a trailing point, unless a boundary already lands there)
  const last = pts[pts.length - 1];
  if (!last || last.t < len - EPS) {
    at(len, vAt(len), shape === 'sine' ? { shape: 'wave', tension: -1 }
      : shape === 'square' || shape === 'random' ? { shape: 'hold' } : undefined);
  }
  return pts;
}
