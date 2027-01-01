// Editing on the page. A press on a head selects and drags it, on the empty staff it writes a
// note, the right button sweeps notes away; the keys and the wheel change pitch and value. On a
// staff a pitch is a line or a space, altered by the key; on a tab it is a string and a fret.
// The page stands still while a gesture runs: the notes being dragged are drawn over it, and the
// notation is read again once, when the gesture is over.
import type { Channel, Note, NotationScore } from '../../api/types';
import { t } from '../../lib/i18n';
import { cloneNotes } from '../../lib/noteClone';
import { cellStep, keyOf, loop16Of, notesText, resizeNotes, snapStep, transpose } from '../../lib/pattern';
import { chosenName, naturalAt, spellOf } from '../../lib/spell';
import { fmtLen, MAX_STEP, wheelNotches } from '../../lib/rollEdit';
import { wheelEdit } from '../../state/edit';
import { grewSay, unitOf, velProp, type Box, type Mods, type RollCtx } from '../roll/types';
import { disarm, nextNote } from './accidental';
import { diaAt, diaToMidi, midiToDia, stepOfX, stringAt, systemAt, xOfStep, type Head, type Page, type StaffBox, type System } from './model';
import { FRETS, type Place } from './tab';

/** What is on screen: the engraved page and what it was made from. */
export interface Reading {
  page: Page; score: NotationScore;
  /** The stored note behind each notated one. */
  notes: readonly number[];
  /** The pattern's notes as they were read. */
  was: readonly Note[];
  /** Where each event is played on the neck (tab). */
  places: ReadonlyMap<number, Place>;
}
/** A point of the page, in staff spaces, and what is written there. */
export interface Spot { x: number; y: number; sys: System; step: number; staff: StaffBox | null; d: number; string: number }
export interface Hit { head: Head; sys: System; /** The stored note. */ i: number }
/** What a gesture shows over the still page: stored notes as they are now, their old marks faded. */
export interface Moving {
  idx: readonly number[];
  /** Events fading away. */
  gone: ReadonlySet<number>;
  /** Steps from a stored note to the repeat of the channel's loop it was grabbed in. */
  rep: number;
  /** The staff to draw all of them on (0 = tab); absent = each on its own. */
  staff?: number;
}
export interface Surface {
  ctx: RollCtx;
  read(): Reading | null;
  /** The page point under the pointer (null outside a page). */
  spot(e: { clientX: number; clientY: number }): Spot | null;
  /** Open strings, highest first; null without a tab staff. */
  tuning(): readonly number[] | null;
  show(m: Moving | null): void;
  marquee(b: Box | null): void;
  /** Window-level drag, once a frame; returns its teardown. */
  track(e: PointerEvent, move: (e: PointerEvent) => void, up: () => void): () => void;
  /** Scrolls the page while the drag is at its edge. */
  autoScroll(replay: (e: PointerEvent) => void): { move(e: PointerEvent): void; stop(): void };
}

// ---- reading the page

