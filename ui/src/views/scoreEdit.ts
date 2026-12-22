// Editing on the Score view (issue #540, part 3): the notation becomes a surface. The gestures
// mirror the Piano Roll's — a drag moves, Shift+drag clones, a drag at a head's end resizes,
// the right button sweeps deletes, the empty grid writes a note (Shift draws its length) —
// with the pitch read off the staff: a vertical move goes by diatonic position, the letter the
// head sits on altered by the key signature (`scoreView`'s tables, the engine's spelling read
// backwards), and Shift keeps the roll's semitone moves. The notation itself stays the
// engine's read: a gesture previews its offsets on the already-drawn score and a single
// re-read — after the gesture settles, never per frame — re-flows stems, beams, ties and the
// staff split. The keys are the roll's (Shift+↑↓ a semitone, Ctrl+↑↓ an octave, Shift+←→ a
// grid step) with the bare ↑↓ the roll leaves free — a degree, the staff's own row — and
// MuseScore's duration keys: 1–7 set 64th..whole, `.` the dot, Q/W halve and double.
import { t } from '../lib/i18n';
import { cloneNotes } from '../lib/noteClone';
import { keyOf, loop16Of, notesText, resizeNotes, snapStep, transpose } from '../lib/pattern';
import { fmtLen, MAX_STEP, nudgeNotes, wheelNotches } from '../lib/rollEdit';
import { segmentHitsBox } from '../lib/segment';
import { putNotes } from '../state/pattern';
import { wheelEdit } from '../state/edit';
import { rollX, type RollGeo } from './patternDraw';
import { diaToMidi, midiToDia, scoreHead, scoreHit, scoreNoteAt, scoreYToD, GAP, type ScorePlane } from './scoreView';
import { grewSay, velProp, unitOf, type Pt, type RollCtx, type RollGesture, type RollMove, type RollPtr } from './roll/types';
import type { Channel, Note, NotationScore } from '../api/types';

/** Everything the score's gestures read from the Piano Roll: the roll context, the notation
 *  answer, the geometry they share and the preview signals the painter draws. */
export interface ScoreEnv {
  ctx: RollCtx;
  /** Canvas position (x, y and the step on the time axis) — the roll's own `pos`, kw-aware. */
  posOf: (e: { clientX: number; clientY: number }) => { x: number; y: number; step: number };
  geo: () => RollGeo;
  /** The notation answer, or null before it lands (no gestures yet). */
  sp: () => { score: NotationScore; layout: 'grand' | 'treble' | 'bass' } | null;
  /** The staves as drawn: `scorePlane` of the answer's own layout. Callers read `sp()` first. */
  plane: () => ScorePlane;
  /** The drag's head offsets by pattern index, plus the notes the score was notated from —
   *  the painter resolves a previewed head against them, since the drag has already changed
   *  the live note's pitch or step. */
  setPreview: (p: ReadonlyMap<number, { dx: number; dy: number }> | undefined, src?: Note[]) => void;
  setCaret: (x: number | undefined) => void;
  setGhost: (p: { x: number; y: number } | undefined) => void;
  /** The wheel-notch accumulator (per window, like the roll's velocity wheel). */
  wheelAcc: number;
}

const fifths = (env: ScoreEnv) => env.sp()?.score.fifths ?? 0;

/** The finish of the currently open score drag, if any. Blur and teardown invoke it: a drag
 *  held past a lost pointer release would keep applying moves and block the notation read. */
let activeEnd: (() => void) | null = null;
export const endScoreGesture = (): void => { const end = activeEnd; activeEnd = null; end?.(); };
/** True while a pointer gesture is open: competing keyboard writes are suppressed until
 *  release (they would race the drag's stale note array). */
export const scoreGestureOpen = (): boolean => activeEnd !== null;
/** Guards a drag's finish against a second run — the pointer release and a blur may both
 *  arrive — and registers it as the active one while it lives. */
const onFinish = (end: () => void): { finish: () => void; done: () => boolean } => {
  let done = false;
  const finish = () => { if (done) return; done = true; activeEnd = null; end(); };
  activeEnd = () => finish();
  return { finish, done: () => done };
};

/** A pointer position in score space: the canvas point, its step, and the staff position (and
 *  the pitch that position reads as) under it. */
