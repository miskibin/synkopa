// Writing with the keyboard on the Score view, as in notation programs: a caret stands on a staff,
// a letter writes the note there and moves on by the value lit in the toolbar, 0 writes a rest.
// Only the Score view has it, and only after it was turned on. The pattern keeps notes and no
// rests, so a rest is room the caret leaves behind it.
import type { Note } from '../../api/types';
import { createSignal } from '../../lib/reactive';
import { t } from '../../lib/i18n';
import { keyOf, loop16Of, loopModeOf } from '../../lib/pattern';
import { chosenName } from '../../lib/spell';
import { MAX_STEP } from '../../lib/rollEdit';
import { grewSay, velProp, type RollCtx } from '../roll/types';
import { armed, disarm, nextNote } from './accidental';
import { gestureOpen, moveNotes, storedOf, type Reading, type Surface } from './edit';
import { BOTTOM, clefAt, diaOf, midiToDia } from './model';

export interface Caret {
  step: number; staff: 1 | 2;
  /** Staff position the next letter is written nearest to. */
  near: number;
  /** What was written last: its place, its keys from the first (a chord grows upwards), and what
   *  `near` was before it. */
  made: { step: number; len: number; keys: readonly number[]; was: number } | null;
}
const [caret, setCaret] = createSignal<Caret | null>(null);
export { caret };
export const stopEntry = (): void => { setCaret(null); done = []; undone = []; typed = []; };

/** The caret's own edits, so undo and redo put it back where each one was made. */
interface Edit { from: Caret; to: Caret; before: readonly Note[]; after: readonly Note[] }
let done: Edit[] = [], undone: Edit[] = [];
/** What was typed since the caret came on: the page is read again a moment after a key, and the
 *  next keys must know these notes before that. */
let typed: { note: Note; staff: number }[] = [];
const KEPT = 200;

const EPS = 1e-6, near = (a: number, b: number) => Math.abs(a - b) < 1e-3;
const round = (x: number) => Math.round(x * 1e6) / 1e6;

/** Turns the caret on: at the selected note, else after the last one. */
export function startEntry(ctx: RollCtx, r: Reading | null): void {
  if (!r) return;
  // a channel the page leaves out has no staff to write on
  if (!r.page.systems[0]?.staves.some(b => b.staff)) return ctx.say(t('b.pr.fullNoPart', { name: ctx.ch().name }));
  const heard = r.score.events.map((e, k) => ({ e, i: e.rest ? -1 : storedOf(r, ctx, k) })).filter(x => !x.e.rest);
  const picked = heard.find(x => ctx.sel().has(x.i))?.e;
  // the end of the channel's own notes, not of the last repeat of its loop
  const loop = loopEnd(ctx), own = heard.filter(x => x.e.onset < loop - EPS);
  const last = picked ?? own.reduce<(typeof heard)[number]['e'] | undefined>((a, { e }) => (!a || e.onset + e.lenSteps > a.onset + a.lenSteps + EPS ? e : a), undefined);
  const five = r.page.systems[0]?.staves.filter(b => b.staff) ?? [], staff = (last?.staff ?? five[0]?.staff ?? 1) as 1 | 2;
  stopEntry();
  ctx.setSel(new Set());
  setCaret({ step: !last ? 0 : picked ? last.onset : round(last.onset + last.lenSteps), staff, near: last ? diaOf(last) : middle(r, staff), made: null });
  ctx.say(t('b.pr.entryOn'));
}
/** Puts the caret at a place on a staff. */
export function enterAt(ctx: RollCtx, r: Reading, step: number, staff: number): void {
  stopEntry();
  setCaret({ step, staff: staff === 2 ? 2 : 1, near: middle(r, staff), made: null });
  where(ctx, r, step);
}
export function toggleEntry(ctx: RollCtx, r: Reading | null): void {
  if (!caret()) return startEntry(ctx, r);
  stopEntry();
  ctx.say(t('b.pr.entryOff'));
}
/** The middle line of a staff, as it sounds. */
function middle(r: Reading, staff: number): number {
  const five = r.page.systems[0]?.staves.filter(b => b.staff) ?? [], b = five.find(x => x.staff === staff) ?? five[0];
  return b ? BOTTOM[clefAt(b, 0)] + 4 - 7 * b.octave : 41;
}
/** The staves changed under the caret (another layout): it goes to one that is there. */
export function keepOnStaff(r: Reading): void {
  const c = caret(), five = r.page.systems[0]?.staves.filter(b => b.staff) ?? [];
  if (c && five.length && !five.some(b => b.staff === c.staff)) setCaret({ ...c, staff: five[0].staff as 1 | 2 });
}
/** After a click on the page: the caret stands behind a note it wrote, on a note that was there. */
export function entryClicked(ctx: RollCtx, r: Reading, staff: number | undefined): void {
  const c = caret(), i = [...ctx.sel()].pop(), n = i == null ? undefined : ctx.notes()[i];
  if (!c || !n) return;
  const old = r.was.some(x => same(x, n)), p = keyOf(n, ctx.ch());
  setCaret({ step: old ? n.step : round(n.step + n.len), staff: staff === 1 || staff === 2 ? staff : c.staff, near: diaNow(n, p, r.score.fifths), made: { step: n.step, len: n.len, keys: [p], was: c.near } });
}