/** The stored note an event was written from, or −1 when the pattern has changed since. */
export function storedOf(r: Reading, ctx: Pick<RollCtx, 'notes' | 'ch'>, ev: number): number {
  const e = r.score.events[ev];
  if (!e || e.rest || e.noteIx == null) return -1;
  const i = r.notes[e.noteIx], n = ctx.notes()[i], was = r.was[i];
  // the index alone may name another note by now: it must also stand where this one stood
  return n && was && Math.abs(n.step - was.step) < 1e-3 && n.ch === ctx.ch().id && keyOf(n, ctx.ch()) === e.midi ? i : -1;
}
/** As `storedOf`, and for a note the wheel is still turning: the page keeps its old pitch until then. */
function grabbed(r: Reading, ctx: RollCtx, ev: number): number {
  const i = storedOf(r, ctx, ev), ix = r.score.events[ev]?.noteIx;
  if (i >= 0 || ix == null || wheelOn?.r !== r) return i;
  const k = r.notes[ix];
  return wheelOn.idx.includes(k) && same(ctx.notes()[k], wheelOn.seen[k]) ? k : -1;
}
/** Events of the given stored notes. */
export function eventsOf(r: Reading, ctx: RollCtx, has: (i: number) => boolean): Set<number> {
  const out = new Set<number>();
  r.score.events.forEach((e, k) => { if (!e.rest && e.noteIx != null && has(r.notes[e.noteIx]) && storedOf(r, ctx, k) >= 0) out.add(k); });
  return out;
}
export function spotOn(page: Page, x: number, y: number): Spot | null {
  const sys = systemAt(page, y);
  if (!sys) return null;
  const sy = y - sys.y, string = stringAt(sys, sy), on = string < 0 ? diaAt(sys, x, sy) : null;
  return { x, y: sy, sys, step: stepOfX(sys, x), staff: on?.staff ?? null, d: on?.d ?? 0, string };
}
/** The head under a point: the nearest within reach. */
export function hitHead(r: Reading, ctx: RollCtx, p: Spot): Hit | null {
  let best: Hit | null = null, off = Infinity;
  for (const head of p.sys.heads) {
    const dx = Math.max(0, Math.abs(p.x - head.x) - head.w / 2), dy = Math.max(0, Math.abs(p.y - head.y) - head.box);
    if (dx > 0.35 || dy > 0.25) continue;
    const d = Math.hypot(p.x - head.x, (p.y - head.y) * 1.5);
    if (d >= off) continue;
    const i = grabbed(r, ctx, head.ev);
    if (i >= 0) { off = d; best = { head, sys: p.sys, i }; }
  }
  return best;
}
/** Where a selected note's length handle stands: just before what comes at its end. */
export const HANDLE = 0.95;
export interface Span { i: number; /** Steps to the repeat of the loop it is in. */ rep: number; sys: System; x0: number; x1: number; y: number; /** The note ends on this system. */ end: boolean }
/** The selected notes' sounding lengths, as bars from their heads. */
export function spans(r: Reading, ctx: RollCtx, sel: ReadonlySet<number>): Span[] {
  const out: Span[] = [];
  if (!sel.size) return out;
  for (const sys of r.page.systems) for (const h of sys.heads) {
    // one per attack and staff, from the piece that is struck; a tied piece on a new line goes on
    const first = Math.abs(h.e.onset - sys.time[0].step) < 1e-6;
    if ((h.e.tieStop && !first) || h.e.noteIx == null || !sel.has(r.notes[h.e.noteIx])) continue;
    const i = storedOf(r, ctx, h.ev);
    if (i < 0) continue;
    const n = ctx.notes()[i], rep = repOf(ctx, n, h.e.onset), from = n.step + rep, end = from + n.len, stop = sys.time[sys.time.length - 1].step;
    if (end <= h.e.onset + 1e-6) continue;
    out.push({ i, rep, sys, x0: h.x, x1: Math.max(h.x + h.w / 2 + 0.2, xOfStep(sys, Math.min(end, stop)) - (end < stop - 1e-6 ? HANDLE : 0.4)), y: h.y, end: end <= stop + 1e-6 });
  }
  return out;
}
/** Steps from a stored note to the repeat of the loop that sounds at `onset`. */
function repOf(ctx: RollCtx, n: Note, onset: number): number {
  const loop = loop16Of(ctx.pt(), ctx.ch().id);
  return loop > 0 ? Math.round((onset - n.step) / loop) * loop : 0;
}
/** The step a click at a point writes to: the grid line or the column of notes nearest on the
 *  page, so a chord is built by clicking above a note whatever its rhythm. */
export function writeStep(p: Spot, unit: number, r: Reading): number {
  let best = Math.max(0, snapStep(p.step, unit)), off = Math.abs(xOfStep(p.sys, best) - p.x);
  if (!unit) return best;
  const stop = p.sys.time[p.sys.time.length - 1].step;
  if (best >= stop) best = Math.max(p.sys.time[0].step, stop - unit);
  for (const h of p.sys.heads) {
    const on = r.score.events[h.ev].onset, d = Math.abs(xOfStep(p.sys, on) - p.x);
    if (d < Math.min(off - 1e-6, 1)) { off = d; best = on; }
  }
  return best;
}

// ---- the edits themselves

/**
 * Moves notes `idx` by `dStep` steps and `dd` staff positions; an altered note keeps its distance
 * from the degree it is written on, and a name chosen for it goes along. The group stays together: nothing starts before the pattern,
 * ends past the last step or leaves MIDI's range.
 */