interface ScorePt { x: number; y: number; step: number; d: number; midi: number }
const scorePt = (env: ScoreEnv, e: { clientX: number; clientY: number }): ScorePt => {
  const p = env.posOf(e), f = fifths(env);
  const d = scoreYToD(p.y, env.plane(), env.sp()?.layout ?? 'grand', f);
  return { x: p.x, y: p.y, step: p.step, d, midi: diaToMidi(d, f) };
};
/** The roll-shaped pointer the roll's drags (`moveDrag` resize, `lenFollowDrag`) consume. */
const scorePtr = (env: ScoreEnv, e: PointerEvent): RollPtr => {
  const q = scorePt(env, e), p: Pt = { x: q.x, y: q.y, step: q.step, key: q.midi };
  return { button: e.button as 0 | 1 | 2, shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey, alt: e.altKey, p, raw: e };
};

/** The pattern note under a canvas point: the drawn head's nearest match, matched back to the
 *  stored notes with the quantization slack (the same pair the click and the colouring share).
 *  A strum-grouped head matches through the step its note started at (`src`), not the drawn
 *  onset — the same rule the colouring's `patternIx` follows. */
const hitNoteIx = (env: ScoreEnv, x: number, y: number): number => {
  const sp = env.sp();
  if (!sp) return -1;
  const hit = scoreHit(env.geo(), env.plane(), sp.score, x, y);
  if (!hit) return -1;
  return scoreNoteAt(env.ctx.notes(), env.ctx.ch().id, env.ctx.ch(), hit.midi, hit.onset, loop16Of(env.ctx.pt(), env.ctx.ch().id), hit.src);
};

const EDGE_PX = 5;

/** The drag's notes: the selection with the grabbed one last (it leads the say and the sound). */
const dragIdx = (ctx: RollCtx, i: number): number[] =>
  ctx.sel().has(i) ? [...ctx.sel()].filter(k => k !== i && ctx.notes()[k]?.ch === ctx.ch().id).concat(i) : [i];

/**
 * Moves notes `idx` by `dStep` steps and `dd` staff positions, each note keeping its own
 * distance to the key-diatonic pitch of its position (a B natural dragged a step up stays a
 * chromatic C). The move itself is grid-snapped; the group is clamped together — offsets
 * survive, no note leaves MIDI's range, nothing starts before the pattern — and the dd that
 * was actually taken comes back for the preview.
 */
export function moveDiatonic(orig: readonly Note[], idx: readonly number[], dStep: number, dd: number, fifths: number, chan: Channel | undefined): { notes: Note[]; dd: number } {
  const sel = idx.map(i => orig[i]);
  if (!sel.length) return { notes: orig as Note[], dd: 0 };
  // the group moves together, bounded on both sides: nothing starts before the pattern,
  // nothing ENDS past it (the engine rejects an end past MAX_STEP)
  const d = Math.min(Math.max(dStep, -Math.min(...sel.map(n => n.step))), MAX_STEP - Math.max(...sel.map(n => n.step + n.len)));
  const dia = sel.map(n => midiToDia(keyOf(n, chan), fifths));
  const dev = sel.map((n, k) => keyOf(n, chan) - diaToMidi(dia[k], fifths));
  let lo = -Infinity, hi = Infinity;
  for (let k = 0; k < sel.length; k++) {
    let up = dd, down = dd;
    while (up > 0 && diaToMidi(dia[k] + up, fifths) + dev[k] > 127) up--;
    while (down < 0 && diaToMidi(dia[k] + down, fifths) + dev[k] < 0) down++;
    hi = Math.min(hi, up);
    lo = Math.max(lo, down);
  }
  const ddx = Math.min(hi, Math.max(lo, dd));
  const out = orig.slice();
  for (let k = 0; k < idx.length; k++) {
    const n = orig[idx[k]];
    out[idx[k]] = { ...n, step: n.step + d, p: diaToMidi(dia[k] + ddx, fifths) + dev[k] };
  }
  return { notes: out, dd: ddx };
}

/** The move drag: diatonic pitch, grid-snapped time, one undo step; the heads that move show it
 *  at once (the preview), the notation re-reads when the gesture ends. `clone`: Shift+drag —
 *  once the pointer really moves, copies are made and moved instead (the roll's clone);
 *  released without moving, `clone` (the Shift+click) runs instead. */
