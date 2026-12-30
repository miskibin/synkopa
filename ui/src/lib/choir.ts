// The Synkopa Choir's knobs and factory presets, as `crates/engine/src/choir/params.rs` has them
// (compared by choirParity.test.ts), and what its panel reads from the telemetry.
import type { ChoirParam, ChoirState } from '../api/types';
import { knobTable, tableKnob as k, type KnobPreset, type TableKnob } from './knobTable';

export const CHOIR_KNOBS: TableKnob<ChoirParam>[] = [
  // who sings is asked when a note begins: no automation
  k('section', 0, 6, 0, false, false),
  k('voices', 1, 16, 12, false, false),
  k('singer', 1, 4, 1, false, false),
  k('text', 0, 3, 0, false, false),
  k('solo', 0, 1, 0, false, false),
  k('front', 0, 100, 50),
  k('open', 0, 100, 95),
  k('hum', 0, 100, 0),
  k('strength', -100, 100, 0),
  k('vibrato', 0, 120, 26),
  k('human', 0, 200, 100),
  k('life', 0, 200, 100),
  k('breath', 0, 300, 100),
  k('tone', -12, 12, 0),
  k('attack', 20, 2000, 220, true),
  k('release', 20, 4000, 140, true),
  k('glide', 25, 400, 100, true),
  k('inhale', 0, 200, 30),
  k('width', 0, 150, 80),
  k('space', 0, 100, 45),
  // a room is computed, not turned: no automation
  k('room', 0, 100, 90, false, false),
  k('tune', -100, 100, 0),
];

const solo = { voices: 1, text: 3, solo: 1, human: 130, attack: 100, release: 100, inhale: 80 };
/** What each preset changes against the defaults. */
export const CHOIR_PRESETS: KnobPreset<ChoirParam>[] = [
  { name: 'Choir', set: {} },
  { name: 'Soprano', set: { ...solo, section: 3, vibrato: 58, glide: 165, space: 38 } },
  { name: 'Alto', set: { ...solo, section: 4, vibrato: 50, glide: 155, space: 36 } },
  { name: 'Tenor', set: { ...solo, section: 5, singer: 3, vibrato: 46, life: 130, tone: -2, glide: 145, space: 34 } },
  { name: 'Baritone', set: { ...solo, section: 5, singer: 2, vibrato: 42, life: 140, tone: -3.5, glide: 143, space: 34 } },
  { name: 'Bass', set: { ...solo, section: 6, vibrato: 38, life: 140, tone: -2, attack: 110, release: 110, glide: 143, space: 34 } },
  { name: 'Quartet', set: { voices: 1, vibrato: 34, attack: 130, release: 110, inhale: 50, width: 60, space: 34, room: 70 } },
  { name: 'Chamber Choir', set: { voices: 4, attack: 150, release: 110, inhale: 45, space: 38, room: 76 } },
  { name: 'Women', set: { section: 1, open: 80, space: 48 } },
  { name: 'Men', set: { section: 2, front: 35, open: 80, space: 42 } },
  { name: 'Cathedral', set: { voices: 16, front: 30, open: 70, attack: 380, release: 320, space: 62, room: 100 } },
  { name: 'Humming', set: { hum: 100, strength: -15, breath: 60, space: 50 } },
  { name: 'Syllables', set: { voices: 8, text: 3, attack: 90, release: 90, inhale: 50, space: 38, room: 80 } },
];

export const CHOIR = knobTable('choir', CHOIR_KNOBS, CHOIR_PRESETS);

const signed = (x: number) => (x > 0 ? '+' : '') + x;
export function choirText(id: ChoirParam, x: number): string {
  switch (id) {
    case 'section': case 'voices': case 'singer': case 'text': case 'solo': return String(Math.round(x));
    case 'tune': return signed(Math.round(x)) + ' ct';
    case 'vibrato': return Math.round(x) + ' ct';
    case 'tone': return signed(Number(x.toFixed(1))) + ' dB';
    case 'attack': case 'release': return x < 1000 ? Math.round(x) + ' ms' : (x / 1000).toFixed(2) + ' s';
    case 'strength': return signed(Math.round(x)) + ' %';
    default: return Math.round(x) + ' %';
  }
}
/** The value a control writes: whole numbers, tenths for dB. */
export const choirRound = (id: ChoirParam, x: number) => (id === 'tone' ? Math.round(x * 10) / 10 : Math.round(x));

/** Sopranos, altos, tenors, basses. */
export type Part = 0 | 1 | 2 | 3;
/** The key each part is most at home on (the engine's middle registers). */
export const PART_KEY = [74, 67, 59, 50] as const;

/** Which parts a choir of `section` has. */
export function choirParts(section: number): Part[] {
  const s = Math.round(section);
  return s === 0 ? [0, 1, 2, 3] : s === 1 ? [0, 1] : s === 2 ? [2, 3] : [(s - 3) as Part];
}
/** The part that sings `key` (each engine singer decides within two semitones of these borders). */
export function partOf(section: number, key: number): Part {
  const s = Math.round(section);
  if (s === 0) return key > 66 ? 0 : key > 59 ? 1 : key > 53 ? 2 : 3;
  if (s === 1) return key > 66 ? 0 : 1;
  if (s === 2) return key < 54 ? 3 : 2;
  return (s - 3) as Part;
}
const MIDDLE = [-0.55, 0.3, -0.2, 0.55];
/** Where singer `i` of a part stands between the speakers, −1 left .. 1 right (`ChoirInst::begin`). */
export function choirSeat(c: Pick<ChoirState, 'voices' | 'width'>, part: Part, i: number): number {
  const n = Math.round(c.voices), middle = MIDDLE[part] * (n === 1 ? 0.3 : 1);
  const spread = n > 1 ? ((i / (n - 1)) * 2 - 1) * 0.42 : 0;
  return Math.max(-1, Math.min(1, middle + spread)) * (c.width / 100);
}

