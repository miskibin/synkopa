import type { FluteParam } from '../api/types';
import { knobTable, tableKnob as k, type KnobPreset, type TableKnob } from './knobTable';

export const fluteBodies = [
  { label: 'd.fl.concert', range: 'C4–C7', lo: 60, hi: 96, scale: 1 },
  { label: 'd.fl.alto', range: 'G3–G6', lo: 55, hi: 91, scale: 1.08 },
  { label: 'd.fl.traverso', range: 'D4–D6', lo: 62, hi: 86, scale: .96 },
  { label: 'd.fl.piccolo', range: 'D5–C8', lo: 74, hi: 108, scale: .68 },
] as const;

export const FLUTE_KNOBS: TableKnob<FluteParam>[] = [
  k('breath', 0, 200, 70),
  k('brightness', 0, 100, 54),
  k('vibrato', 0, 100, 48),
  k('rate', 3, 8, 5.3),
  k('attack', 10, 300, 65, true),
  k('release', 25, 500, 165, true),
  k('legato', 0, 100, 68),
  k('dynamics', 0, 100, 74),
  k('space', 0, 100, 14),
  k('tune', -100, 100, 0),
  k('section', 0, 100, 0),
  k('flutter', 0, 100, 0),
  { ...k('body', 0, 3, 0, false, false), integer: true },
];

export const FLUTE_PRESETS: KnobPreset<FluteParam>[] = [
  { name: 'Concert Solo', set: {} },
  { name: 'Alto in G', set: { body: 1, brightness: 46, breath: 83, vibrato: 51, rate: 4.7, attack: 93, release: 215 } },
  { name: 'Wooden Traverso', set: { body: 2, vibrato: 6, brightness: 71, breath: 93, attack: 35, release: 95, space: 23 } },
  { name: 'Close Whisper', set: { breath: 187, brightness: 19, vibrato: 28, attack: 115, space: 4, release: 240 } },
  { name: 'Concert Hall', set: { brightness: 60, vibrato: 64, space: 64, release: 218, attack: 81 } },
  { name: 'Flutter Tongue', set: { flutter: 86, brightness: 68, breath: 110, attack: 40, space: 21 } },
  { name: 'Piccolo', set: { body: 3, brightness: 42, breath: 95, vibrato: 37, rate: 6, attack: 47, release: 125, legato: 70, dynamics: 57 } },
  { name: 'Three Flutes', set: { section: 93, vibrato: 36, attack: 80, release: 190, space: 30, brightness: 50 } },
];

export const FLUTE = knobTable('flute', FLUTE_KNOBS, FLUTE_PRESETS);

export function fluteText(id: FluteParam, x: number) {
  if (id === 'rate') return x.toFixed(1) + ' Hz';
  return Math.round(x) + (id === 'tune' ? ' ct' : id === 'attack' || id === 'release' ? ' ms' : ' %');
}