export function moveNotes(orig: readonly Note[], idx: readonly number[], dStep: number, dd: number, fifths: number, chan: Channel | undefined): Note[] {
  const sel = idx.map(i => orig[i]), out = orig.slice();
  if (!sel.length) return out;
  const d = Math.min(Math.max(dStep, -Math.min(...sel.map(n => n.step))), MAX_STEP - Math.max(...sel.map(n => n.step + n.len)));
  const own = sel.map(n => chosenName(keyOf(n, chan), n.spell)), dia = sel.map((n, k) => own[k]?.d ?? midiToDia(keyOf(n, chan), fifths)), off = sel.map((n, k) => keyOf(n, chan) - diaToMidi(dia[k], fifths));
  const fits = (k: number) => sel.every((_, j) => { const p = diaToMidi(dia[j] + k, fifths) + off[j]; return p >= 0 && p <= 127 && (dia[j] + k) >= 0 && (dia[j] + k) <= 74; });
  let go = dd;
  while (go && !fits(go)) go -= Math.sign(go);
  sel.forEach((n, k) => {
    const p = go ? diaToMidi(dia[k] + go, fifths) + off[k] : keyOf(n, chan);
    out[idx[k]] = { ...n, step: n.step + d, p, ...(go && own[k] ? { spell: spellOf(dia[k] + go, p - naturalAt(dia[k] + go)) } : {}) };
  });
  return out;
}
/** Moves notes to other strings, `ds` away, at the same pitch; as they were when one of them
 *  cannot be played there. */
export function moveStrings(notes: readonly Note[], idx: readonly number[], ds: number, from: (i: number) => number | undefined, tuning: readonly number[], chan: Channel | undefined): Note[] | null {
  const out = notes.slice();
  for (const i of idx) {
    const s = from(i);
    if (s == null) return null;
    const n = notes[i], to = s + ds, fret = keyOf(n, chan) - (tuning[to] ?? Infinity);
    if (!(fret >= 0 && fret <= FRETS)) return null;
    out[i] = { ...n, string: to + 1 };
  }
  if (idx.length === 1) {
    const i = idx[0], n = notes[i], to = out[i].string! - 1;
    return notes.some((other, k) => k !== i && other.ch === n.ch && Math.abs(other.step - n.step) < 0.05 && from(k) === to) ? null : out;
  }
  if (!idx.length) return out;
  // A string sounds one note at a time. Selected notes shift together; only
  // unselected notes on this channel can block the destination. Index those
  // attacks once, rather than scanning the pattern for every selected note.
  const selected = new Set(idx), attacks = new Map<number, Map<number, number[]>>();
  for (let k = 0; k < notes.length; k++) {
    if (selected.has(k)) continue;
    const string = from(k);
    if (string == null) continue;
    const n = notes[k];
    let strings = attacks.get(n.ch);
    if (!strings) attacks.set(n.ch, strings = new Map());
    let steps = strings.get(string);
    if (!steps) strings.set(string, steps = []);
    steps.push(n.step);
  }
  for (const strings of attacks.values()) for (const steps of strings.values()) steps.sort((a, b) => a - b);
  for (const i of idx) if (attacksNear(attacks.get(notes[i].ch)?.get(out[i].string! - 1), notes[i].step)) return null;
  return out;
}
/** Only the two neighbours of an attack in the sorted list can be the closest.
 *  Keep the original strict tolerance, including floating-point boundary behaviour. */
function attacksNear(steps: readonly number[] | undefined, step: number): boolean {
  if (!steps?.length) return false;
  let lo = 0, hi = steps.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (steps[mid] < step) lo = mid + 1; else hi = mid;
  }
  return (lo < steps.length && Math.abs(steps[lo] - step) < 0.05)
    || (lo > 0 && Math.abs(steps[lo - 1] - step) < 0.05);
}
/** The string a note is written on, by stored index. */
const stringsOf = (r: Reading): Map<number, number> => {
  const out = new Map<number, number>();
  r.places.forEach((p, ev) => { const ix = r.score.events[ev].noteIx; if (ix != null) out.set(r.notes[ix], p.string); });
  return out;
};

/** The events a gesture takes off the page for its notes. */
const marksOf = (r: Reading, ctx: RollCtx, has: (i: number) => boolean): Set<number> =>
  new Set(r.score.events.flatMap((e, k) => { const i = e.rest ? -1 : grabbed(r, ctx, k); return i >= 0 && has(i) ? [k] : []; }));

// ---- gestures

let open: (() => void) | null = null;
/** Ends the gesture that is running, as its release would (the window lost the pointer, or closes). */
export const endGesture = (): void => { open?.(); };
export const gestureOpen = (): boolean => open !== null;