/** The staff position a note is written on. */
const diaNow = (n: Note, p: number, fifths: number) => chosenName(p, n.spell)?.d ?? midiToDia(p, fifths);
const same = (a: Note, b: Note) => a.ch === b.ch && near(a.step, b.step) && near(a.len, b.len) && a.p === b.p;
/** The state of a pattern's notes, whatever their order. */
const print = (notes: readonly Note[]) => notes.map(n => `${n.ch}:${n.step.toFixed(3)}:${n.len.toFixed(3)}:${n.p ?? ''}`).sort().join();
/** Where the channel's loop starts over; its repeats are printed after it. */
const loopEnd = (ctx: RollCtx) => loop16Of(ctx.pt(), ctx.ch().id) || Infinity;
/** The places the caret stops at: where something starts or ends on its staff, and the bar lines,
 *  up to where a loop starts over (what follows is the same notes again). */
function stops(ctx: RollCtx, r: Reading, staff: number): number[] {
  const at = new Set<number>([0, r.page.steps]);
  for (const e of r.score.events) if (e.staff === staff && e.voice === 1) {
    // a tied note is one note
    if (!e.tieStop) at.add(round(e.onset));
    if (!e.tieStart) at.add(round(e.onset + e.lenSteps));
  }
  for (let s = 0; s < r.page.steps; s += r.page.barSteps) at.add(round(s));
  for (const x of typed) if (x.staff === staff && ctx.notes().some(n => same(n, x.note))) { at.add(round(x.note.step)); at.add(round(x.note.step + x.note.len)); }
  const end = loopEnd(ctx);
  if (end < Infinity) at.add(round(end));
  return [...at].filter(s => s <= end + EPS).sort((a, b) => a - b);
}
/** The pattern without what the staff's upper voice starts in [from, to): the caret writes over it,
 *  as in a notation program. What was read may be a few keys old, so notes are known by content. */
function cleared(ctx: RollCtx, r: Reading, staff: number, from: number, to: number): Note[] {
  const gone: Note[] = typed.filter(x => x.staff === staff && x.note.step >= from - EPS && x.note.step < to - EPS).map(x => x.note);
  for (const e of r.score.events)
    if (!e.rest && !e.tieStop && e.noteIx != null && e.staff === staff && e.voice === 1 && e.onset >= from - EPS && e.onset < to - EPS) {
      // a repeat of the loop is printed away from its note, which stays
      const n = r.was[r.notes[e.noteIx]];
      if (n && Math.abs(n.step - e.onset) < 0.75) gone.push(n);
    }
  return ctx.notes().filter(n => !gone.some(g => same(g, n)));
}
/** The keys written last, where they still are. */
const lastMade = (ctx: RollCtx, c: Caret): number[] => {
  const m = c.made, ch = ctx.ch();
  return m ? ctx.notes().flatMap((n, i) => (n.ch === ch.id && near(n.step, m.step) && near(n.len, m.len) && m.keys.includes(keyOf(n, ch)) ? [i] : [])) : [];
};
/** True when a note may start here: a loop set by hand ends the channel's notes. */
function fits(ctx: RollCtx, step: number, len: number): boolean {
  const loop = loop16Of(ctx.pt(), ctx.ch().id);
  if (loop > 0 && !loopModeOf(ctx.pt(), ctx.ch().id) && step >= loop - EPS) { ctx.say(t('b.pr.entryLoop')); return false; }
  if (step + len > MAX_STEP) { ctx.say(t('b.pe.noFit')); return false; }
  return true;
}
/** One edit of the caret's: the notes, and where the caret goes with them. */
function commit(ctx: RollCtx, from: Caret, to: Caret, notes: Note[], label: string): void {
  done.push({ from, to, before: ctx.notes().slice(), after: notes });
  if (done.length > KEPT) done.shift();
  undone = []; late = null;
  ctx.commitNotes(notes, label);
  setCaret(to);
}
/** A bar added or taken away (`edit`). A caret past the new end goes back to it, and the edit is a step
 *  of the caret's history, so undoing it does not take the caret off the note typed before. The
 *  selection stays on its notes: with some gone from the list, the others have new places in it. */
