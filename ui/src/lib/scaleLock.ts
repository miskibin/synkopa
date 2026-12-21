// Scale mode of the Piano Roll (issue #736): the song key can only be shown (Highlight), or it
// also keeps every note an edit writes on the key's degrees (Lock), or the grid shows only the
// key's rows (Fold, which locks too). Pure helpers: the roll's tools call them, tests pin them.
import type { Channel, Note } from '../api/types';
import { inScale, keyOf } from './pattern';

export type ScaleMode = 'highlight' | 'lock' | 'fold';
export const SCALE_MODES: readonly ScaleMode[] = ['highlight', 'lock', 'fold'];

/** The key the lock holds notes to: the song key's root pitch class and its 12-bit mask. */
export interface ScaleKey { root: number; mask: number }

const clampKey = (k: number) => Math.max(0, Math.min(127, k));

/** The degree of the key nearest `key` (itself when it is one). A tie (a key a semitone
 * from two degrees) goes `dir`'s way: up for dir ≥ 0, down below 0. A full (chromatic) mask
 * leaves every key as it is. */
export function snapToScale(key: number, s: ScaleKey, dir = 1): number {
  const k = clampKey(Math.round(key));
  if (inScale(k, s.root, s.mask)) return k;
  for (let d = 1; d < 12; d++) {
    const first = dir >= 0 ? k + d : k - d, second = dir >= 0 ? k - d : k + d;
    if (first >= 0 && first <= 127 && inScale(first, s.root, s.mask)) return first;
    if (second >= 0 && second <= 127 && inScale(second, s.root, s.mask)) return second;
  }
  return k;
}

/** `key` moved `steps` degrees of the key (negative: down). A key outside the key spends its
 * first step reaching the nearest degree that way, so one press always lands on the scale.
 * Stops at the ends of the MIDI range. */
export function stepDegrees(key: number, steps: number, s: ScaleKey): number {
  let k = clampKey(Math.round(key));
  const dir = Math.sign(steps);
  for (let n = Math.abs(steps); n > 0; n--) {
    let next = k + dir;
    while (next >= 0 && next <= 127 && !inScale(next, s.root, s.mask)) next += dir;
    if (next < 0 || next > 127) break;
    k = next;
  }
  return k;
}

/** The degree steps from `a` to `b` (negative: down), counted as `stepDegrees` walks: the
 * degrees passed on the way, the one landed on included and `a` itself not. So
 * `stepDegrees(a, degreesBetween(a, b))` is `b` for every degree `b`, whether or not `a` is one
 * (C#→C in C major is one step down). */
export function degreesBetween(a: number, b: number, s: ScaleKey): number {
  let n = 0;
  if (b >= a) { for (let k = a + 1; k <= b; k++) if (inScale(k, s.root, s.mask)) n++; return n; }
  for (let k = b; k < a; k++) if (inScale(k, s.root, s.mask)) n++;
  return -n;
}

/** Keys moved `steps` degrees together, the move shortened (towards 0) until every key can make
 * it inside the MIDI range: a chord at the top or bottom stops as a whole, keeping its shape. */
export function shiftDegrees(keys: readonly number[], steps: number, s: ScaleKey): number[] {
  const dir = Math.sign(steps);
  for (let n = steps; n !== 0; n -= dir) {
    const out = keys.map(k => stepDegrees(k, n, s));
    if (out.every((k, i) => degreesBetween(keys[i], k, s) === n)) return out;
  }
  return keys.slice();
}

/** The rows the folded grid shows, top to bottom (keys descending), and each key's row (−1:
 * folded away). Every degree of the key is a row; so is every key `keep` holds (notes written
 * outside the key stay visible and editable, never silently hidden). */
export interface RollRows { keys: number[]; row: Int16Array; sig: string }
export function foldRows(s: ScaleKey, keep: Iterable<number> = []): RollRows {
  const extra = new Set<number>();
  for (const k of keep) if (k >= 0 && k <= 127 && !inScale(k, s.root, s.mask)) extra.add(Math.round(k));
  const keys: number[] = [], row = new Int16Array(128).fill(-1);
  for (let k = 127; k >= 0; k--) {
    if (!inScale(k, s.root, s.mask) && !extra.has(k)) continue;
    row[k] = keys.length;
    keys.push(k);
  }
  return { keys, row, sig: `${s.root}/${s.mask}/${[...extra].sort((a, b) => a - b).join(',')}` };
}

/** Notes `idx` moved `steps` degrees of the key (the locked Shift+↑↓). Blocked as a group at
 * the ends of the MIDI range: when one note cannot move that far, none moves, so a chord keeps
 * its shape. */
export function stepNotes(notes: readonly Note[], idx: readonly number[], steps: number, s: ScaleKey, chan: Channel | undefined): Note[] {
  const keys = idx.map(i => keyOf(notes[i], chan)), moved = keys.map(k => stepDegrees(k, steps, s));
  if (!idx.length || moved.some((k, j) => degreesBetween(keys[j], k, s) !== steps)) return notes as Note[];
  const out = notes.slice();
  idx.forEach((i, j) => { out[i] = { ...notes[i], p: moved[j] }; });
  return out;
}