/** A drag: `move` runs once the pointer has really moved, and again when Alt changes; `end` once. */
function drag(s: Surface, e: PointerEvent, cursor: string, move: (p: Spot, m: Mods) => void, end: (moved: boolean) => void): void {
  let moved = false, done = false, last = e, mods: Mods = { alt: e.altKey, shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey };
  const run = (ev: PointerEvent) => {
    last = ev;
    if (!moved && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < 3) return;
    if (!moved) { moved = true; s.ctx.setDragCursor(cursor); }
    const p = s.spot(ev);
    if (p) move(p, mods);
  };
  const edge = s.autoScroll(run);
  const unbind = s.ctx.bindMods(m => { if (m.alt !== mods.alt) { mods = m; if (moved) run(last); } });
  s.ctx.setDragging(true);
  const off = s.track(e, ev => { if (done) return; mods = { alt: ev.altKey, shift: ev.shiftKey, ctrl: ev.ctrlKey || ev.metaKey }; run(ev); if (moved) edge.move(ev); }, () => finish());
  const finish = () => {
    if (done) return;
    done = true; open = null;
    off(); unbind(); edge.stop();
    if (moved) s.ctx.setDragCursor(null);
    s.ctx.setDragging(false);
    s.ctx.hold(null);
    end(moved);
  };
  open = finish;
}

/** Drags notes (the last one leads); `made`: the open gesture of a note just written. */
function moveDrag(s: Surface, e: PointerEvent, p0: Spot, idx0: number[], opts: { clone?: () => void; made?: { g: ReturnType<RollCtx['gest']>; notes: Note[] }; rep: number; /** How far below its head the note was grabbed. */ grab?: number }): void {
  const { ctx } = s, r = s.read()!, ch = ctx.ch(), f = r.score.fifths, tuning = s.tuning(), strings = stringsOf(r);
  let idx = idx0, orig = opts.made?.notes ?? ctx.notes().slice(), g = opts.clone ? null : opts.made?.g ?? ctx.gest(t('b.pe.gestMove'));
  if (opts.made && p0.string >= 0) strings.set(idx[0], p0.string);
  let heard = keyOf(orig[idx[idx.length - 1]], ch);
  const old = new Set(idx0), gone = opts.clone || opts.made ? new Set<number>() : marksOf(r, ctx, i => old.has(i));
  if (opts.made) s.show({ idx, gone, rep: opts.rep, staff: p0.staff?.staff ?? 0 });
  drag(s, e, 'grabbing', (p, m) => {
    if (!g) {
      const c = cloneNotes(orig, idx);
      idx.forEach((i, k) => { const at = strings.get(i); if (at != null) strings.set(c.idx[k], at); });
      orig = c.notes; idx = c.idx;
      g = ctx.gest(t('b.pe.gestClone'));
      ctx.setSel(new Set(idx), true);
      ctx.say(t('b.pe.cloning', { x: notesText(idx.length) }));
    }
    const dStep = snapStep(p.step - p0.step, unitOf(ctx, m)), onTab = p0.string >= 0, line = onTab ? null : diaAt(p.sys, p.x, p.y - (opts.grab ?? 0));
    let notes = moveNotes(orig, idx, dStep, line ? line.d - p0.d : 0, f, ch);
    if (onTab && p.string >= 0 && p.string !== p0.string && tuning) notes = moveStrings(notes, idx, p.string - p0.string, i => strings.get(i), tuning, ch) ?? notes;
    g.update([ctx.notesOp(notes)]);
    s.show({ idx, gone, rep: opts.rep, staff: onTab ? 0 : line && line.staff.staff !== p0.staff?.staff ? line.staff.staff : opts.made ? p0.staff?.staff : undefined });
    const lead = notes[idx[idx.length - 1]], key = keyOf(lead, ch);
    if (key !== heard) { heard = key; ctx.hold(key, lead.v ?? 1); }
  }, moved => { g?.end(); if (!moved) { opts.clone?.(); s.show(null); } });
}

/** Drags the end of notes: their length. */
function lengthDrag(s: Surface, e: PointerEvent, p0: Spot, idx: number[], rep: number, made?: { g: ReturnType<RollCtx['gest']>; notes: Note[] }, staff?: number): void {
  const { ctx } = s, r = s.read()!, orig = made?.notes ?? ctx.notes().slice(), g = made?.g ?? ctx.gest(t('b.pe.gestLen')), held = new Set(idx);
  const gone = made ? new Set<number>() : marksOf(r, ctx, i => held.has(i)), lead = orig[idx[idx.length - 1]];
  if (made) s.show({ idx, gone, rep, staff });
  drag(s, e, 'ew-resize', (p, m) => {
    const unit = unitOf(ctx, m), room = MAX_STEP - Math.max(...idx.map(i => orig[i].step + orig[i].len));
    // a new note's end follows the pointer; an old one's moves as far as the pointer does
    const by = made ? p.step - lead.step - rep - lead.len : p.step - p0.step;
    const notes = resizeNotes(orig, idx, Math.min(by, room), unit);
    g.update([ctx.notesOp(notes)]);
    s.show({ idx, gone, rep, staff });
    const len = notes[idx[idx.length - 1]].len;
    ctx.setLastLen(len, false);
    ctx.say(t('b.pr.scoreDurSay', { x: notesText(idx.length), len: fmtLen(len) }));
  }, moved => { g.end(); if (!moved) s.show(null); });
}

