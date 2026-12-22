// Writing with the keyboard on the Score view, as in notation programs: a caret stands on a staff,
// a letter writes the note there and moves on by the value lit in the toolbar, 0 writes a rest.
// Only the Score view has it, and only after it was turned on. The pattern keeps notes and no
// rests, so a rest is room the caret leaves behind it.
import type { Note } from '../../api/types';
import { createSignal } from '../../lib/reactive';
import { t } from '../../lib/i18n';
import { cellStep, keyOf, loop16Of, loopModeOf } from '../../lib/pattern';
import { MAX_STEP } from '../../lib/rollEdit';
import { grewSay, velProp, type RollCtx } from '../roll/types';
import { gestureOpen, moveNotes, storedOf, type Reading, type Surface } from './edit';
import { BOTTOM, clefAt, diaOf, diaToMidi, midiToDia } from './model';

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
export const stopEntry = (): void => { setCaret(null); };

const EPS = 1e-6, near = (a: number, b: number) => Math.abs(a - b) < 1e-3;
const round = (x: number) => Math.round(x * 1e6) / 1e6;

/** Turns the caret on: at the selected note, else after the last one. */
export function startEntry(ctx: RollCtx, r: Reading | null): void {
  if (!r) return;
  const heard = r.score.events.map((e, k) => ({ e, i: e.rest ? -1 : storedOf(r, ctx, k) })).filter(x => !x.e.rest);
  const picked = heard.find(x => ctx.sel().has(x.i))?.e;
  const last = picked ?? heard.reduce<(typeof heard)[number]['e'] | undefined>((a, { e }) => (!a || e.onset + e.lenSteps > a.onset + a.lenSteps + EPS ? e : a), undefined);
  const five = r.page.systems[0]?.staves.filter(b => b.staff) ?? [], staff = (last?.staff ?? five[0]?.staff ?? 1) as 1 | 2;
  ctx.setSel(new Set());
  setCaret({ step: !last ? 0 : picked ? last.onset : round(last.onset + last.lenSteps), staff, near: last ? diaOf(last) : middle(r, staff), made: null });
  ctx.say(t('b.pr.entryOn'));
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
/** After a click on the page: the caret stands behind a note it wrote, on a note that was there. */
export function entryClicked(ctx: RollCtx, r: Reading, staff: number | undefined): void {
  const c = caret(), i = [...ctx.sel()].pop(), n = i == null ? undefined : ctx.notes()[i];
  if (!c || !n) return;
  const old = r.was.some(x => same(x, n)), p = keyOf(n, ctx.ch());
  setCaret({ step: old ? n.step : round(n.step + n.len), staff: staff === 1 || staff === 2 ? staff : c.staff, near: midiToDia(p, r.score.fifths), made: { step: n.step, len: n.len, keys: [p], was: c.near } });
}

const same = (a: Note, b: Note) => a.ch === b.ch && near(a.step, b.step) && near(a.len, b.len) && a.p === b.p;
/** The places the caret stops at: where something starts or ends on its staff, and the bar lines. */
function stops(r: Reading, staff: number): number[] {
  const at = new Set<number>([0, r.page.steps]);
  for (const e of r.score.events) if (e.staff === staff && e.voice === 1) {
    // a tied note is one note
    if (!e.tieStop) at.add(round(e.onset));
    if (!e.tieStart) at.add(round(e.onset + e.lenSteps));
  }
  for (let s = 0; s < r.page.steps; s += r.page.barSteps) at.add(round(s));
  return [...at].sort((a, b) => a - b);
}
/** The pattern without what the staff's upper voice starts in [from, to): the caret writes over it,
 *  as in a notation program. What was read may be a few keys old, so notes are known by content. */
function cleared(ctx: RollCtx, r: Reading, staff: number, from: number, to: number): Note[] {
  const gone: Note[] = [];
  for (const e of r.score.events)
    if (!e.rest && !e.tieStop && e.noteIx != null && e.staff === staff && e.voice === 1 && e.onset >= from - EPS && e.onset < to - EPS) gone.push(r.was[r.notes[e.noteIx]]);
  return ctx.notes().filter(n => !gone.some(g => g && same(g, n)));
}
/** The keys written last, where they still are. */
const lastMade = (ctx: RollCtx, c: Caret): number[] => {
  const m = c.made, ch = ctx.ch();
  return m ? ctx.notes().flatMap((n, i) => (n.ch === ch.id && near(n.step, cellStep(ctx.pt(), ch.id, m.step)) && near(n.len, m.len) && m.keys.includes(keyOf(n, ch)) ? [i] : [])) : [];
};
/** True when a note may start here: a loop set by hand ends the channel's notes. */
function fits(ctx: RollCtx, step: number, len: number): boolean {
  const loop = loop16Of(ctx.pt(), ctx.ch().id);
  if (loop > 0 && !loopModeOf(ctx.pt(), ctx.ch().id) && step >= loop - EPS) { ctx.say(t('b.pr.entryLoop')); return false; }
  if (step + len > MAX_STEP) { ctx.say(t('b.pe.noFit')); return false; }
  return true;
}
const where = (ctx: RollCtx, r: Reading, step: number) => ctx.say(t('b.pr.entryAt', { bar: Math.floor(step / r.page.barSteps + EPS) + 1, beat: Math.round((step % r.page.barSteps) / 4 * 100) / 100 + 1 }));

function letter(ctx: RollCtx, r: Reading, c: Caret, to: number, chord: boolean): void {
  const ch = ctx.ch(), f = r.score.fifths, on = chord ? c.made : null, step = on?.step ?? c.step, len = on?.len ?? (ctx.lastLen() || 1);
  // a chord builds upwards; a melody goes the short way, after a chord from the note it was built on
  const from = !on && c.made && c.made.keys.length > 1 ? midiToDia(c.made.keys[0], f) : c.near;
  const up = (((to - from) % 7) + 7) % 7, d = on ? from + (up || 7) : from + (up > 3 ? up - 7 : up), p = diaToMidi(d, f);
  if (!fits(ctx, step, len)) return;
  if (d < 0 || d > 74) return ctx.say(t('b.pe.noFit'));
  const keep = chord ? ctx.notes().slice() : cleared(ctx, r, c.staff, step, step + len), before = ctx.pt().len;
  ctx.setSel(new Set());
  ctx.commitNotes([...keep, { ch: ch.id, step: cellStep(ctx.pt(), ch.id, step), len, trig: false, p, ...velProp(ctx) }], t('b.pe.gestNew'));
  grewSay(ctx, before);
  ctx.setLastLen(len, false);
  ctx.audition(p, ctx.lastVel());
  setCaret({ ...c, step: round(step + len), near: d, made: { step, len, keys: on ? [...on.keys, p] : [p], was: on ? on.was : from } });
}
function rest(ctx: RollCtx, r: Reading, c: Caret): void {
  const len = ctx.lastLen() || 1;
  if (!fits(ctx, c.step, len)) return;
  const keep = cleared(ctx, r, c.staff, c.step, c.step + len);
  ctx.setSel(new Set());
  if (keep.length < ctx.notes().length) ctx.commitNotes(keep, t('b.pr.entryRest'));
  setCaret({ ...c, step: round(c.step + len), made: null });
  where(ctx, r, c.step + len);
}
/** Takes back what is before the caret: the note just written, else the last thing on the staff. */
function back(ctx: RollCtx, r: Reading, c: Caret): void {
  const own = new Set(lastMade(ctx, c)), step = own.size ? c.made!.step : stops(r, c.staff).filter(s => s < c.step - EPS).pop();
  if (step == null) return;
  const keep = own.size ? ctx.notes().filter((_, i) => !own.has(i)) : cleared(ctx, r, c.staff, step, c.step);
  ctx.setSel(new Set());
  if (keep.length < ctx.notes().length) ctx.commitNotes(keep, t('b.pe.gestDelNotes'));
  setCaret({ ...c, step, near: own.size ? c.made!.was : c.near, made: null });
  where(ctx, r, step);
}
/** Moves the note written last: a degree, a semitone or an octave. */
function nudge(ctx: RollCtx, r: Reading, c: Caret, up: boolean, by: 'degree' | 'semitone' | 'octave'): void {
  const key = c.made?.keys[c.made.keys.length - 1], i = lastMade(ctx, c).find(k => keyOf(ctx.notes()[k], ctx.ch()) === key);
  if (i == null || key == null) return ctx.say(t('b.pr.entryNone'));
  const sign = up ? 1 : -1, was = ctx.notes()[i];
  const p = by === 'degree' ? keyOf(moveNotes(ctx.notes(), [i], 0, sign, r.score.fifths, ctx.ch())[i], ctx.ch()) : key + sign * (by === 'octave' ? 12 : 1);
  if (p < 0 || p > 127 || p === key) return;
  ctx.commitNotes(ctx.notes().map((n, k) => (k === i ? { ...was, p } : n)), t(by === 'degree' ? 'b.pr.scoreDia' : 'b.pe.transpose'));
  ctx.audition(p, was.v ?? 1);
  setCaret({ ...c, near: midiToDia(p, r.score.fifths), made: { ...c.made!, keys: [...c.made!.keys.slice(0, -1), p] } });
}

/** The letter of a key press; on a layout without Latin letters, of the key itself. */
const latin = (e: KeyboardEvent) => (/^[a-z]$/i.test(e.key) ? e.key : /^Key[A-Z]$/.test(e.code ?? '') && e.key.length === 1 && e.key > '\x7f' ? e.code.slice(3) : e.key).toLowerCase();

/** A key on the Score view. True = the caret took it. While it is off, only N turns it on. */
export function entryKey(s: Surface, e: KeyboardEvent): boolean {
  const { ctx } = s, r = s.read(), c = caret(), k = latin(e), ctrl = e.ctrlKey || e.metaKey, bare = !ctrl && !e.altKey;
  if (!r || s.tuning() || (c && gestureOpen())) return false;
  const done = () => { e.preventDefault(); e.stopPropagation(); return true; };
  if (k === 'n' && bare && !e.shiftKey) { if (!e.repeat) toggleEntry(ctx, r); return done(); }
  if (!c) return false;
  if (e.key === 'Escape') { toggleEntry(ctx, r); return done(); }
  const to = 'cdefgab'.indexOf(k);
  if (bare && k.length === 1 && to >= 0) { if (!e.repeat) letter(ctx, r, c, to, e.shiftKey); return done(); }
  if (bare && !e.shiftKey && k === '0') { if (!e.repeat) rest(ctx, r, c); return done(); }
  if (bare && !e.shiftKey && e.key === 'Backspace') { back(ctx, r, c); return done(); }
  // undoing the note just written puts the caret back where it was
  if (ctrl && !e.shiftKey && !e.altKey && k === 'z' && c.made) { setCaret({ ...c, step: c.made.step, near: c.made.was, made: null }); return false; }
  const left = e.key === 'ArrowLeft', up = e.key === 'ArrowUp';
  if ((left || e.key === 'ArrowRight') && !e.altKey && !e.shiftKey) {
    const all = ctrl ? stops(r, c.staff).filter(x => near(x / r.page.barSteps, Math.round(x / r.page.barSteps)) || x === r.page.steps) : stops(r, c.staff);
    const step = left ? all.filter(x => x < c.step - EPS).pop() : all.find(x => x > c.step + EPS);
    if (step != null) { ctx.setSel(new Set()); setCaret({ ...c, step, made: null }); where(ctx, r, step); }
    return done();
  }
  if ((up || e.key === 'ArrowDown') && !ctx.sel().size) {
    if (e.altKey) {
      const staff = up ? 1 : 2;
      if (staff !== c.staff && r.page.systems[0]?.staves.some(b => b.staff === staff)) setCaret({ ...c, staff, near: middle(r, staff), made: null });
    } else nudge(ctx, r, c, up, ctrl ? 'octave' : e.shiftKey ? 'semitone' : 'degree');
    return done();
  }
  return false;
}
