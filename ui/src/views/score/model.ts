// What the Score view's stages hand each other: the engraver (engrave.ts) turns the engine's
// notation into systems of plain marks, the painter (paint.ts) puts them on a canvas, and the
// gestures (edit.ts) read positions back. All of it is in staff spaces — the distance between
// two staff lines — so the size on screen is the painter's business alone.
import type { NotationClef, NotationEvent } from '../../api/types';
import type { GlyphName } from './glyphs';

/** What a mark belongs to, so it can be lit: indices into the notation's events. */
type Of = { ev?: readonly number[] };
export type Mark = Of & (
  | { t: 'glyph'; g: GlyphName; x: number; y: number; k?: number }
  | { t: 'line'; x0: number; y0: number; x1: number; y1: number; w: number }
  /** A beam: a parallelogram `h` thick, its upper edge from (x0, y0) to (x1, y1). */
  | { t: 'beam'; x0: number; y0: number; x1: number; y1: number; h: number }
  /** A tie bulging by `h` (negative = upwards). */
  | { t: 'tie'; x0: number; x1: number; y: number; h: number }
  /** Centred text; `over` clears the lines behind it (tab numbers). `name`: the instrument it
   *  names, ending at `x`. */
  | { t: 'text'; s: string; x: number; y: number; size: number; over?: boolean; dim?: boolean; bad?: boolean; left?: boolean; name?: number }
);

/** A staff of a system: its top line, line count and spacing. */
export interface StaffBox {
  /** The notation's staff (1 or 2; 0 for the tab, which takes both). */
  staff: number;
  /** The instrument it belongs to: an index into what was engraved (0 when that is one). */
  part: number;
  /** The clefs it reads in, each from an x on (none on a tab). */
  clefs: { x: number; clef: NotationClef }[];
  y: number; lines: number; gap: number;
  /** Octaves the staff is written above the sound. */
  octave: number;
}
/** A notehead or a tab number: its centre in the system, and the event it draws. */
export interface Head { ev: number; e: NotationEvent; /** Its staff. */ on: StaffBox; x: number; y: number; w: number; box: number; string?: number }

export interface System {
  /** Top edge and height on the page; every other y in the system counts from `y`. */
  y: number; h: number;
  /** Left end of the staves, where the music starts, and the right barline. */
  left: number; x0: number; x1: number;
  staves: StaffBox[];
  /** The staff lines, behind everything, and the marks proper. */
  lines: Mark[]; marks: Mark[];
  heads: Head[];
  measures: { index: number; x0: number; x1: number; /** Steps. */ from: number; to: number }[];
  /** Step ↔ x: columns in order, ending at the right barline. */
  time: { step: number; x: number }[];
}
/** `barSteps`: the length of a bar, the first one where the meter changes. */
export interface Page { systems: System[]; h: number; width: number; barSteps: number; steps: number }
/** One instrument of a page as a page of its own, for the gestures: its staves and heads where
 *  they stand, its events counted from 0. `base`: the page's number of its first event. */
export function partOf(p: Page, part: number, base: number): Page {
  return { ...p, systems: p.systems.map(s => {
    const staves = s.staves.filter(b => b.part === part), mine = new Set(staves);
    return { ...s, staves, heads: s.heads.filter(h => mine.has(h.on)).map(h => ({ ...h, ev: h.ev - base })) };
  }) };
}
/** The instrument whose staff is nearest a height of the system. */
export function partAt(s: System, y: number): number {
  let best = 0, off = Infinity;
  for (const b of s.staves) {
    const foot = b.y + (b.lines - 1) * b.gap, d = y < b.y ? b.y - y : Math.max(0, y - foot);
    if (d < off) { off = d; best = b.part; }
  }
  return best;
}