/** The fret a new note on a tab gets until a number is typed: the last one touched. */
let lastFret = 0;

function writeNote(s: Surface, e: PointerEvent, p: Spot): void {
  const { ctx } = s, r = s.read()!, ch = ctx.ch(), tuning = s.tuning(), onTab = p.string >= 0;
  const unit = unitOf(ctx, { alt: e.altKey }), at = writeStep(p, unit, r), step = cellStep(ctx.pt(), ch.id, at), rep = at - step;
  const draw = e.shiftKey, len = draw ? Math.max(unit, 0.25) : ctx.lastLen() || unit || 1;
  const key = onTab ? { p: tuning![p.string] + lastFret } : nextNote(p.d, r.score.fifths), midi = key?.p ?? 128;
  if (midi > 127 || step + len > MAX_STEP) return ctx.say(t('b.pe.noFit'));
  const n: Note = { ch: ch.id, step, len, trig: false, ...key, ...velProp(ctx), ...(onTab ? { string: p.string + 1 } : {}) };
  const notes = [...ctx.notes(), n], i = notes.length - 1, before = ctx.pt().len, g = ctx.gest(t('b.pe.gestNew'));
  g.update([ctx.notesOp(notes)]);
  if (!onTab) disarm();
  grewSay(ctx, before);
  ctx.setSel(new Set([i]), true);
  ctx.hold(midi, ctx.lastVel());
  if (draw) return lengthDrag(s, e, p, [i], rep, { g, notes }, p.staff?.staff ?? 0);
  ctx.setLastLen(len, false);
  moveDrag(s, e, p, [i], { made: { g, notes }, rep });
}

function erase(s: Surface, e: PointerEvent, first: Hit | null): void {
  const { ctx } = s, r = s.read()!, notes = ctx.notes().slice(), dead = new Set<number>(), gone = new Set<number>(), g = ctx.gest(t('b.pe.gestDelNotes'));
  const take = (i: number) => {
    if (dead.has(i)) return;
    dead.add(i);
    r.score.events.forEach((v, k) => { if (v.noteIx != null && r.notes[v.noteIx] === i) gone.add(k); });
    g.update([ctx.notesOp(notes.filter((_, k) => !dead.has(k)))]);
    s.show({ idx: [], gone, rep: 0 });
  };
  // the stored notes behind the heads, as they were: taking one shifts the rest
  const was = new Map<Head, number>();
  for (const sys of r.page.systems) for (const h of sys.heads) { const i = grabbed(r, ctx, h.ev); if (i >= 0) was.set(h, i); }
  ctx.setSel(new Set());
  if (first) take(first.i);
  let from = s.spot(e);
  drag(s, e, 'not-allowed', p => {
    const a = from && from.sys === p.sys ? from : p;
    from = p;
    const far = Math.max(1, Math.ceil(Math.hypot(p.x - a.x, p.y - a.y) / 0.4));
    for (let k = 0; k <= far; k++) {
      const x = a.x + (p.x - a.x) * k / far, y = a.y + (p.y - a.y) * k / far;
      for (const h of p.sys.heads) if (Math.abs(x - h.x) <= h.w / 2 + 0.1 && Math.abs(y - h.y) <= h.box + 0.1) { const i = was.get(h); if (i != null) take(i); }
    }
  }, () => { g.end(); if (dead.size) ctx.say(t('b.pe.deleted', { x: notesText(dead.size) })); });
}

/** Ctrl+drag over the page: selects the heads in the box, on top of what was selected. */
function marquee(s: Surface, e: PointerEvent, p0: Spot): void {
  const { ctx } = s, r = s.read()!, base = new Set(ctx.sel()), y0 = p0.sys.y + p0.y;
  drag(s, e, 'crosshair', p => {
    const y1 = p.sys.y + p.y, b = { x0: Math.min(p0.x, p.x), y0: Math.min(y0, y1), x1: Math.max(p0.x, p.x), y1: Math.max(y0, y1) };
    s.marquee(b);
    const next = new Set(base);
    for (const sys of r.page.systems) for (const h of sys.heads)
      if (h.x >= b.x0 && h.x <= b.x1 && sys.y + h.y >= b.y0 && sys.y + h.y <= b.y1) { const i = storedOf(r, ctx, h.ev); if (i >= 0) next.add(i); }
    ctx.setSel(next);
  }, moved => { s.marquee(null); if (!moved) ctx.setSel(new Set()); });
}