/** One voice of one part: a soloist. (One voice in every part is a quartet.) */
export const isSoloist = (c: Pick<ChoirState, 'voices' | 'section'>) => Math.round(c.voices) === 1 && Math.round(c.section) >= 3;

/** One singer's place on the stage: `row` 0 is the front; `size` is about a head's height. */
export interface Place { part: Part; i: number; row: number; x: number; y: number; size: number }
/** The parts as the mix has them, left to right. */
const ORDER: Part[] = [0, 2, 1, 3];
/**
 * Where a choir of `n` a part stands in a picture `W` × `H`: a block per part, singers left to right
 * as they are heard, on up to four risers so that no head hides another. The places depend on the
 * settings alone, never on what is sung.
 */
export function choirPlaces(parts: Part[], n: number, width: number, W: number, H: number): Place[] {
  const spread = 0.6 + 0.4 * Math.min(1, width / 100), block = ((W - 12) * spread) / parts.length, bend = n * parts.length > 1 ? H * 0.08 : 0;
  // heads of one row apart, and every row inside the picture
  const fits = (rows: number) => Math.min((block * 0.94 * rows) / n / 1.9, (H - bend - 6) / (2.1 + 1.05 * (rows - 1)), n === 1 ? 42 : 26);
  // as few risers as still give the largest singers
  let rows = 1;
  for (let r = 2; r <= Math.min(4, n); r++) if (fits(r) > fits(rows) * 1.05) rows = r;
  const size = fits(rows), base = (H + size * (2.1 + 1.05 * (rows - 1)) + bend) / 2;
  // shoulders of the outermost stay inside
  const reach = (parts.length / 2 - 0.03 - 0.47 / n) * block, fit = reach > 0 ? Math.min(1, (W / 2 - 1 - size) / reach) : 1;
  return ORDER.filter(p => parts.includes(p)).flatMap((part, b) => Array.from({ length: n }, (_, i) => {
    const x = W / 2 + (b - parts.length / 2 + 0.03 + (0.94 * (i + 0.5)) / n) * block * fit, row = (b * n + i) % rows, off = (x - W / 2) / (W / 2);
    return { part, i, row, x, y: base - bend - size * (0.95 + 1.05 * row) + bend * off * off, size };
  }));
}
/** Which of a part's `n` places a singer has: read from where they are heard, or, in a choir too
 *  narrow to tell, their turn `k` in the note. */
export function placeOf(s: Pick<Singer, 'part' | 'seat'>, n: number, width: number, k: number): number {
  if (n < 2) return 0;
  if (width < 40) return k % n;
  const i = ((s.seat / (width / 100) - MIDDLE[s.part]) / 0.42 + 1) / 2;
  return Math.max(0, Math.min(n - 1, Math.round(i * (n - 1))));
}

/** One singer of the telemetry (`choir::bank::Seen`). */
export interface Singer { part: Part; inhales: boolean; seat: number; level: number; key: number; front: number; open: number; shut: number }
export const SINGER_BYTES = 8;
export function singerAt(cast: Uint8Array, i: number, out: Singer): Singer {
  const o = i * SINGER_BYTES;
  out.part = ((cast[o] & 15) >> 2) as Part;
  out.inhales = (cast[o] & 16) !== 0;
  out.seat = cast[o + 1] / 127.5 - 1;
  // −40 dB .. full
  out.level = Math.max(0, (cast[o + 2] - 140) / 115);
  out.key = (cast[o + 3] | (cast[o + 4] << 8)) / 100;
  out.front = cast[o + 5] / 255; out.open = cast[o + 6] / 255; out.shut = cast[o + 7] / 255;
  return out;
}
export const newSinger = (): Singer => ({ part: 0, inhales: false, seat: 0, level: 0, key: 0, front: 0, open: 0, shut: 0 });

/** The mouths of a choir as one, each singer counting by how loud they are; `part`: only that part's. */
export interface Mouth { level: number; front: number; open: number; shut: number; inhales: boolean }
export function gather(cast: Uint8Array | undefined, n: number, out: Mouth, part?: Part): Mouth {
  let all = 0;
  out.level = out.front = out.open = out.shut = 0; out.inhales = false;
  for (let i = 0; cast && i < n; i++) {
    const s = singerAt(cast, i, one);
    if (part != null && s.part !== part) continue;
    const w = s.level * s.level;
    all += w; out.front += w * s.front; out.open += w * s.open; out.shut += w * s.shut;
    out.level = Math.max(out.level, s.level);
    out.inhales ||= s.inhales;
  }
  if (all > 0) { out.front /= all; out.open /= all; out.shut /= all; }
  return out;
}
const one = newSinger();