export function barEdit(ctx: RollCtx, edit: () => void): void {
  const from = caret(), before = ctx.notes().slice(), len = ctx.pt().len, sel = ctx.sel();
  edit();
  const end = ctx.pt().len * 4;
  if (ctx.pt().len === len) return; // refused
  if (from && from.step > end + EPS) setCaret({ ...from, step: end, made: null });
  if (ctx.pt().len < len && sel.size) {
    const kept = before.flatMap((n, i) => (n.step < end - 1e-4 ? [i] : []));
    ctx.setSel(new Set(kept.flatMap((was, i) => (sel.has(was) ? [i] : []))));
  }
  const to = caret();
  if (!from || !to) return;
  done.push({ from, to, before, after: ctx.notes().slice() });
  if (done.length > KEPT) done.shift();
  undone = []; late = null;
}
/** An accidental put on the selected notes (`edit`). Where the caret wrote them last it knows them by
 *  their new keys, and the edit is a step of its history. */
export function accidentalEdit(ctx: RollCtx, edit: () => void): void {
  const from = caret(), before = ctx.notes().slice(), own = from ? lastMade(ctx, from) : [];
  edit();
  const after = ctx.notes().slice(), key = (n: Note) => keyOf(n, ctx.ch());
  if (!from || after.length !== before.length) return;
  for (const x of typed.slice()) {
    const i = before.findIndex(n => same(n, x.note));
    if (i >= 0 && !same(after[i], x.note)) typed.push({ note: after[i], staff: x.staff });
  }
  const to = { ...from, made: from.made && { ...from.made, keys: from.made.keys.map(k => { const i = own.find(j => key(before[j]) === k); return i == null ? k : key(after[i]); }) } };
  done.push({ from, to, before, after });
  if (done.length > KEPT) done.shift();
  undone = []; late = null;
  setCaret(to);
}
/** The caret goes along with an undo or a redo of its own edits. The state may arrive after the
 *  next press, so what the last press left behind counts too. */
let late: readonly Note[] | null = null;
function travel(ctx: RollCtx, back: boolean): void {
  const e = (back ? done : undone).pop(), now = print(ctx.notes());
  if (!e) return;
  if (now !== print(back ? e.after : e.before) && !(late && now === print(late))) { done = []; undone = []; late = null; return; }
  (back ? undone : done).push(e);
  late = ctx.notes().slice();
  setCaret({ ...(back ? e.from : e.to) });
}
const where = (ctx: RollCtx, r: Reading, step: number) => ctx.say(t('b.pr.entryAt', { bar: Math.floor(step / r.page.barSteps + EPS) + 1, beat: Math.round((step % r.page.barSteps) / 4 * 100) / 100 + 1 }));

function letter(ctx: RollCtx, r: Reading, c: Caret, to: number, chord: boolean): void {
  const ch = ctx.ch(), f = r.score.fifths, on = chord ? c.made : null, step = on?.step ?? c.step, len = on?.len ?? (ctx.lastLen() || 1);
  // a chord builds upwards; a melody goes the short way, after a chord from the note it was built on
  const from = !on && c.made && c.made.keys.length > 1 ? midiToDia(c.made.keys[0], f) : c.near;
  const up = (((to - from) % 7) + 7) % 7, d = on ? from + (up || 7) : from + (up > 3 ? up - 7 : up), key = nextNote(d, f);
  if (!fits(ctx, step, len)) return;
  if (d < 0 || d > 74 || !key) return ctx.say(t('b.pe.noFit'));
  const p = key.p!;
  const keep = chord ? ctx.notes().slice() : cleared(ctx, r, c.staff, step, step + len), before = ctx.pt().len;
  ctx.setSel(new Set());
  // the step as it is: past the end of an automatic loop, the loop grows
  const note: Note = { ch: ch.id, step, len, trig: false, ...key, ...velProp(ctx) };
  commit(ctx, c, { ...c, step: round(step + len), near: d, made: { step, len, keys: on ? [...on.keys, p] : [p], was: on ? on.was : from } }, [...keep, note], t('b.pe.gestNew'));
  typed.push({ note, staff: c.staff });
  disarm();
  grewSay(ctx, before);
  ctx.setLastLen(len, false);
  ctx.audition(p, ctx.lastVel());
}
function rest(ctx: RollCtx, r: Reading, c: Caret): void {
  const len = ctx.lastLen() || 1;
  if (!fits(ctx, c.step, len)) return;
  const keep = cleared(ctx, r, c.staff, c.step, c.step + len), to = { ...c, step: round(c.step + len), made: null };
  ctx.setSel(new Set());
  if (keep.length < ctx.notes().length) commit(ctx, c, to, keep, t('b.pr.entryRest')); else setCaret(to);
  where(ctx, r, c.step + len);
}
/** Takes back what is before the caret: the note just written, else the last thing on the staff. */
function back(ctx: RollCtx, r: Reading, c: Caret): void {
  const own = new Set(lastMade(ctx, c)), step = own.size ? c.made!.step : stops(ctx, r, c.staff).filter(s => s < c.step - EPS).pop();
  if (step == null) return;
  const keep = own.size ? ctx.notes().filter((_, i) => !own.has(i)) : cleared(ctx, r, c.staff, step, c.step);
  const to = { ...c, step, near: own.size ? c.made!.was : c.near, made: null };
  ctx.setSel(new Set());
  if (keep.length < ctx.notes().length) commit(ctx, c, to, keep, t('b.pe.gestDelNotes')); else setCaret(to);
  where(ctx, r, step);
}
/** Moves the note written last: a degree, a semitone or an octave. */
function nudge(ctx: RollCtx, r: Reading, c: Caret, up: boolean, by: 'degree' | 'semitone' | 'octave'): void {
  const key = c.made?.keys[c.made.keys.length - 1], i = lastMade(ctx, c).find(k => keyOf(ctx.notes()[k], ctx.ch()) === key);
  if (i == null || key == null) return ctx.say(t('b.pr.entryNone'));
  const sign = up ? 1 : -1, was = ctx.notes()[i];
  const moved = by === 'degree' ? moveNotes(ctx.notes(), [i], 0, sign, r.score.fifths, ctx.ch())[i] : { ...was, p: key + sign * (by === 'octave' ? 12 : 1) }, p = keyOf(moved, ctx.ch());
  if (p < 0 || p > 127 || p === key) return;
  const note = { ...moved, p };
  commit(ctx, c, { ...c, near: diaNow(note, p, r.score.fifths), made: { ...c.made!, keys: [...c.made!.keys.slice(0, -1), p] } }, ctx.notes().map((n, k) => (k === i ? note : n)), t(by === 'degree' ? 'b.pr.scoreDia' : 'b.pe.transpose'));
  typed.push({ note, staff: c.staff });
  ctx.audition(p, was.v ?? 1);
}