/** The handle under a point: the end of a selected note's length bar. */
const handleAt = (s: Surface, p: Spot): Span | undefined =>
  spans(s.read()!, s.ctx, s.ctx.sel()).find(b => b.sys === p.sys && b.end && Math.abs(p.x - b.x1) < 0.55 && Math.abs(p.y - b.y) < 0.7);

/** A press on the page. */
export function press(s: Surface, e: PointerEvent): void {
  const { ctx } = s, r = s.read(), p = s.spot(e);
  if (!r || !p || open) return;
  e.preventDefault();
  const hit = hitHead(r, ctx, p);
  if (e.button === 2) return erase(s, e, hit);
  if (e.button !== 0) return;
  const ctrl = e.ctrlKey || e.metaKey, sel = ctx.sel();
  const group = (i: number) => (ctx.sel().has(i) ? [...ctx.sel()].filter(k => k !== i && ctx.notes()[k]?.ch === ctx.ch().id).concat(i) : [i]);
  const grip = !ctrl && !e.shiftKey ? handleAt(s, p) : undefined;
  if (grip && !hit) return lengthDrag(s, e, p, group(grip.i), grip.rep);
  if (!hit) {
    if (ctrl) return marquee(s, e, p);
    // nothing to write on beside the strings, nor on a head whose note is just being read again
    if ((!p.staff && p.string < 0) || onHead(p)) return;
    return writeNote(s, e, p);
  }
  const n = ctx.notes()[hit.i], toggle = () => { const next = new Set(sel); if (!next.delete(hit.i)) next.add(hit.i); ctx.setSel(next); };
  ctx.setLastLen(n.len, !!n.trig);
  ctx.setLastVel(n.v ?? 1);
  if (hit.head.string != null) lastFret = keyOf(n, ctx.ch()) - s.tuning()![hit.head.string];
  if (ctrl) toggle();
  else if (!e.shiftKey && !sel.has(hit.i)) ctx.setSel(new Set([hit.i]), true);
  ctx.hold(keyOf(n, ctx.ch()), n.v ?? 1);
  // the pitch moves from the line the head is on, not from where in the head the press landed
  const from: Spot = { ...p, ...(hit.head.string != null ? { string: hit.head.string, staff: null } : diaSpot(p, hit)) };
  moveDrag(s, e, from, group(hit.i), { clone: e.shiftKey && !ctrl ? toggle : undefined, rep: repOf(ctx, n, hit.head.e.onset), grab: p.y - hit.head.y });
}
const onHead = (p: Spot) => p.sys.heads.some(h => Math.abs(p.x - h.x) <= h.w / 2 && Math.abs(p.y - h.y) <= h.box);
const diaSpot = (p: Spot, hit: Hit) => { const on = diaAt(p.sys, hit.head.x, hit.head.y); return { staff: on?.staff ?? null, d: on?.d ?? p.d, string: -1 }; };

/** What the pointer would do at a point: its cursor, and the note a click would write. */
export function hover(s: Surface, e: PointerEvent | MouseEvent): { cursor: string; write?: { sys: System; x: number; y: number; staff: StaffBox | null; label: string; string: number } } {
  const r = s.read(), p = s.spot(e);
  if (!r || !p) return { cursor: 'default' };
  if (hitHead(r, s.ctx, p)) return { cursor: 'grab' };
  if (handleAt(s, p)) return { cursor: 'ew-resize' };
  if (e.ctrlKey || e.metaKey) return { cursor: 'crosshair' };
  const x = xOfStep(p.sys, writeStep(p, unitOf(s.ctx, { alt: e.altKey }), r));
  if (p.string >= 0) {
    const b = p.sys.staves.find(k => !k.staff)!;
    return { cursor: 'crosshair', write: { sys: p.sys, x, y: b.y + p.string * b.gap, staff: null, label: String(lastFret), string: p.string } };
  }
  if (!p.staff) return { cursor: 'default' };
  return { cursor: 'crosshair', write: { sys: p.sys, x, y: Math.round(p.y * 2 - p.staff.y * 2) / 2 + p.staff.y, staff: p.staff, label: '', string: -1 } };
}