export function scoreMove(env: ScoreEnv, e: RollPtr, idx0: number[], g?: RollGesture, clone?: () => void): void {
  const ctx = env.ctx, ch = ctx.ch();
  let idx = idx0, orig = ctx.notes().slice();
  let gest = clone ? null : (g ?? ctx.gest(t('b.pe.gestMove')));
  const p0 = e.p;
  let alt = e.alt, lastMove: RollMove | null = null, moved = false;
  let lastKey = keyOf(orig[idx[idx.length - 1]] ?? orig[idx[0]], ch);
  // the press lands within a head's radius, not on its centre: pitch movement measures from
  // where the press landed, so a horizontal drag keeps the grabbed pitch
  const offD = scoreYToD(p0.y, env.plane(), env.sp()?.layout ?? 'grand', fifths(env)) - midiToDia(lastKey, fifths(env));
  const run = (m: RollMove) => {
    lastMove = m;
    const q = m.p;
    if (!moved && Math.hypot(q.x - p0.x, q.y - p0.y) < 3) return;
    if (!moved && clone) {
      const r = cloneNotes(orig, idx);
      orig = r.notes; idx = r.idx;
      gest = ctx.gest(t('b.pe.gestClone'));
      gest.update([ctx.notesOp(orig)]);
      ctx.setSel(new Set(idx), true);
      ctx.say(t('b.pe.cloning', { x: notesText(idx.length) }));
    }
    if (!moved) { moved = true; ctx.setDragCursor('grabbing'); }
    if (!gest) return;
    const f = fifths(env);
    const leadD = midiToDia(keyOf(orig[idx[idx.length - 1]] ?? orig[idx[0]], ch), f);
    const dd = scoreYToD(q.y, env.plane(), env.sp()?.layout ?? 'grand', f) - leadD - offD;
    const r = moveDiatonic(orig, idx, snapStep(q.step - p0.step, unitOf(ctx, { alt })), dd, f, ch);
    gest.update([ctx.notesOp(r.notes)]);
    if (clone) {
      // the copies are not notated yet (the re-read comes on release): the ghost shows the drag
      env.setPreview(undefined);
      env.setGhost({ x: q.x, y: q.y });
    } else {
      env.setGhost(undefined);
      const prev = new Map<number, { dx: number; dy: number }>();
      for (const k of idx) prev.set(k, { dx: (r.notes[k].step - orig[k].step) * env.geo().pps, dy: -r.dd * (GAP / 2) });
      env.setPreview(prev, orig);
    }
    const ln = r.notes[idx[idx.length - 1]];
    if (ln) ctx.setLastLen(ln.len, !!ln.trig);
    if (ln && keyOf(ln, ch) !== lastKey) { lastKey = keyOf(ln, ch); ctx.hold(lastKey, ln.v ?? 1); }
  };
  const es = ctx.autoScroll(run);
  // Alt (free time) pressed or released without moving the mouse applies at once
  const unmods = ctx.bindMods(m => { if (m.alt !== alt) { alt = m.alt; if (lastMove) run(lastMove); } });
  const { finish, done } = onFinish(() => {
    cancel();
    if (moved) ctx.setDragCursor(null);
    unmods();
    es.stop();
    ctx.hold(null); // the held audition ends with the button
    env.setPreview(undefined);
    env.setGhost(undefined);
    gest?.end();
    if (!moved) clone?.();
  });
  const cancel = ctx.beginDrag({ frame: true }, m => { if (done()) return; run(m); if (moved) es.move(m); }, finish);
}

/** A press on a head: select (the click semantics the read-only surface had), then drag —
 *  move, clone (Shift) or resize (at the note's end). */
function headDown(env: ScoreEnv, e: PointerEvent, p: ScorePt, i: number): void {
  const ctx = env.ctx, ch = ctx.ch(), n = ctx.notes()[i];
  ctx.setLastLen(n.len, !!n.trig);
  ctx.setLastVel(n.v ?? 1);
  const shift = e.shiftKey && !e.ctrlKey && !e.metaKey;
  if (!shift) {
    if (e.ctrlKey || e.metaKey) {
      // the toggle-add click of the read-only surface, at press: a drag from here moves what
      // the toggle left selected (the clicked note alone when it was toggled off)
      const next = new Set(ctx.sel());
      if (next.has(i)) next.delete(i); else next.add(i);
      ctx.setSel(next, true);
    } else if (!ctx.sel().has(i)) ctx.setSel(new Set([i]), true); // a selected group keeps itself
  }
  const idx = dragIdx(ctx, i);
  // the length handle: the press within EDGE_PX of a repeat's ENGRAVED time end (a loop
  // repeat's handle sits at the repeat, not at the stored step; every repeat has its own)
  const hs = engravedHeads(env).get(i)?.heads;
  if (!shift && hs && grabEnds(env, hs).some(r => Math.abs(p.x - rollX(env.geo(), r.end)) <= EDGE_PX)) return moveResize(env, e, idx);
  ctx.hold(keyOf(n, ch), n.v ?? 1);
  if (!shift) return scoreMove(env, scorePtr(env, e), idx);
  // Shift grabs copies: the drag clones (the roll's), the plain click toggled instead
  scoreMove(env, scorePtr(env, e), idx, undefined, () => {
    const next = new Set(ctx.sel());
    if (next.has(i)) next.delete(i); else next.add(i);
    ctx.setSel(next);
  });
}