/** X of a step on the system. */
export function xOfStep(s: System, step: number): number {
  const t = s.time;
  if (step <= t[0].step) return t[0].x;
  for (let i = 1; i < t.length; i++) if (step <= t[i].step) {
    const a = t[i - 1], b = t[i];
    return b.step === a.step ? b.x : a.x + (b.x - a.x) * (step - a.step) / (b.step - a.step);
  }
  return t[t.length - 1].x;
}
/** The step at an x: the inverse of `xOfStep`. */
export function stepOfX(s: System, x: number): number {
  const t = s.time;
  if (x <= t[0].x) return t[0].step;
  for (let i = 1; i < t.length; i++) if (x <= t[i].x) {
    const a = t[i - 1], b = t[i];
    return b.x === a.x ? b.step : a.step + (b.step - a.step) * (x - a.x) / (b.x - a.x);
  }
  return t[t.length - 1].step;
}
/** The system a step plays on. Systems are ordered by their ending time. */
export function systemOfStep(p: Page, step: number): System | undefined {
  const systems = p.systems;
  let lo = 0, hi = systems.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1, time = systems[mid].time;
    if (step < time[time.length - 1].step - 1e-6) hi = mid; else lo = mid + 1;
  }
  return systems[Math.min(lo, systems.length - 1)];
}
/** The system nearest a page height. Systems are non-overlapping and ordered
 *  by y; in the space between lines the closer one wins (upper one on a tie). */
export function systemAt(p: Page, y: number): System | undefined {
  const systems = p.systems;
  if (!Number.isFinite(y)) return Number.isNaN(y) ? systems[0] : undefined;
  let lo = 0, hi = systems.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1, s = systems[mid];
    if (s.y + s.h < y) lo = mid + 1; else hi = mid;
  }
  if (!lo) return systems[0];
  const above = systems[lo - 1], below = systems[lo];
  return !below || y - above.y - above.h <= Math.max(0, below.y - y) ? above : below;
}

/** Diatonic position (C-1 = 0) of a staff's bottom line: E4 and G2. */
export const BOTTOM = { treble: 37, bass: 25 } as const;
/** Diatonic position of an event's letter and octave. */
export const diaOf = (e: NotationEvent): number => (e.octave! + 1) * 7 + e.step!;
const LETTER_PC = [0, 2, 4, 5, 7, 9, 11];
const SHARPS = [3, 0, 4, 1, 5, 2, 6], FLATS = [6, 2, 5, 1, 4, 0, 3];
/** What the key signature does to a letter. */
export const keyAlter = (fifths: number, letter: number): number =>
  fifths > 0 && SHARPS.slice(0, fifths).includes(letter) ? 1 : fifths < 0 && FLATS.slice(0, -fifths).includes(letter) ? -1 : 0;
const pitchAt = (d: number, fifths: number) => {
  const letter = ((d % 7) + 7) % 7;
  return Math.floor(d / 7) * 12 + LETTER_PC[letter] + keyAlter(fifths, letter);
};
/** The pitch a staff position reads as in the key. */
export const diaToMidi = (d: number, fifths: number): number => Math.min(127, Math.max(0, pitchAt(d, fifths)));
/** The staff position a pitch reads on in the key: its own degree when it has one, else the
 *  letter below it (sharp keys) or above it (flat keys). */
export const midiToDia = (midi: number, fifths: number): number => {
  const oct = Math.floor(midi / 12) * 7;
  let near = oct, best = Infinity;
  for (let d = oct - 1; d <= oct + 7; d++) {
    const off = midi - pitchAt(d, fifths);
    const cost = Math.abs(off) * 2 + (off !== 0 && (off > 0) === (fifths < 0) ? 1 : 0);
    if (cost < best) { best = cost; near = d; }
  }
  return near;
};
/** The staff position (as it sounds) under a point of the system, on its nearest five-line staff. */
export function diaAt(s: System, x: number, y: number): { staff: StaffBox; d: number } | null {
  let best: StaffBox | null = null, off = Infinity;
  for (const b of s.staves) {
    if (!b.staff) continue;
    const v = Math.abs(y - (b.y + 2));
    if (v < off) { off = v; best = b; }
  }
  if (!best) return null;
  return { staff: best, d: BOTTOM[clefAt(best, x)] + Math.round((best.y + 4 - y) * 2) - 7 * best.octave };
}
/** The height a staff position (as it sounds) is written at. */
export const yOfDia = (b: StaffBox, x: number, d: number): number => b.y + 4 - (d + 7 * b.octave - BOTTOM[clefAt(b, x)]) / 2;
export function clefAt(b: StaffBox, x: number): NotationClef {
  let c = b.clefs[0].clef;
  for (const k of b.clefs) if (k.x <= x) c = k.clef;
  return c;
}
/** The tab string (0 = highest) under a height, or −1 away from the tab staff. */
export function stringAt(s: System, y: number): number {
  const b = s.staves.find(x => !x.staff);
  if (!b || y < b.y - b.gap || y > b.y + b.lines * b.gap) return -1;
  return Math.min(b.lines - 1, Math.max(0, Math.round((y - b.y) / b.gap)));
}
