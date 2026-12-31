// The ♯ ♭ ♮ buttons of the Score view. On selected notes a button writes them with that accidental,
// on the line they stand on, and pressed again takes it off; with nothing selected it waits for the
// next note written, as in notation programs.
import type { Note } from '../../api/types';
import { t } from '../../lib/i18n';
import { keyOf, notesText } from '../../lib/pattern';
import { createSignal } from '../../lib/reactive';
import { chosenName, naturalAt, spellOf, type Accidental } from '../../lib/spell';
import type { RollCtx } from '../roll/types';
import { gestureOpen, storedOf, type Reading } from './edit';
import { accidentalEdit } from './entry';
import type { GlyphName } from './glyphs';
import { diaOf, diaToMidi, keyAlter, midiToDia } from './model';

export const SIGN: Record<Accidental, string> = { [-1]: '♭', 0: '♮', 1: '♯' };
export const signGlyph = (a: number): GlyphName => (a > 0 ? 'sharp' : a < 0 ? 'flat' : 'natural');

/** The accidental the next note gets. */
const [armed, setArmed] = createSignal<Accidental | null>(null);
/** The button that is lit: what the selected notes share, else what the next note gets. */
const [lit, setLit] = createSignal<Accidental | null>(null);
export { armed, lit, setLit };
export const disarm = (): void => { setArmed(null); };

/** The next note at a staff position: its key in the signature, or with the accidental that was
 *  waiting for it. Null when that is no key at all. */
export function nextNote(d: number, fifths: number): Pick<Note, 'p' | 'spell'> | null {
  const a = armed();
  if (a == null) return { p: diaToMidi(d, fifths) };
  const p = naturalAt(d) + a;
  return p < 0 || p > 127 ? null : { p, spell: spellOf(d, a) };
}

const picked = (ctx: RollCtx) => [...ctx.sel()].filter(i => ctx.notes()[i]?.ch === ctx.ch().id);
/** How the notes are written now: under the name chosen for them, else as the page has them. */
function namesOf(ctx: RollCtx, r: Reading, idx: readonly number[]): { d: number; alter: number }[] {
  const want = new Set(idx), page = new Map<number, { d: number; alter: number }>();
  r.score.events.forEach((e, k) => {
    const i = e.rest || e.noteIx == null ? -1 : r.notes[e.noteIx];
    if (want.has(i) && !page.has(i) && storedOf(r, ctx, k) >= 0) page.set(i, { d: diaOf(e), alter: e.alter! });
  });
  return idx.map(i => {
    const n = ctx.notes()[i], midi = keyOf(n, ctx.ch()), own = chosenName(midi, n.spell) ?? page.get(i);
    if (own) return own;
    const d = midiToDia(midi, r.score.fifths);
    return { d, alter: midi - naturalAt(d) };
  });
}
const inKey = (r: Reading, d: number) => keyAlter(r.score.fifths, d % 7);

export function litNow(ctx: RollCtx, r: Reading | null): Accidental | null {
  const idx = r ? picked(ctx) : [];
  if (!r || !idx.length) return armed();
  const names = namesOf(ctx, r, idx), a = names[0].alter;
  return Math.abs(a) <= 1 && names.every(x => x.alter === a && inKey(r, x.d) !== a) ? a as Accidental : null;
}

/** A press on a button. */
export function pressAccidental(ctx: RollCtx, r: Reading | null, a: Accidental): void {
  if (!r || gestureOpen()) return;
  const idx = picked(ctx);
  if (!idx.length) {
    const on = armed() !== a;
    setArmed(on ? a : null);
    return ctx.say(on ? t('b.pr.accNext', { a: SIGN[a] }) : t('b.pr.accNextOff'));
  }
  const names = namesOf(ctx, r, idx), off = names.every(x => x.alter === a && inKey(r, x.d) !== a);
  if (!off && names.every(x => x.alter === a)) return ctx.say(t('b.pr.accSame', { a: SIGN[a] }));
  const notes = ctx.notes().slice();
  for (const [k, i] of idx.entries()) {
    const { d } = names[k], alter = off ? inKey(r, d) : a, p = naturalAt(d) + alter;
    if (p < 0 || p > 127) return ctx.say(t('b.pe.noFit'));
    const { spell: _, ...n } = notes[i];
    notes[i] = off ? { ...n, p } : { ...n, p, spell: spellOf(d, alter) };
  }
  accidentalEdit(ctx, () => ctx.commitNotes(notes, t('b.pr.accLabel')));
  const lead = notes[idx[idx.length - 1]];
  ctx.audition(keyOf(lead, ctx.ch()), lead.v ?? 1);
  ctx.say(off ? t('b.pr.accOffSay', { x: notesText(idx.length) }) : t('b.pr.accSay', { x: notesText(idx.length), a: SIGN[a] }));
}