/** The length drag from a head's end: the roll's resize (relative to where the press grabbed,
 *  snapped, never shorter than a grid unit) with the length caret showing where the end lands. */
function moveResize(env: ScoreEnv, e: PointerEvent, idx: number[]): void {
  const ctx = env.ctx;
  let orig = ctx.notes().slice();
  const gest = ctx.gest(t('b.pe.gestLen'));
  const p0 = scorePtr(env, e).p;
  let alt = e.altKey, lastMove: RollMove | null = null, moved = false;
  const run = (m: RollMove) => {
    lastMove = m;
    const q = m.p;
    if (!moved && Math.hypot(q.x - p0.x, q.y - p0.y) < 3) return;
    if (!moved) { moved = true; ctx.setDragCursor('ew-resize'); }
    // the selection resizes together: never past the song's bound (the engine rejects an end
    // past MAX_STEP — the room is the latest end's)
    const room = MAX_STEP - Math.max(...idx.map(k => orig[k].step + orig[k].len));
    const notes = resizeNotes(orig, idx, Math.min(q.step - p0.step, room), unitOf(ctx, { alt }));
    gest.update([ctx.notesOp(notes)]);
    const ln = notes[idx[idx.length - 1]];
    if (ln) { env.setCaret(rollX(env.geo(), ln.step + ln.len)); ctx.setLastLen(ln.len, false); }
  };
  const es = ctx.autoScroll(run, { x: true });
  const unmods = ctx.bindMods(m => { if (m.alt !== alt) { alt = m.alt; if (lastMove) run(lastMove); } });
  const { finish, done } = onFinish(() => {
    cancel();
    if (moved) ctx.setDragCursor(null);
    unmods();
    es.stop();
    ctx.hold(null); // the held audition ends with the button
    env.setCaret(undefined);
    gest.end();
  });
  const cancel = ctx.beginDrag({ frame: true }, m => { if (done()) return; run(m); if (moved) es.move(m); }, finish);
}

/** A press on the empty staff: a new note (the last touched length, the pressed position's
 *  pitch), dragged along; Shift draws its length instead (FL), like the roll's Shift-draw. */
function createDown(env: ScoreEnv, e: PointerEvent, p: ScorePt): void {
  const ctx = env.ctx, ch = ctx.ch();
  const shift = e.shiftKey && !e.ctrlKey && !e.metaKey;
  // Alt: the grid is off (the Snap control's own promise) — the placement honours it, as the
  // grid's draw does
  const unit = unitOf(ctx, { alt: e.altKey });
  const step = snapStep(p.step, unit);
  // rounding up can land the start on a note already there: grab it instead of stacking
  const same = ctx.notes().findIndex(n => n.ch === ch.id && !n.slide && !n.muted && keyOf(n, ch) === p.midi && Math.abs(n.step - step) < 1e-6);
  if (same >= 0) return headDown(env, e, scorePt(env, e), same);
  // Shift-draw starts at one grid step and grows under the pointer (the roll's Shift-draw) —
  // the last touched length would reject valid starts near the song's end before lenFollow
  // can make its own; a plain press takes the last touched length
  const len = shift ? Math.max(unit, 0.25) : ctx.lastLen() || unit || 1;
  if (step < 0 || step + len > MAX_STEP) return;
  const n: Note = { ch: ch.id, step, len, trig: false, p: p.midi, ...velProp(ctx) };
  const notes = [...ctx.notes(), n];
  const lenBefore = ctx.pt().len;
  const g = ctx.gest(t('b.pe.gestNew'));
  g.update([ctx.notesOp(notes)]);
  grewSay(ctx, lenBefore);
  ctx.setSel(new Set([notes.length - 1]), true);
  ctx.setLastLen(len, false);
  // heard at the velocity it is written with, for as long as the button is held
  ctx.hold(p.midi, ctx.lastVel());
  if (e.shiftKey && !e.ctrlKey && !e.metaKey) return lenFollow(env, e, g, notes.length - 1, notes);
  scoreMove(env, scorePtr(env, e), [notes.length - 1], g);
}

