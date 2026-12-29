// The Synkopa Piano's knobs and factory presets, as `crates/engine/src/piano/params.rs` has them
// (compared by pianoParity.test.ts).
import type { PianoParam, PianoState } from '../api/types';

export interface PianoKnob { id: PianoParam; min: number; max: number; def: number; log: boolean; live: boolean }
const k = (id: PianoParam, min: number, max: number, def: number, log = false, live = true): PianoKnob => ({ id, min, max, def, log, live });

export const PIANO_KNOBS: PianoKnob[] = [
  k('hammer', 0, 100, 50),
  k('dynamics', 0, 150, 100),
  k('unison', 0, 200, 100),
  k('sustain', 25, 400, 100, true),
  k('resonance', 0, 200, 100),
  k('action', 0, 200, 100),
  k('lid', 0, 100, 100),
  k('distance', 0, 100, 30),
  k('width', 0, 150, 90),
  k('space', 0, 100, 40),
  // a room is computed, not turned: no automation
  k('room', 0, 100, 80, false, false),
  k('tune', -100, 100, 0),
  k('pedal', 0, 100, 0),
  k('soft', 0, 100, 0),
];
const BY_ID = Object.fromEntries(PIANO_KNOBS.map(x => [x.id, x])) as Record<PianoParam, PianoKnob>;
export const pianoKnob = (id: PianoParam) => BY_ID[id];

const c01 = (x: number) => Math.min(1, Math.max(0, x));
export function pianoNorm(id: PianoParam, x: number): number {
  const q = BY_ID[id], v = Math.min(q.max, Math.max(q.min, x));
  return q.log ? Math.log(v / q.min) / Math.log(q.max / q.min) : (v - q.min) / (q.max - q.min);
}
export function pianoDenorm(id: PianoParam, v: number): number {
  const q = BY_ID[id];
  return q.log ? q.min * Math.pow(q.max / q.min, c01(v)) : q.min + (q.max - q.min) * c01(v);
}
export const pianoText = (id: PianoParam, x: number) => (id === 'tune' ? (x > 0.5 ? '+' : '') + Math.round(x) + ' ct' : Math.round(x) + ' %');

export const pianoDefault = (): PianoState => ({ preset: null, ...(Object.fromEntries(PIANO_KNOBS.map(q => [q.id, q.def])) as Record<PianoParam, number>) });

/** What each preset changes against the defaults. */
export const PIANO_PRESETS: { name: string; set: Partial<Record<PianoParam, number>> }[] = [
  { name: 'Concert Grand', set: {} },
  { name: 'Nocturne', set: { hammer: 36, sustain: 120, resonance: 130, distance: 38, space: 50, soft: 35 } },
  { name: 'Recital Hall', set: { distance: 35, space: 42, room: 58 } },
  { name: 'Recording Studio', set: { distance: 14, space: 24, room: 26 } },
  { name: 'Close Strings', set: { resonance: 120, action: 130, distance: 0, width: 115, space: 14, room: 45 } },
  { name: 'Jazz Trio', set: { hammer: 60, lid: 45, distance: 10, space: 24, room: 20 } },
  { name: 'Bright Pop', set: { hammer: 78, dynamics: 72, distance: 5, width: 110, space: 20, room: 40 } },
  { name: 'Felt', set: { hammer: 8, dynamics: 80, action: 165, lid: 55, distance: 4, space: 26, room: 35, soft: 100 } },
  { name: 'Cathedral', set: { sustain: 125, distance: 50, space: 62, room: 100 } },
  { name: 'Open Strings', set: { sustain: 150, resonance: 200, space: 46, room: 86, pedal: 100 } },
];
export function pianoPreset(name: string): PianoState | null {
  const p = PIANO_PRESETS.find(x => x.name === name);
  return p ? { ...pianoDefault(), ...p.set, preset: p.name } : null;
}

/** Why the engine would refuse these settings, or null. */
export function pianoError(s: PianoState): string | null {
  const bad = PIANO_KNOBS.find(q => !(s[q.id] >= q.min && s[q.id] <= q.max));
  return bad ? `piano ${bad.id} must be ${bad.min}..${bad.max}` : null;
}
