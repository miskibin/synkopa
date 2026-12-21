// Synkopa Instruments knobs: each one's range, knob travel, text and default, shared by the window,
// automation and the mock so a value means the same everywhere (the engine's
// crates/engine/src/keys.rs constants and rt.rs `KeysKnobs::set`).
import { KEYS_ATTACK, KEYS_DYNAMICS, KEYS_NOISE, KEYS_RELEASE, KEYS_TONE, KEYS_TUNE, KEYS_VIBRATO, KEYS_VIBRATO_DELAY, KEYS_VIBRATO_RATE, KEYS_WIDTH, type KeysParam, type KeysState } from '../api/types';
import { clamp } from './format';

/** The value a channel's knob has (absent fields are older projects: the default). */
export function keysValue(k: KeysState, p: KeysParam): number {
  switch (p) {
    case 'release': return k.release ?? KEYS_RELEASE.def;
    case 'dynamics': return k.dynamics;
    case 'attack': return k.attack ?? KEYS_ATTACK.def;
    case 'tone': return k.tone ?? KEYS_TONE.def;
    case 'width': return k.width ?? KEYS_WIDTH.def;
    case 'tune': return k.tune ?? KEYS_TUNE.def;
    case 'space': case 'body': case 'ensemble': return k[p] ?? 0;
    case 'noise': return k.noise ?? KEYS_NOISE.def;
    case 'vibrato': return k.vibrato ?? KEYS_VIBRATO.def;
    case 'vibratoRate': return k.vibratoRate ?? KEYS_VIBRATO_RATE.def;
    case 'vibratoDelay': return k.vibratoDelay ?? KEYS_VIBRATO_DELAY.def;
  }
}

const EFFECT = { min: 0, max: 100, def: 0 } as const;
const RANGE = { space: EFFECT, body: EFFECT, ensemble: EFFECT, release: KEYS_RELEASE, dynamics: KEYS_DYNAMICS, attack: KEYS_ATTACK, tone: KEYS_TONE, width: KEYS_WIDTH, tune: KEYS_TUNE, noise: KEYS_NOISE,
  vibrato: KEYS_VIBRATO, vibratoRate: KEYS_VIBRATO_RATE, vibratoDelay: KEYS_VIBRATO_DELAY } as const;
export const keysRange = (p: KeysParam) => RANGE[p];
export const keysDefault = (p: KeysParam) => RANGE[p].def;

/** Knob travel 0..1 of a value. Release is logarithmic over its range; attack over 1 ms .. 2 s with
 *  the bottom of the travel = none; the rest linear. */
export function keysNorm(p: KeysParam, x: number): number {
  const r = RANGE[p];
  if (p === 'release') return Math.log(clamp(x, r.min, r.max) / r.min) / Math.log(r.max / r.min);
  if (p === 'attack') return x < 1 ? 0 : clamp(Math.log(x) / Math.log(r.max), 0, 1);
  return (clamp(x, r.min, r.max) - r.min) / (r.max - r.min);
}

/** The value at knob travel `v`, exactly as the engine maps an automation (rt.rs); a knob rounds it. */
export function keysDenorm(p: KeysParam, v: number): number {
  const r = RANGE[p], t = clamp(v, 0, 1);
  if (p === 'release') return r.min * Math.pow(r.max / r.min, t);
  if (p === 'attack') return t <= 0 ? 0 : Math.pow(r.max, t);
  return r.min + (r.max - r.min) * t;
}

/** A value as a knob stores it: whole units, the vibrato's speed in tenths of a Hz. */
export const keysRound = (p: KeysParam, x: number) => (p === 'vibratoRate' ? Math.round(x * 10) / 10 : Math.round(x));

/**
 * The note division a tempo-synced vibrato asked to run at `hz` plays, by the engine's rule (keys.rs `tempo_rate`): of
 * the straight and triplet divisions, the one whose rate at `bpm` is nearest. `name` is "1/16", "1/8T"…
 */
export function vibratoDivision(hz: number, bpm: number): { name: string; hz: number } {
  const beat = bpm / 60, cycles = hz / beat;
  const k = Math.floor(Math.log2(cycles)), lo = 2 ** k;
  const dist = (c: number) => Math.abs(Math.log(cycles / c));
  let best = { c: lo, name: '1/' + 4 * lo };
  // three cycles over two of the straight ones below: the triplet of the same note value
  for (const x of [{ c: lo * 1.5, name: '1/' + 4 * lo + 'T' }, { c: lo * 2, name: '1/' + 8 * lo }]) if (dist(x.c) < dist(best.c)) best = x;
  return { name: best.name, hz: best.c * beat };
}

/** The value as the knob shows it. */
export function keysText(p: KeysParam, x: number): string {
  switch (p) {
    case 'vibratoRate': return x.toFixed(1) + ' Hz';
    case 'vibrato': return Math.round(x) + ' ct';
    case 'release': case 'attack': case 'vibratoDelay': return x >= 1000 ? (x / 1000).toFixed(2) + ' s' : Math.round(x) + ' ms';
    case 'tune': return (x > 0 ? '+' : x < 0 ? '−' : '') + Math.abs(Math.round(x)) + ' ct';
    case 'tone': return x === 0 ? '0' : (x > 0 ? '+' : '−') + Math.abs(Math.round(x));
    default: return Math.round(x) + ' %';
  }
}