/** The length drag of a note drawn with Shift (the roll's `lenFollowDrag` on the score). */
function lenFollow(env: ScoreEnv, e: PointerEvent, g: RollGesture, i: number, startNotes: Note[]): void {
  const ctx = env.ctx;
  let notes = startNotes;
  const p0 = scorePtr(env, e).p, start = notes[i].step;
  let moved = false;
  const run = (m: RollMove) => {
    const q = m.p;
    if (!moved && Math.hypot(q.x - p0.x, q.y - p0.y) < 3) return;
    if (!moved) { moved = true; ctx.setDragCursor('ew-resize'); }
    const u = unitOf(ctx, m), min = u || 0.25;
    const end = Math.max(snapStep(q.step, u), start + min);
    const len = Math.min(end - start, MAX_STEP - start);
    notes = notes.slice();
    notes[i] = { ...notes[i], len };
    g.update([ctx.notesOp(notes)]);
    env.setCaret(rollX(env.geo(), start + len));
    ctx.setLastLen(len, false);
  };
  const es = ctx.autoScroll(run, { x: true });
  const { finish, done } = onFinish(() => {
    cancel();
    if (moved) ctx.setDragCursor(null);
    es.stop();
    ctx.hold(null); // the held audition ends with the button
    env.setCaret(undefined);
    g.end();
  });
  const cancel = ctx.beginDrag({ frame: true }, m => { if (done()) return; run(m); if (moved) es.move(m); }, finish);
}

/** One attack of a stored note as engraved: every drawn piece's position (tie pieces keep
 *  their own heads) and the time end of the attack's last piece. */
interface Repeat { at: { x: number; y: number }[]; end: number }

/** The heads as engraved, keyed by the stored note each renders: the notation events' own
 *  positions — a chord-aware split can put a straddling dyad's upper head on the bass staff,
 *  and a loop repeat sits at its repeat, not its stored step. Events of one attack group into
 *  a repeat (a tie continues it: its head joins the positions, the end moves to the piece's
 *  end); each repeat keeps its own end, so an earlier repeat's handle stands where it reads.
 *  Notes nothing is drawn for (slides, muted, notes a loop keeps silent) are absent. */
const engravedHeads = (env: ScoreEnv): Map<number, { heads: Repeat[] }> => {
  const out = new Map<number, { heads: Repeat[] }>();
  const sp = env.sp();
  if (!sp) return out;
  const loop = loop16Of(env.ctx.pt(), env.ctx.ch().id);
  for (const ev of sp.score.events) {
    if (ev.rest || ev.midi == null) continue;
    const ix = scoreNoteAt(env.ctx.notes(), env.ctx.ch().id, env.ctx.ch(), ev.midi, ev.onset, loop, ev.srcStep);
    if (ix < 0) continue;
    const at = scoreHead(env.geo(), env.plane(), ev);
    const end = ev.onset + ev.lenSteps;
    const open = out.get(ix)?.heads.at(-1);
    // a tie continuation extends its attack (contiguity guards a stray flag); anything else —
    // a loop repeat, a fresh note — starts one
    if (open && ev.tieStop && Math.abs(open.end - ev.onset) < 1e-6) { open.at.push(at); open.end = end; continue; }
    if (out.has(ix)) out.get(ix)!.heads.push({ at: [at], end });
    else out.set(ix, { heads: [{ at: [at], end }] });
  }
  return out;
};
const HEAD_RX = GAP * 1.3, HEAD_RY = GAP * 1.1, HEAD_R = 10;

/** The repeats the point can grab an end of: a repeat ending where ANOTHER one attacks (a
 *  length that meets the loop) keeps no handle of its own — the head there wins — and any
 *  repeat's handle edits the one stored length, so nothing is lost. A repeat's own head does
 *  not cover its end: a short note's end may sit within the handle's few px of its own head,
 *  and the handle must survive (the press there resizes, as the roll's edge zone does). */
const grabEnds = (env: ScoreEnv, hs: Repeat[]): Repeat[] =>
  hs.filter(r => !hs.some(o => o !== r && o.at.some(a => Math.abs(a.x - rollX(env.geo(), r.end)) <= EDGE_PX)));

/** The note whose length handle the point grabs: `atEnd`'s few px of a repeat's time end, on
 *  the head's row — the drawn score has no mark at the end (the notation is dots), so the hover
 *  cursor is the cue, as in the roll. */
const endZoneHit = (env: ScoreEnv, x: number, y: number): number => {
  for (const [k, h] of engravedHeads(env)) {
    for (const r of grabEnds(env, h.heads)) {
      if (Math.abs(x - rollX(env.geo(), r.end)) > EDGE_PX) continue;
      if (r.at.some(a => Math.abs(y - a.y) <= HEAD_RY + 2)) return k;
    }
  }
  return -1;
};

/** The right button: the press deletes the head under it (the closest one — chord heads sit a
 *  few px apart and a right-click means one note), the drag every head the stroke crossed
 *  (FL's sweep). One undo step for the whole stroke. */