/** The letter of a key press; on a layout without Latin letters, of the key itself. */
const latin = (e: KeyboardEvent) => (/^[a-z]$/i.test(e.key) ? e.key : /^Key[A-Z]$/.test(e.code ?? '') && e.key.length === 1 && e.key > '\x7f' ? e.code.slice(3) : e.key).toLowerCase();

/** A key on the Score view. True = the caret took it. While it is off, only N turns it on. */
export function entryKey(s: Surface, e: KeyboardEvent): boolean {
  const { ctx } = s, r = s.read(), c = caret(), k = latin(e), ctrl = e.ctrlKey || e.metaKey, bare = !ctrl && !e.altKey;
  if (!r || s.tuning() || (c && gestureOpen())) return false;
  const took = () => { e.preventDefault(); e.stopPropagation(); return true; };
  if (k === 'n' && bare && !e.shiftKey) { if (!e.repeat) toggleEntry(ctx, r); return took(); }
  if (!c) return false;
  if (e.key === 'Escape') { if (armed() != null) disarm(); toggleEntry(ctx, r); return took(); }
  const to = 'cdefgab'.indexOf(k);
  if (bare && k.length === 1 && to >= 0) { if (!e.repeat) letter(ctx, r, c, to, e.shiftKey); return took(); }
  if (bare && !e.shiftKey && k === '0') { if (!e.repeat) rest(ctx, r, c); return took(); }
  if (bare && !e.shiftKey && e.key === 'Backspace') { back(ctx, r, c); return took(); }
  // the app undoes; the caret goes back with its own edits
  if (ctrl && !e.altKey && (k === 'z' || k === 'y')) { travel(ctx, k === 'z' && !e.shiftKey); return false; }
  const left = e.key === 'ArrowLeft', up = e.key === 'ArrowUp';
  if ((left || e.key === 'ArrowRight') && !e.altKey && !e.shiftKey) {
    const every = stops(ctx, r, c.staff), all = ctrl ? every.filter(x => near(x / r.page.barSteps, Math.round(x / r.page.barSteps)) || x === every[every.length - 1]) : every;
    const step = left ? all.filter(x => x < c.step - EPS).pop() : all.find(x => x > c.step + EPS);
    if (step != null) { ctx.setSel(new Set()); setCaret({ ...c, step, made: null }); where(ctx, r, step); }
    return took();
  }
  if ((up || e.key === 'ArrowDown') && !ctx.sel().size) {
    if (e.altKey) {
      const staff = up ? 1 : 2;
      if (staff !== c.staff && r.page.systems[0]?.staves.some(b => b.staff === staff)) setCaret({ ...c, staff, near: middle(r, staff), made: null });
    } else nudge(ctx, r, c, up, ctrl ? 'octave' : e.shiftKey ? 'semitone' : 'degree');
    return took();
  }
  return false;
}
