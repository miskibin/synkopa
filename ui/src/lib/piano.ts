// The Synkopa Piano's knobs and factory presets, as `crates/instruments/src/piano/params.rs` has them
// (compared by pianoParity.test.ts).
import type { PianoParam } from '../api/types';
import { knobTable, tableKnob as k, type KnobPreset, type TableKnob } from './knobTable';

export const PIANO_KNOBS: TableKnob<PianoParam>[] = [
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

/** What each preset changes against the defaults. */
export const PIANO_PRESETS: KnobPreset<PianoParam>[] = [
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

export const PIANO = knobTable('piano', PIANO_KNOBS, PIANO_PRESETS);
export const { knob: pianoKnob, norm: pianoNorm, denorm: pianoDenorm, defaults: pianoDefault, preset: pianoPreset, error: pianoError } = PIANO;
export const pianoText = (id: PianoParam, x: number) => (id === 'tune' ? (x > 0.5 ? '+' : '') + Math.round(x) + ' ct' : Math.round(x) + ' %');