export function scoreErase(env: ScoreEnv, e: PointerEvent): void {
  const ctx = env.ctx;
  const g = ctx.gest(t('b.pe.gestDelNotes'));
  const notes = ctx.notes().slice();
  const dead = new Set<number>();
  const heads = engravedHeads(env);
  let last: { x: number; y: number } | null = null;
  const del = (m: RollMove) => {
    const a = last, p = m.p;
    if (a && p.x === a.x && p.y === a.y) return; // a stationary sample is not a sweep
    last = { x: p.x, y: p.y };
    const before = dead.size;
    if (!a) {
      let best = -1, bestD = Infinity;
      for (const [k, h] of heads) {
        if (dead.has(k)) continue;
        for (const r of h.heads) for (const at of r.at) {
          const d = Math.hypot(p.x - at.x, p.y - at.y);
          if (d <= HEAD_R && d < bestD) { bestD = d; best = k; }
        }
      }
      if (best >= 0) dead.add(best);
    } else {
      for (const [k, h] of heads) {
        if (dead.has(k)) continue;
        for (const r of h.heads) for (const at of r.at) {
          if (segmentHitsBox(a.x, a.y, p.x, p.y, at.x - HEAD_RX, at.y - HEAD_RY, at.x + HEAD_RX, at.y + HEAD_RY)) { dead.add(k); break; }
        }
      }
    }
    if (dead.size !== before) g.update([ctx.notesOp(notes.filter((_, k) => !dead.has(k)))]);
  };
  ctx.setSel(new Set<number>());
  del(scorePtr(env, e));
  const { finish, done } = onFinish(() => {
    cancel();
    g.end();
    if (dead.size) ctx.say(t('b.pe.deleted', { x: notesText(dead.size) }));
  });
  const cancel = ctx.beginDrag({ cursor: 'not-allowed' }, m => { if (!done()) del(m); }, finish);
}

/** The wheel burst's binding: the drawn head the burst started on, the live slots it edits,
 *  and a fingerprint of what those slots held at the last write — the whole note, not just
 *  its pitch. A burst's later notches still see the pre-edit engraving (the re-read waits for
 *  the idle close), so the head resolves once — and the fingerprint releases the binding when
 *  an outside edit moved, changed or removed what a slot held (a same-pitch replacement too:
 *  a deletion that shifts another note in fails on the step, a rewrite on any changed field). */
let wheelBound: { head: { midi: number; onset: number }; idx: number[]; slots: Note[]; n: number } | null = null;

/** The slot still holds the note the burst is editing: every field — a shifted-in or rewritten
 *  note fails even at the same pitch. */
const sameSlot = (a: Note | undefined, b: Note | undefined): boolean =>
  !!a && !!b && a.ch === b.ch && a.p === b.p && a.step === b.step && a.len === b.len
  && (a.v ?? 1) === (b.v ?? 1) && !!a.trig === !!b.trig && !!a.slide === !!b.slide && !!a.muted === !!b.muted;

/** The down dispatch (the caller keeps the middle-button pan; the right button sweeps). */
export function scoreDown(env: ScoreEnv, e: PointerEvent): void {
  wheelBound = null; // a press starts a new story: any wheel binding ends
  // no notation yet: no gestures at all (a right-press here would open an erase whose first
  // sample cannot read its heads — and the throw would leave the gesture open forever)
  if (!env.sp()) return;
  if (e.button === 2) return scoreErase(env, e);
  if (e.button !== 0) return;
  e.preventDefault();
  const p = scorePt(env, e);
  const i = hitNoteIx(env, p.x, p.y);
  if (i >= 0) headDown(env, e, p, i);
  else {
    const ez = endZoneHit(env, p.x, p.y);
    if (ez >= 0) headDown(env, e, p, ez);
    else createDown(env, e, p);
  }
}

/** The hover cursor: grab on a head, the length handle at a repeat's end, default elsewhere. */
export function scoreHover(env: ScoreEnv, e: { clientX: number; clientY: number }): string {
  if (!env.sp()) return 'default';
  const p = env.posOf(e);
  const i = hitNoteIx(env, p.x, p.y);
  const k = i >= 0 ? i : endZoneHit(env, p.x, p.y);
  const hs = k >= 0 ? engravedHeads(env).get(k)?.heads : undefined;
  if (k < 0 || !hs?.length) return 'default';
  return grabEnds(env, hs).some(r => Math.abs(p.x - rollX(env.geo(), r.end)) <= EDGE_PX
    && r.at.some(a => Math.abs(p.y - a.y) <= HEAD_RY + 2)) ? 'ew-resize' : 'grab';
}

