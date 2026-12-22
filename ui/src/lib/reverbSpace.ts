// What the reverb display draws, from the same numbers the DSP uses (crates/engine/src/dsp/reverb_v2.rs):
// the space's delay lines, scaled by the decay, as an equivalent room; its early reflections; the
// decay per band. `api/reverbSpaces.json` is generated from the engine (tests/reverb_spaces.rs) and
// reverbSpace.test.ts checks this file reproduces the engine's sample values.
import data from '../api/reverbSpaces.json';

export interface SpaceInfo { name: string; lineMs: number[]; tRef: number; erMs: number; erGain: number; lateGain: number }
export const SPACES: SpaceInfo[] = data.spaces;
const [MIN_AUTO, MAX_AUTO] = data.auto;
const [MIN_SCALE, MAX_SCALE] = data.scale;
/** Size's range (%): 100 = the space's own size (`reverb_v2::ROOM_RANGE`). */
export const [MIN_ROOM, MAX_ROOM] = data.room;
export const PLATE = 0;
const SOUND_M_PER_S = 343;
/** The Decay knob's range (s), from the engine (`reverb_v2::MAX_DECAY`). */
export const [MIN_DECAY, MAX_DECAY] = data.decay;

type Params = Record<string, number | undefined>;
const clamp = (v: number, a: number, b: number) => Math.min(b, Math.max(a, v));

/** reverb_v2.rs `derive`: decay per band and the network scale. */
export function derive(p: Params) {
  const space = Math.min(SPACES.length - 1, Math.max(0, Math.round(p.space ?? 0)));
  const sp = SPACES[space];
  const tMid = Math.min(MAX_DECAY, Math.max(MIN_DECAY, p.size ?? 1));
  const tone = Math.min(1, Math.max(-1, (p.tone ?? 0) / 100));
  const hf = tone < 0 ? 0.5 + 0.25 * tone : 0.5 + 0.35 * tone;
  const bass = Math.min(1.5, Math.max(0.5, p.bass ?? 1));
  // the network follows the decay a little by itself; Size scales the room on top
  const auto = autoScale(sp, tMid), scale = clamp(auto * clamp(p.room ?? 100, MIN_ROOM, MAX_ROOM) / 100, MIN_SCALE, MAX_SCALE);
  return { space, sp, tMid, tLow: tMid * bass, tHigh: tMid * hf, scale, room: scale / auto };
}
const autoScale = (sp: SpaceInfo, tMid: number) => clamp(Math.pow(tMid / sp.tRef, 0.4), MIN_AUTO, MAX_AUTO);

/** reverb_v2.rs `equivalent_room_m`: a cube whose mean free path (2L/3) is the mean line delay. */
export function roomM(p: Params): number {
  const d = derive(p);
  return baseM(d.sp) * d.scale;
}
/** The space's equivalent room (m) at network scale 1. */
const baseM = (sp: SpaceInfo) => 1.5 * sp.lineMs.reduce((a, b) => a + b, 0) / sp.lineMs.length / 1000 * SOUND_M_PER_S;

/**
 * The room dragged to `k` times its size with the same walls. In a real room the decay grows with
 * the size (Sabine: RT60 = 0.161·V / (S·α), and V/S grows with the side), so both move: a room
 * twice as big rings twice as long. Size alone (its knob) leaves the decay where it is.
 */
export function resizeRoom(p: Params, k: number): { room: number; size: number } {
  const d = derive(p);
  const scale = clamp(d.scale * k, MIN_SCALE, MAX_SCALE);
  const size = Math.round(clamp(d.tMid * scale / d.scale, MIN_DECAY, MAX_DECAY) * 100) / 100;
  return { size, room: Math.round(clamp(scale / autoScale(d.sp, size) * 100, MIN_ROOM, MAX_ROOM) * 10) / 10 };
}

/** Average absorption of the walls (0..1) that gives this room its decay (Sabine; V/S = side/6). */
export const absorption = (p: Params) => Math.min(1, 0.161 * roomM(p) / 6 / derive(p).tMid);
export type Walls = 'stone' | 'plaster' | 'wood' | 'soft';
/** What walls like that would be made of. */
export const walls = (p: Params): Walls => { const a = absorption(p); return a < 0.2 ? 'stone' : a < 0.3 ? 'plaster' : a < 0.5 ? 'wood' : 'soft'; };

export type Place = 'closet' | 'small' | 'room' | 'studio' | 'hall' | 'bighall' | 'cathedral';
/** What a room of this size is called. */
export const place = (p: Params): Place => {
  const m = roomM(p);
  return m < 3.5 ? 'closet' : m < 6 ? 'small' : m < 12 ? 'room' : m < 20 ? 'studio' : m < 32 ? 'hall' : m < 44 ? 'bighall' : 'cathedral';
};

/** Length × width × height (m) of a room of that equivalent size: the cube reshaped to the space's typical proportions. */
const SHAPE: Record<number, [number, number, number]> = { 1: [1.35, 1, 0.6], 2: [1.7, 1.05, 0.62], 3: [1.15, 1, 0.65] };
export function roomDims(p: Params): [number, number, number] {
  const d = derive(p), side = roomM(p), s = SHAPE[d.space] ?? [1, 1, 1];
  const k = side / Math.cbrt(s[0] * s[1] * s[2]);
  // a closet still has a ceiling to stand under: low rooms get taller at the same volume
  const h = Math.max(s[2] * k, Math.min(2.2, side * 1.05)), f = Math.sqrt(s[2] * k / h);
  return [s[0] * k * f, s[1] * k * f, h];
}

/**
 * The impulse response's outline in time (s) and level (dB, the early and late parts on one scale):
 * the late tail starts when the early reflections have mostly passed and falls 60 dB in each band's
 * decay time. `early` pulses sit in the space's real span with the engine's −20 dB-over-the-span
 * slope (their exact placement is random per channel in the DSP; here it is evenly jittered).
 */
export function envelope(p: Params) {
  const d = derive(p), pre = Math.min(150, Math.max(0, p.pre ?? 0)) / 1000;
  // a bigger room's walls answer later (reverb_v2.rs `er_span_ms`)
  const erS = Math.min(300, d.sp.erMs * d.room) / 1000;
  const erLvl = d.sp.erGain * Math.min(100, Math.max(0, p.early ?? 50)) / 50;
  const onset = pre + erS * 0.3;
  const lateDb = 20 * Math.log10(d.sp.lateGain);
  const early: { t: number; db: number }[] = [];
  if (erS > 0 && erLvl > 0) {
    const n = 24;
    for (let i = 0; i < n; i++) {
      const pos = (i + 0.5 + 0.4 * Math.sin(i * 2.399)) / n;
      early.push({ t: pre + pos * erS, db: 20 * Math.log10(erLvl * Math.exp(-2.3 * pos)) });
    }
  }
  return { ...d, pre, onset, lateDb, early, end: onset + Math.max(d.tMid, d.tLow) };
}

/** The decay a drag of the tail end to time `t` (s) means: the mid band reaching −60 dB there. */
export const decayAt = (p: Params, t: number) => Math.min(MAX_DECAY, Math.max(MIN_DECAY, t - envelope(p).onset));

/** A round time span the envelope axis shows: the longest band's decay plus some room, at least 0.5 s. */
export function timeSpan(p: Params): number {
  const e = envelope(p), need = Math.max(0.5, e.end * 1.12);
  return [0.5, 0.75, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 12, 16, 20, 25, 30, 40].find(s => s >= need) ?? need;
}