const same = (a: Note | undefined, b: Note | undefined) => !!a && !!b && a.ch === b.ch && a.step === b.step && a.len === b.len && a.p === b.p;
let wheelAcc = 0, wheelOn: { ev: number; idx: number[]; seen: readonly Note[]; r: Reading } | null = null;
/** The wheel over a head: a degree a notch, a semitone with Shift, a fret on a tab. True = it was over one. */
export function wheel(s: Surface, e: WheelEvent): boolean {
  const { ctx } = s, r = s.read(), p = s.spot(e);
  if (!r || !p || open || e.ctrlKey || e.metaKey || e.altKey) return false;
  // the page keeps its old pitches until the burst is over: the notes stay the ones it began on
  let idx: number[] | undefined;
  const over = p.sys.heads.find(h => Math.abs(p.x - h.x) <= h.w / 2 + 0.35 && Math.abs(p.y - h.y) <= h.box + 0.25);
  if (wheelOn && wheelOn.r === r && wheelOn.idx.every(i => same(ctx.notes()[i], wheelOn!.seen[i])) && over && over.ev === wheelOn.ev) idx = wheelOn.idx;
  const hit = idx ? null : hitHead(r, ctx, p), ev = idx ? wheelOn!.ev : hit?.head.ev;
  if (hit) idx = ctx.sel().has(hit.i) ? [...ctx.sel()] : [hit.i];
  if (!idx || ev == null) { wheelOn = null; return false; }
  const w = wheelNotches(wheelAcc, e.deltaY || e.deltaX, e.deltaMode === 1);
  wheelAcc = w.acc;
  if (!w.n) return true;
  const semis = e.shiftKey || over?.string != null || hit?.head.string != null;
  const notes = semis ? transpose(ctx.notes(), idx, w.n, ctx.ch()) : moveNotes(ctx.notes(), idx, 0, w.n, r.score.fifths, ctx.ch());
  wheelEdit('scorePitch', t(semis ? 'b.pe.transpose' : 'b.pr.scoreDia'), [ctx.notesOp(notes)]);
  s.show({ idx, gone: eventsOfStored(r, idx), rep: 0 });
  wheelOn = { ev, idx, seen: notes, r };
  const lead = notes[idx[idx.length - 1]];
  ctx.audition(keyOf(lead, ctx.ch()), lead.v ?? 1);
  return true;
}
const eventsOfStored = (r: Reading, idx: readonly number[]) => {
  const selected = new Set(idx), out = new Set<number>();
  r.score.events.forEach((e, k) => { if (e.noteIx != null && selected.has(r.notes[e.noteIx])) out.add(k); });
  return out;
};

// ---- keys and values

/** Note values by their key (as in MuseScore): 1 = 64th … 7 = whole, in steps. */
export const VALUES: readonly { key: string; len: number }[] = [0.25, 0.5, 1, 2, 4, 8, 16].map((len, i) => ({ key: String(i + 1), len }));
export const isDotted = (len: number): boolean => VALUES.some(v => Math.abs(v.len * 1.5 - len) < 1e-6) || (len > 24 && Math.abs(len / 1.5 - Math.round(len / 1.5)) < 1e-6 && Math.log2(len / 24) % 1 === 0);

/** Sets the value of the selected notes, or of the next ones written when none is selected. */
export function setValue(ctx: RollCtx, next: (len: number) => number): void {
  const idx = [...ctx.sel()].filter(i => ctx.notes()[i]?.ch === ctx.ch().id);
  if (!idx.length) {
    const len = next(ctx.lastLen() || 1);
    if (len > MAX_STEP) return ctx.say(t('b.pe.noFit'));
    ctx.setLastLen(len, false);
    return ctx.say(t('b.pr.scoreDurEntry', { len: fmtLen(len) }));
  }
  const notes = ctx.notes().slice();
  for (const i of idx) notes[i] = { ...notes[i], len: next(notes[i].len), trig: false };
  if (idx.some(i => notes[i].step + notes[i].len > MAX_STEP)) return ctx.say(t('b.pe.noFit'));
  ctx.commitNotes(notes, t('b.pr.scoreDur'));
  const len = notes[idx[idx.length - 1]].len;
  ctx.setLastLen(len, false);
  ctx.say(t('b.pr.scoreDurSay', { x: notesText(idx.length), len: fmtLen(len) }));
}
export const dotted = (len: number): number => (isDotted(len) ? Math.round(len / 1.5 * 1e6) / 1e6 : len * 1.5);