/** The wheel over a notehead nudges its pitch — the selection's when it is in one — a degree
 *  a notch, Shift+wheel a semitone (the roll's Shift+↑↓); wheel bursts close into one undo
 *  step. True = the wheel belonged to the head (the caller skips its scroll). */
export function scoreWheel(env: ScoreEnv, e: WheelEvent): boolean {
  if (e.ctrlKey || e.metaKey || e.altKey || !env.sp()) return false;
  const ctx = env.ctx;
  const p = env.posOf(e);
  const hit = scoreHit(env.geo(), env.plane(), env.sp()!.score, p.x, p.y);
  let idx: number[];
  if (hit && wheelBound && wheelBound.head.midi === hit.midi && Math.abs(wheelBound.head.onset - hit.onset) < 0.26) {
    // the same drawn head as the burst's first notch: the deltas keep applying to its live
    // slots — unless an outside edit changed what they hold, which releases the binding
    idx = ctx.notes().length === wheelBound.n
      ? wheelBound.idx.filter((k, j) => sameSlot(ctx.notes()[k], wheelBound!.slots[j]))
      : [];
    if (!idx.length) { wheelBound = null; return false; }
  } else {
    if (!hit) { wheelBound = null; return false; }
    const i = scoreNoteAt(env.ctx.notes(), env.ctx.ch().id, env.ctx.ch(), hit.midi, hit.onset, loop16Of(env.ctx.pt(), env.ctx.ch().id), hit.src);
    if (i < 0) { wheelBound = null; return false; }
    idx = ctx.sel().has(i) ? [...ctx.sel()].filter(k => ctx.notes()[k]?.ch === ctx.ch().id) : [i];
    wheelBound = { head: { midi: hit.midi, onset: hit.onset }, idx, slots: idx.map(k => ctx.notes()[k]), n: ctx.notes().length };
  }
  const r = wheelNotches(env.wheelAcc, e.deltaY || e.deltaX, e.deltaMode === 1);
  env.wheelAcc = r.acc;
  if (!r.n) return true; // hovering a head claims the wheel: nudging and scrolling must not mix
  const notes = e.shiftKey
    ? transpose(ctx.notes(), idx, r.n, ctx.ch())
    : moveDiatonic(ctx.notes(), idx, 0, r.n, fifths(env), ctx.ch()).notes;
  wheelBound = { head: { midi: hit.midi, onset: hit.onset }, idx, slots: idx.map(k => notes[k]), n: notes.length };
  wheelEdit('scorePitch', t(e.shiftKey ? 'b.pe.transpose' : 'b.pr.scoreDia'), [putNotes(ctx.pt(), notes)]);
  const lead = notes[idx[idx.length - 1]];
  if (lead) ctx.audition(keyOf(lead, ctx.ch()), lead.v ?? 1);
  return true;
}

/** MuseScore's duration keys: 1 = 64th … 7 = whole, in steps (the pattern's own currency). */
const DUR: [string, number][] = [['1', 0.25], ['2', 0.5], ['3', 1], ['4', 2], ['5', 4], ['6', 8], ['7', 16]];
/** The length a dot is already on: a whole number of 64ths over 1.5 — the family the value
 *  keys actually reach (Q/W double past the 1–7 table, so 48 must un-dot back to 32 the same
 *  way 6 un-dots to 4), not just the table itself. */
const isDotted = (len: number) => {
  const v = len / 1.5;
  return v >= 0.25 - 1e-6 && Math.abs(v / 0.25 - Math.round(v / 0.25)) < 1e-6;
};

/** Keyboard edits on the selection. The roll's contract (Shift+↑↓ a semitone, Ctrl+↑↓ an
 *  octave, Shift+←→ one grid step, Delete removes) with the bare ↑↓ it leaves free — a degree,
 *  the staff's own row — and MuseScore's duration keys (1–7, `.`, Q/W), which with nothing
 *  selected pick the ENTRY length instead of editing (the value first, then the notes). True =
 *  the key was an edit (the caller stops it); false falls through (navigation, the swallow). */
