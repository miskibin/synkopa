// A mixer insert's built-in EQ (FL's mixer-track EQ): the twin of `StripEq` in the engine's
// model.rs. Three bands (low shelf, mid bell, high shelf) and a high-/low-pass of 12, 24 or 48
// dB/oct, after the insert's effects. The ranges and the normalization here must match the
// engine's `StripEq::PARAMS`, `norm` and `denorm` (automation envelopes cross between them).
import type { FilterSlope, Insert, StripEq, StripEqParam } from '../api/types';

export const EQ_GAIN = 18;
export const HP_OFF = 20;
export const LP_OFF = 20000;
const MID_Q = 0.7, SHELF_Q = 0.707;

export const EQ_DEFAULT: StripEq = { on: true, lo: 0, loF: 100, mid: 0, midF: 1000, hi: 0, hiF: 8000, hp: HP_OFF, lp: LP_OFF, slope: 'normal' };

export const EQ_PARAMS: Record<StripEqParam, { min: number; max: number; log: boolean }> = {
  lo: { min: -EQ_GAIN, max: EQ_GAIN, log: false },
  loF: { min: 20, max: 1000, log: true },
  mid: { min: -EQ_GAIN, max: EQ_GAIN, log: false },
  midF: { min: 100, max: 10000, log: true },
  hi: { min: -EQ_GAIN, max: EQ_GAIN, log: false },
  hiF: { min: 1000, max: 20000, log: true },
  hp: { min: HP_OFF, max: LP_OFF, log: true },
  lp: { min: HP_OFF, max: LP_OFF, log: true },
};
export const EQ_PARAM_IDS = Object.keys(EQ_PARAMS) as StripEqParam[];
export const isEqParam = (s: string): s is StripEqParam => s in EQ_PARAMS;

export const SLOPES: { id: FilterSlope; db: number }[] = [{ id: 'gentle', db: 12 }, { id: 'normal', db: 24 }, { id: 'hard', db: 48 }];

/** The insert's EQ, every field filled in (absent or partial in older projects = the default). */
export function eqOf(m: Pick<Insert, 'eq'>): StripEq {
  return { ...EQ_DEFAULT, ...(m.eq ?? {}) };
}

export function eqNorm(p: StripEqParam, x: number): number {
  const d = EQ_PARAMS[p], v = Math.min(d.max, Math.max(d.min, x));
  return d.log ? Math.log(v / d.min) / Math.log(d.max / d.min) : (v - d.min) / (d.max - d.min);
}
export function eqDenorm(p: StripEqParam, v: number): number {
  const d = EQ_PARAMS[p], t = Math.min(1, Math.max(0, v));
  return d.log ? d.min * Math.pow(d.max / d.min, t) : d.min + t * (d.max - d.min);
}

/** Changes nothing: off, or bands at 0 dB and both filters out (engine `StripEq::is_flat`). */
export function eqFlat(e: StripEq): boolean {
  return !e.on || (e.lo === 0 && e.mid === 0 && e.hi === 0 && e.hp <= HP_OFF && e.lp >= LP_OFF);
}
/** Exactly the default (the engine does not write it to the project). */
export function eqIsDefault(e: StripEq): boolean {
  return (Object.keys(EQ_DEFAULT) as (keyof StripEq)[]).every(k => e[k] === EQ_DEFAULT[k]);
}

const BUTTER: Record<FilterSlope, number[]> = { gentle: [0.7071068], normal: [0.5411961, 1.306563], hard: [0.5097956, 0.6013449, 0.8999762, 2.5629154] };

/**
 * Magnitude (dB) at `f` Hz of the engine's filters (trapezoidal SVFs, `dsp::strip_eq`), at `sr`.
 * Each section is H(s) = (m0·(s² + k·s + 1) + m1·s + m2) / (s² + k·s + 1) with s = j·tan(πf/sr)/g.
 */
export function eqResponse(e: StripEq, f: number, sr = 48000): number {
  if (!e.on) return 0;
  const w = Math.tan(Math.PI * Math.min(f, sr * 0.49) / sr);
  const sec = (g: number, k: number, m0: number, m1: number, m2: number) => {
    // s = j·w/g: den = 1 − s² + j·k·s, num = m0·(1 − s²) + m2 + j·s·(m0·k + m1)
    const s = w / g, dr = 1 - s * s, di = k * s;
    const nr = m0 * (1 - s * s) + m2, ni = s * (m0 * k + m1);
    return 10 * Math.log10(Math.max(1e-30, (nr * nr + ni * ni) / (dr * dr + di * di)));
  };
  const tan = (fc: number) => Math.tan(Math.PI * Math.min(Math.max(fc, 5), sr * 0.49) / sr);
  let db = 0;
  if (e.lo) { const a = Math.pow(10, e.lo / 40), k = 1 / SHELF_Q; db += sec(tan(e.loF) / Math.sqrt(a), k, 1, k * (a - 1), a * a - 1); }
  if (e.mid) { const a = Math.pow(10, e.mid / 40), k = 1 / (MID_Q * a); db += sec(tan(e.midF), k, 1, k * (a * a - 1), 0); }
  if (e.hi) { const a = Math.pow(10, e.hi / 40), k = 1 / SHELF_Q; db += sec(tan(e.hiF) * Math.sqrt(a), k, a * a, k * (1 - a) * a, 1 - a * a); }
  for (const q of BUTTER[e.slope]) {
    const k = 1 / q;
    if (e.hp > HP_OFF) db += sec(tan(e.hp), k, 1, -k, -1);
    if (e.lp < LP_OFF) db += sec(tan(e.lp), k, 0, 0, 1);
  }
  return db;
}

/** "120 Hz", "1.2 kHz", and the filters' ends: "Off". */
export function eqValueText(p: StripEqParam, x: number): string {
  if (p === 'hp' && x <= HP_OFF) return 'Off';
  if (p === 'lp' && x >= LP_OFF) return 'Off';
  if (!EQ_PARAMS[p].log) return (x > 0 ? '+' : '') + x.toFixed(1) + ' dB';
  return x >= 1000 ? (x / 1000).toFixed(x >= 10000 ? 1 : 2) + ' kHz' : Math.round(x) + ' Hz';
}