/** The string a note is on: the one chosen for it when that can play it, else the one it is shown on. */
function stringNow(n: Note, shown: number | undefined, tuning: readonly number[], chan: Channel): number | undefined {
  const own = n.string == null ? undefined : n.string - 1, fret = own == null || tuning[own] == null ? -1 : keyOf(n, chan) - tuning[own];
  return fret >= 0 && fret <= FRETS ? own : shown;
}

let typed: { at: number; digits: string; sel: string } | null = null;
/** A digit typed on a tab: the selected notes' fret; two in a row make one number. */
function typeFret(s: Surface, idx: number[], digit: string, now: number): void {
  const { ctx } = s, tuning = s.tuning()!, strings = stringsOf(s.read()!), sel = idx.join();
  const two = typed && typed.sel === sel && now - typed.at < 900 && +(typed.digits + digit) <= FRETS ? typed.digits + digit : digit;
  typed = { at: now, digits: two, sel };
  const notes = ctx.notes().slice();
  for (const i of idx) {
    const k = stringNow(notes[i], strings.get(i), tuning, ctx.ch());
    if (k == null) continue;
    notes[i] = { ...notes[i], p: Math.min(127, tuning[k] + +two), string: k + 1 };
  }
  lastFret = +two;
  ctx.commitNotes(notes, t('b.pr.tabFret'));
  const lead = notes[idx[idx.length - 1]];
  ctx.audition(keyOf(lead, ctx.ch()), lead.v ?? 1);
}

/** A key on the page. True = it was handled here. */
export function key(s: Surface, e: KeyboardEvent): boolean {
  const { ctx } = s, r = s.read(), ch = ctx.ch(), ctrl = e.ctrlKey || e.metaKey, plain = !ctrl && !e.altKey && !e.shiftKey;
  if (!r) return false;
  const up = e.key === 'ArrowUp', vertical = up || e.key === 'ArrowDown';
  const digit = plain && /^[0-9]$/.test(e.key) && !(e.code || '').startsWith('Numpad'), k = e.key.toLowerCase();
  const val = digit && !s.tuning() ? VALUES.find(v => v.key === e.key) : undefined, value = plain && (k === '.' || k === 'q' || k === 'w');
  const idx = [...ctx.sel()].filter(i => ctx.notes()[i]?.ch === ch.id);
  const strings = vertical && e.altKey && !ctrl && !e.shiftKey && !!s.tuning();
  if (!(val || value || (digit && s.tuning()) || strings || (vertical && !e.altKey && !(ctrl && e.shiftKey) && idx.length && !e.shiftKey && !ctrl))) return false;
  e.preventDefault(); e.stopPropagation();
  if (open) return true; // the drag owns the notes until it ends
  if (val) setValue(ctx, () => val.len);
  else if (value) setValue(ctx, k === '.' ? dotted : k === 'q' ? len => Math.max(0.25, len / 2) : len => len * 2);
  else if (!idx.length) ctx.say(t('b.pe.noSel'));
  else if (digit) typeFret(s, idx, e.key, performance.now());
  else if (strings) {
    const at = stringsOf(r), moved = moveStrings(ctx.notes(), idx, up ? -1 : 1, i => stringNow(ctx.notes()[i], at.get(i), s.tuning()!, ch), s.tuning()!, ch);
    if (moved) ctx.commitNotes(moved, t('b.pr.tabString')); else ctx.say(t('b.pr.tabNoString'));
  } else {
    // a degree on a staff, a fret on a tab
    const by = up ? 1 : -1, tab = !!s.tuning(), notes = tab ? transpose(ctx.notes(), idx, by, ch) : moveNotes(ctx.notes(), idx, 0, by, r.score.fifths, ch), lead = notes[idx[idx.length - 1]];
    ctx.commitNotes(notes, t(tab ? 'b.pe.transpose' : 'b.pr.scoreDia'));
    ctx.audition(keyOf(lead, ch), lead.v ?? 1);
  }
  return true;
}
/** Roll keys that mean nothing on a page (its tools, slide notes, the grid's zoom, the tool
 *  popover): swallowed there. Every other roll key edits the same notes. */
export function rollOnly(e: { key: string; code: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): boolean {
  const k = e.key.toLowerCase(), ctrl = e.ctrlKey || e.metaKey;
  if (ctrl) return false;
  if (e.altKey) return !e.shiftKey && ['u', 'a', 'o', 'h'].includes(k);
  if (e.shiftKey) return /^Digit[0-4]$/.test(e.code);
  return ['p', 'b', 'd', 'e', 'c', 's'].includes(k);
}