export function scoreKey(env: ScoreEnv, e: KeyboardEvent): boolean {
  const ctx = env.ctx, ch = ctx.ch();
  // a pointer drag is open: a keyboard write now would race the drag's stale note array —
  // suppressed until release (the caller's allowed-set still navigates and swallows)
  if (scoreGestureOpen()) return false;
  if (e.altKey || !env.sp()) return false;
  const m = e.ctrlKey || e.metaKey;
  const s = [...ctx.sel()].filter(k => ctx.notes()[k]?.ch === ch.id);
  const pitch = e.key === 'ArrowUp' || e.key === 'ArrowDown';
  const time = e.key === 'ArrowLeft' || e.key === 'ArrowRight';
  const del = e.key === 'Delete' || e.key === 'Backspace';
  // a numpad key is a pattern shortcut (Numpad5's key is '5' with Num Lock on): never a value
  const numpad = (e.code || '').startsWith('Numpad');
  const dur = !m && !e.shiftKey && !numpad ? DUR.find(x => x[0] === e.key) : undefined;
  const dot = !m && !e.shiftKey && !numpad && e.key === '.';
  const qw = !m && !e.shiftKey && (e.key === 'q' || e.key === 'w');
  if (!pitch && !time && !del && !dur && !dot && !qw) return false;
  // the value keys' new length from a seed: 1–7 set it, `.` the dot, Q/W halve and double —
  // the same arithmetic the selection applies, shared here so the entry path below matches it
  const nextLenOf = (len: number): number => {
    if (dur) return dur[1];
    if (dot) return isDotted(len) ? Math.round(len / 1.5 * 1e6) / 1e6 : len * 1.5;
    return e.key.toLowerCase() === 'q' ? Math.max(0.25, len / 2) : Math.min(MAX_STEP, len * 2);
  };
  if (!s.length) {
    // bare arrows stay inert with nothing selected (the roll's rule); Delete says so. The value
    // keys pick the ENTRY length instead (MuseScore's order — the value first, then the notes
    // are placed with it): a plain press on the staff writes the pending length, so the choice
    // has to land there. Affects only the next entered note; existing notes stay untouched.
    if (del) { e.preventDefault(); e.stopPropagation(); ctx.say(t('b.pe.noSel')); return true; }
    if (dur || dot || qw) {
      e.preventDefault(); e.stopPropagation();
      const len = nextLenOf(ctx.lastLen() || 1);
      // the pending length must still be writable somewhere (step 0 — the engine rejects an
      // end past the song's bound, and createDown rejects every press that would not fit):
      // a length past it would kill entry silently. Retain the old one and say so, as the
      // selection path does; a number key always restores entry (1–7 are far under the bound).
      if (len > MAX_STEP) { ctx.say(t('b.pe.noFit')); return true; }
      ctx.setLastLen(len, false);
      ctx.say(t('b.pr.scoreDurEntry', { len: fmtLen(len) }));
      return true;
    }
    return false;
  }
  const f = fifths(env);
  if (del) {
    e.preventDefault(); e.stopPropagation();
    const gone = new Set(s);
    ctx.commitNotes(ctx.notes().filter((_, i) => !gone.has(i)), t('b.pe.gestDelNotes'));
    ctx.setSel(new Set<number>());
    ctx.say(t('b.pe.deleted', { x: notesText(s.length) }));
    return true;
  }
  if (pitch) {
    e.preventDefault(); e.stopPropagation();
    const dir = e.key === 'ArrowUp' ? 1 : -1;
    const notes = m || e.shiftKey
      ? transpose(ctx.notes(), s, dir * (m ? 12 : 1), ch)
      : moveDiatonic(ctx.notes(), s, 0, dir, f, ch).notes;
    ctx.commitNotes(notes, t(m ? 'b.pe.octave' : e.shiftKey ? 'b.pe.transpose' : 'b.pr.scoreDia'));
    const lead = notes[s[s.length - 1]];
    if (lead) ctx.audition(keyOf(lead, ch), lead.v ?? 1);
    return true;
  }
  if (time) {
    if (!e.shiftKey) return false; // bare ←→ stays inert, as in the roll
    e.preventDefault(); e.stopPropagation();
    ctx.commitNotes(nudgeNotes(ctx.notes(), s, (e.key === 'ArrowLeft' ? -1 : 1) * (ctx.snap() || 1 / 32)), t('b.pe.gestMove'));
    return true;
  }
  // the value keys (MuseScore): 1–7 set the length, `.` the dot, Q/W halve and double
  e.preventDefault(); e.stopPropagation();
  // every selected end must still fit: the engine rejects an end past the song's bound, and a
  // rejected write must not have announced a length or set the next note's default
  const notes = ctx.notes().slice();
  if (s.some(i => notes[i].step + nextLenOf(notes[i].len) > MAX_STEP)) {
    ctx.say(t('b.pe.noFit'));
    return true;
  }
  for (const i of s) notes[i] = { ...notes[i], len: nextLenOf(notes[i].len), trig: false };
  ctx.commitNotes(notes, t('b.pr.scoreDur'));
  const lead = notes[s[s.length - 1]];
  ctx.setLastLen(lead.len, false);
  ctx.say(t('b.pr.scoreDurSay', { x: notesText(s.length), len: fmtLen(lead.len) }));
  return true;
}
