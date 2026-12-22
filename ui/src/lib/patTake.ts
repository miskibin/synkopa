// A pattern recording's notes as the pattern will hold them — the engine's `pat_take_notes`
// (crates/engine/src/engine/takes.rs, midi.rs `place` / `fold_loop`), mirrored for the
// in-browser mock. Pure arithmetic: positions in beats counted on from the loop's first pass.
import { TOTAL_BEATS, type Id, type Note } from '../api/types';

/** Steps per beat (midi.rs `STEPS_PER_BEAT`). */
const SPB = 4;
/** Shortest recorded note in steps (midi.rs `MIN_NOTE_STEPS`). */
export const MIN_NOTE_STEPS = 0.25;

/** One played note: key, MIDI velocity 1..127, beats counted on from the loop's first pass. */
export interface PlayedNote { ch: Id; key: number; vel: number; start: number; end: number }

/** How the take lays its notes: `grow` = the pattern extended past its end (positions as
 *  played), else folded into the loop `[la, la + span)` it cycled over. */
export interface TakeShape { grow: boolean; la: number; span: number }

/** How early (beats) a short note may be struck and still count as the take's first (midi.rs `EARLY_BEATS`). */
export const EARLY_BEATS = 0.25;

/** Where a take starts: notes count from beat `from`; earlier ones land at `lands` (the playhead then). */
export interface TakeStart { from: number; lands: number }

/** A played note that stops at beat `at`, as the take keeps it (midi.rs `MidiRecorder::end`): one still
 *  sounding when the take started begins with it, a short one struck just before too; null = over before it. */
export function endNote(n: PlayedNote, at: number, t: TakeStart): PlayedNote | null {
  if (n.start >= t.from) return { ...n, end: Math.max(n.start, at) };
  if (at > t.lands) return { ...n, start: t.lands, end: at };
  if (t.from - n.start <= EARLY_BEATS) return { ...n, start: t.lands, end: t.lands + Math.max(0, at - n.start) };
  return null;
}

/** The notes still held at `now`, as long as they have been held; early ones only once the take started. */
export const heldNotes = (open: readonly PlayedNote[], now: number, t: TakeStart): PlayedNote[] =>
  open.filter(n => n.start >= t.from || now > t.lands).map(n => { const start = n.start >= t.from ? n.start : t.lands; return { ...n, start, end: Math.max(start, now) }; });

const note = (n: PlayedNote, at: number, len: number): Note => ({
  ch: n.ch, step: at * SPB, len: Math.max(MIN_NOTE_STEPS, len * SPB), p: n.key, v: Math.min(1, Math.max(0, n.vel / 127)), trig: false,
});

/** Input quantize (midi.rs `quantize`): starts to the nearest multiple of `grid` beats, lengths kept. */
function quantize(ns: PlayedNote[], grid: number): PlayedNote[] {
  if (!(grid > 0) || !Number.isFinite(grid)) return ns;
  return ns.map(n => { const s = Math.round(n.start / grid) * grid; return { ...n, start: s, end: n.end + s - n.start }; });
}

/** The take's notes in the pattern: quantized in pattern beats, laid as played (grow) or folded
 *  into the loop, and a channel with a loop cell folds its notes into the cell. */
export function patTakeNotes(played: readonly PlayedNote[], shape: TakeShape, grid: number, loops: Readonly<Record<string, number>> = {}): Note[] {
  let out: Note[];
  if (shape.grow) {
    const last = TOTAL_BEATS - MIN_NOTE_STEPS / SPB;
    out = quantize([...played], grid)
      .filter(n => Number.isFinite(n.start) && n.start < last)
      .map(n => { const at = Math.max(0, n.start); return note(n, at, Math.min(Math.max(0, n.end - at), TOTAL_BEATS - at)); });
  } else {
    if (!(shape.span > 0)) return [];
    const { la, span } = shape;
    const inLoop = played.map(n => { const at = la + (((n.start - la) % span) + span) % span; return { ...n, start: at, end: n.end + at - n.start }; });
    out = quantize(inLoop, grid).map(n => note(n, la + (((n.start - la) % span) + span) % span, Math.min(Math.max(0, n.end - n.start), span)));
  }
  for (const n of out) {
    const l = loops[String(n.ch)];
    if (l && l > 0) n.step = Math.round((((n.step % l) + l) % l) * 1e4) / 1e4;
  }
  return out;
}
