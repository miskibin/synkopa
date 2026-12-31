// The Synkopa Guitar's knobs and factory presets, as `crates/instruments/src/guitar/params.rs` has them
// (compared by guitarParity.test.ts), and how the engine shows its strings.
import type { GuitarParam } from '../api/types';
import { t, type TranslationKey } from './i18n';
import { knobTable, tableKnob as k, type KnobPreset, type TableKnob } from './knobTable';

export const GUITAR_KNOBS: TableKnob<GuitarParam>[] = [
  k('nail', 0, 100, 50),
  k('pluck', 0, 100, 60),
  k('dynamics', 0, 150, 100),
  k('strum', 0, 120, 30),
  k('mute', 0, 100, 0),
  k('vibrato', 0, 150, 100),
  k('hold', 0, 100, 60),
  k('fingers', 0, 200, 100),
  k('sustain', 25, 400, 100, true),
  k('resonance', 0, 200, 100),
  k('tune', -100, 100, 0),
  k('width', 0, 150, 100),
  k('space', 0, 100, 40),
  k('room', 0, 100, 50),
];

/** What each preset changes against the defaults. */
export const GUITAR_PRESETS: KnobPreset<GuitarParam>[] = [
  { name: 'Classical Guitar', set: {} },
  { name: 'Fingertips', set: { nail: 12, pluck: 75, fingers: 120, space: 32, room: 35 } },
  { name: 'Bright Nails', set: { nail: 85, pluck: 40, space: 36 } },
  { name: 'By the Bridge', set: { nail: 70, pluck: 10, sustain: 90, space: 30 } },
  { name: 'Over the Fretboard', set: { nail: 30, pluck: 96, sustain: 115 } },
  { name: 'Close Microphones', set: { fingers: 140, width: 115, space: 10, room: 20 } },
  { name: 'Flamenco', set: { nail: 90, pluck: 30, strum: 16, vibrato: 60, hold: 25, sustain: 70, space: 24, room: 25 } },
  { name: 'Palm Muted', set: { mute: 70, hold: 10, space: 26 } },
  { name: 'Open Strings', set: { hold: 100, sustain: 150, resonance: 180, space: 46, room: 65 } },
  { name: 'Chapel', set: { nail: 40, pluck: 70, sustain: 125, space: 70, room: 90 } },
];

export const GUITAR = knobTable('guitar', GUITAR_KNOBS, GUITAR_PRESETS);
export const guitarText = (id: GuitarParam, x: number) =>
  id === 'tune' ? (x > 0.5 ? '+' : '') + Math.round(x) + ' ct' : id === 'strum' ? Math.round(x) + ' ms' : Math.round(x) + ' %';

/** Open strings, thickest first, as the engine counts them. */
export const OPEN = [40, 45, 50, 55, 59, 64] as const;
export const STRINGS = 6, FRETS = 19;
/** What it plays; the keys below choose how. */
export const GUITAR_RANGE = [36, OPEN[5] + FRETS] as const;

const WAYS: [number, TranslationKey][] = [
  [24, 'd.gt.legato'], [25, 'd.gt.vibratoKey'], [26, 'd.gt.muteKey'], [27, 'd.gt.down'], [28, 'd.gt.harmonic'], [29, 'd.gt.slideIn'],
  [30, 'd.gt.up'], [31, 'd.gt.slideOut'], [32, 'd.gt.knock'], [33, 'd.gt.dead'], [34, 'd.gt.bend'],
];
/** The keys that, held, change how the notes above them are played. */
export const guitarSwitches = () => WAYS.map(([key, name]) => ({ key, name: t(name), on: false }));

/** Telemetry of one guitar: four bytes a string (`crates/instruments/src/guitar/bank.rs` `Seen`). */
export const GUITAR_BYTES = STRINGS * 4;
export interface StringSeen { level: number; fret: number; held: boolean; moving: boolean; node: boolean; aside: number }
/** String `s` of `strings`: level 0..1 (-89 dB .. full), finger in frets (0 open), how far it is pulled aside in semitones. */
export function stringAt(strings: Uint8Array, s: number): StringSeen {
  const o = s * 4, what = strings[o + 2];
  return { level: strings[o] / 255, fret: strings[o + 1] / 10, held: (what & 1) > 0, moving: (what & 2) > 0, node: (what & 4) > 0, aside: (strings[o + 3] - 128) / 50 };
}
