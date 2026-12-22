// The Score view's editing: the gestures driven through a fake RollCtx (the grid.test.ts seam —
// no DOM, no real gestures) plus the pure moveDiatonic. What they pin: pitch read off the staff
// (the key's accidental on the line, the note's own deviation travelling with it), the
// one-gesture one-undo-step contract, the preview the painter gets during a drag, the clone,
// the sweep delete, and the keyboard edits (the roll's Shift/Ctrl/Del set, the bare ↑↓ degree,
// MuseScore's duration keys). The wheel's undo-step machinery is the roll's own wheelEdit —
// mocked here; the hover/nudge split is what this file pins.
import { describe, expect, it, vi } from 'vitest';
import { TOTAL_BEATS, type Channel, type Note, type NotationEvent, type NotationScore, type Op, type Pattern } from '../api/types';
import { fmtLen, MAX_STEP } from '../lib/rollEdit';
import { KW, type Mods, type Pt, type RollCtx, type RollMove } from './roll/types';
import { scoreHeadW, scorePlane } from './scoreView';
import { endScoreGesture, moveDiatonic, scoreDown, scoreErase, scoreGestureOpen, scoreHover, scoreKey, scoreWheel, type ScoreEnv } from './scoreEdit';

const wheelCalls: { key: string; label: string; ops: Op[] }[] = [];
vi.mock('../state/edit', () => ({
  wheelEdit: (key: string, label: string, ops: Op[]) => wheelCalls.push({ key, label, ops }),
}));
// putNotes is a pure op-builder; the real module drags the store (and a window-bound createRoot) in
vi.mock('../state/pattern', () => ({
  putNotes: (pt: { [k: string]: unknown }, notes: readonly unknown[]) => ({ op: 'putPattern', pattern: { ...pt, notes } }),
}));

const CH = { id: 3, name: 'Lead', color: '#38a', root: 60, mute: false } as unknown as Channel;
const GEO = { pps: 16, sx: 0, sy: 0, rowH: 18, kw: KW + scoreHeadW(0), steps: 64 };
const note = (step: number, key: number, len = 4): Note => ({ ch: CH.id, step, len, p: key });
// the roll's far end, in steps (the score editor bounds notes by the song, not the view)
const MAX = TOTAL_BEATS * 4;

const ev = (over: Partial<NotationEvent>): NotationEvent => ({
  measure: 0, staff: 1, voice: 1, rest: false, step: 0, alter: 0, octave: 4,
  units: 48, noteType: 'quarter', dots: 0, tieStart: false, tieStop: false,
  onset: 0, lenSteps: 4, midi: 60, noteIx: 0, ...over,
});
const scoreOf = (notes: Note[], fifths = 0): NotationScore => ({
  divisions: 48, timeNum: 4, timeDen: 4, fifths,
  measures: [{ index: 0, units: 192 }],
  // the mock's notation (exact positions, sharp-side before the twin fix) is faithful enough
  // for hit tests: the pitch tables themselves are scoreView.test.ts's and the engine's
  events: notes.map((n, i) => ev({
    onset: n.step, lenSteps: n.len, midi: n.p ?? 60, noteIx: i,
    step: [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6][(n.p ?? 60) % 12], octave: Math.floor((n.p ?? 60) / 12) - 1,
    staff: (n.p ?? 60) >= 60 ? 1 : 2,
  })),
  dropped: 0, quantized: 0,
});

interface RecGest { label: string; opss: Note[][]; ended: number; update(ops: Op[]): void; end(): void }
interface RecDrag { o: { frame?: boolean; cursor?: string }; move(m: RollMove): void; up(m: RollMove): void }
const notesOf = (g: RecGest) => g.opss.at(-1) ?? [];

interface Rec {
  says: string[]; sels: number[][]; commits: { notes: Note[]; label: string }[]; gestures: RecGest[];
  held: number | null; cursors: (string | null)[]; previews: (ReadonlyMap<number, { dx: number; dy: number }> | undefined)[];
  carets: (number | undefined)[]; ghosts: ({ x: number; y: number } | undefined)[];
  cancels: number;
}

/** The fake context (grid.test.ts's shape) plus the score env around it. */
function makeEnv(notes: Note[], fifths = 0) {
  endScoreGesture(); // a prior test's drag must not suppress this one's keys
  scoreWheel(envClear(), { clientX: -40000, clientY: -40000, deltaY: 0, deltaX: 0, deltaMode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false } as unknown as WheelEvent); // off-head: clears a leaked wheel binding, touches nothing
  const rec: Rec = {
    says: [], sels: [], commits: [], gestures: [],
    held: null, cursors: [], previews: [],
    carets: [], ghosts: [],
    cancels: 0,
  };
  const pat = { id: 7, name: 'P', color: '#fff', len: 64, notes } as unknown as Pattern;
  const live = notes.slice();
  const setNotes = (nts: readonly Note[]) => { live.splice(0, live.length, ...nts); };
  let sel = new Set<number>();
  let lastLen = 2, lastVel = 1;
  let drag: RecDrag | null = null;
  const ctx: RollCtx = {
    pt: () => pat, ch: () => CH,
    notes: () => live, chanNotes: () => live.map((n, i) => ({ n, i })).filter(x => x.n.ch === CH.id),
    chans: () => new Map([[CH.id, CH]]),
    scaleLock: () => null,
    geo: () => GEO, snap: () => 1,
    hit: () => -1, edgeHit: () => false, edgeAfter: () => -1, ghostAt: () => -1,
    tool: () => 'draw',
    sel: () => sel,
    setSel: s => { sel = s; rec.sels.push([...s]); },
    lastLen: () => lastLen, lastTrig: () => false, setLastLen: l => { lastLen = l; },
    lastVel: () => lastVel, setLastVel: v => { lastVel = v; },
    slideMode: () => false,
    commitNotes: (nts, label) => { setNotes(nts); rec.commits.push({ notes: nts, label }); },
    notesOp: nts => { setNotes(nts); return { op: 'putPattern' as const, pattern: { ...pat, notes: [...nts] } }; },
    gest: label => {
      const g: RecGest = {
        label, opss: [], ended: 0,
        update(ops) { g.opss.push(ops.flatMap(o => (o.op === 'putPattern' ? (o.pattern as { notes: Note[] }).notes : []))); },
        end() { g.ended++; },
      };
      rec.gestures.push(g);
      return g;
    },
    audition: () => {},
    hold: key => { rec.held = key; },
    typingNote: () => {},
    say: msg => rec.says.push(msg),
    setMarq: () => {}, setZoomBox: () => {}, stampAccent: () => {},
    setStampGhost: () => {}, stampGhost: () => null, setHoverChord: () => {}, setHoverKey: () => {},
    propsOpen: () => false, closeProps: () => {}, openProps: () => {},
    stamp: () => ({ type: 'min', inv: 0 }), keyScale: () => ({ root: 0, scale: 1 }),
    switchChannel: () => {}, zoomTo: () => {}, pushView: () => {}, popView: () => undefined, applyView: () => {},
    dbl: () => false, pan: () => false,
    setDragCursor: c => rec.cursors.push(c),
    setDragging: () => {},
    beginDrag: (o, move, up) => { drag = { o, move, up }; return () => { rec.cancels++; }; },
    bindMods: () => () => {},
    autoScroll: () => ({ move: () => {}, stop: () => {} }),
  };
  const sp = { score: scoreOf(notes, fifths), layout: 'grand' as const };
  const env: ScoreEnv = {
    ctx,
    posOf: e => {
      const x = e.clientX, y = e.clientY;
      return { x, y, step: (x - GEO.kw + GEO.sx) / GEO.pps };
    },
    geo: () => GEO,
    sp: () => sp,
    plane: () => scorePlane(400, 'grand', sp.score),
    setPreview: p => rec.previews.push(p),
    setCaret: x => rec.carets.push(x),
    setGhost: p => rec.ghosts.push(p),
    wheelAcc: 0,
  };
  return { ctx, env, rec, live, drag: () => drag, sel: () => sel };
}
/** An env over nothing, for the module-state resets makeEnv performs before it exists. */
function envClear(): ScoreEnv {
  const pat = { id: 7, name: 'P', color: '#fff', len: 64, notes: [] } as unknown as Pattern;
  const sp = { score: scoreOf([]), layout: 'grand' as const };
  return {
    ctx: {
      pt: () => pat, ch: () => CH, notes: () => [], chanNotes: () => [], chans: () => new Map(),
      geo: () => GEO, snap: () => 1, sel: () => new Set(),
    } as unknown as RollCtx,
    posOf: e => ({ x: e.clientX, y: e.clientY, step: (e.clientX - GEO.kw - 4000 * GEO.pps) / GEO.pps }),
    geo: () => GEO, sp: () => sp, plane: () => scorePlane(400, 'grand', sp.score),
    setPreview: () => {}, setCaret: () => {}, setGhost: () => {}, wheelAcc: 0,
  };
}

/** Canvas y of a staff position (C4 = 28 …) on the test plane, and a press there. */
const yOf = (env: ScoreEnv, d: number) => {
  const s = env.plane().staves[0];
  return s.top + 32 - (d - s.bottomD) * 4;
};
const atEnv = (env: ScoreEnv, step: number, d: number): Pt => ({ x: GEO.kw + step * GEO.pps, y: yOf(env, d), step, key: 0 });
const ptr = (p: Pt, mods: Partial<Mods> & { button?: number } = {}) =>
  ({ clientX: p.x, clientY: p.y, button: mods.button ?? 0, shiftKey: !!mods.shift, ctrlKey: !!mods.ctrl, metaKey: false, altKey: !!mods.alt, preventDefault: () => {} } as unknown as PointerEvent);
const mv = (p: Pt, mods: Partial<Mods> = {}): RollMove => ({ alt: !!mods.alt, shift: !!mods.shift, ctrl: !!mods.ctrl, p });
const keyEv = (over: Partial<KeyboardEvent>): KeyboardEvent =>
  ({ key: '', code: '', preventDefault: () => {}, stopPropagation: () => {}, ...over } as unknown as KeyboardEvent);

describe('moveDiatonic', () => {
  it('moves by staff positions, the key spelling the line', () => {
    const r = moveDiatonic([note(0, 60)], [0], 0, 2, 0, CH); // C4 up a third
    expect(r.notes[0].p).toBe(64); // E4
    expect(r.dd).toBe(2);
    expect(moveDiatonic([note(0, 60)], [0], 0, 1, -3, CH).notes[0].p).toBe(62); // Eb major: the D line is D natural
    expect(moveDiatonic([note(0, 60)], [0], 0, 2, -3, CH).notes[0].p).toBe(63); // the E line is Eb
  });
  it("keeps the note's own distance to its line (a chromatic stays chromatic)", () => {
    const r = moveDiatonic([note(0, 61)], [0], 0, 1, 0, CH); // C#4 up a step
    expect(r.notes[0].p).toBe(63); // D#, not D
  });
  it('clamps the group together: offsets survive, nothing leaves MIDI', () => {
    const orig = [note(0, 120), note(4, 121)];
    const r = moveDiatonic(orig, [0, 1], 0, 5, 0, CH);
    expect(r.dd).toBe(3); // three positions up: the F line (125) keeps 121's +1 inside MIDI
    expect(r.notes[0].p).toBe(125);
    expect(r.notes[1].p).toBe(126);
    const too = moveDiatonic(orig, [0, 1], 0, 7, 0, CH);
    expect(too.dd).toBe(3); // clamped back
    expect(too.notes[0].step).toBe(0); // the time part moved anyway
  });
  it('snaps the time part and never starts before the pattern', () => {
    const r = moveDiatonic([note(4, 60)], [0], -6, 0, 0, CH);
    expect(r.notes[0].step).toBe(0); // floored at the pattern start
  });
});

describe('scoreDown: create and move', () => {
  it('a press on the empty staff writes the last length at the pressed position, then drags', () => {
    const c = makeEnv([note(0, 60)]);
    scoreDown(c.env, ptr(atEnv(c.env, 8, 30))); // the E4 line
    const g = c.rec.gestures[0];
    expect(g.label).toBe('New note');
    expect(notesOf(g)).toEqual([note(0, 60), { ch: CH.id, step: 8, len: 2, p: 64, trig: false }]);
    expect(c.rec.sels.at(-1)).toEqual([1]);
    expect(c.rec.held).toBe(64); // it sounds while the button is down
    // the drag moves it: up two positions, two steps later (snapped)
    c.drag()?.move(mv(atEnv(c.env, 9.6, 32)));
    expect(notesOf(g)).toEqual([note(0, 60), { ch: CH.id, step: 10, len: 2, p: 67, trig: false }]);
    c.drag()?.up(mv(atEnv(c.env, 9.6, 32)));
    expect(g.ended).toBe(1);
    expect(c.rec.held).toBeNull();
  });
  it('a press on a note stacks nothing: it selects and moves', () => {
    const c = makeEnv([note(4, 64)]);
    scoreDown(c.env, ptr(atEnv(c.env, 4.4, 30)));
    expect(c.rec.gestures).toHaveLength(1);
    expect(c.rec.gestures[0].label).toBe('Move notes'); // the move gesture, not a create
    expect(c.live).toHaveLength(1);
  });
  it('a head drag moves the note diatonically and previews it until release', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    scoreDown(c.env, ptr(atEnv(c.env, 4, 30))); // the E4 head
    expect(c.rec.gestures[0].label).toBe('Move notes');
    expect(c.rec.sels.at(-1)).toEqual([1]);
    c.drag()?.move(mv(atEnv(c.env, 4, 32)));
    const prev = c.rec.previews.at(-1);
    expect(prev?.get(1)).toEqual({ dx: 0, dy: -8 }); // two degrees up, a half-gap each
    expect(c.live[1].p).toBe(67);
    c.drag()?.up(mv(atEnv(c.env, 4, 32)));
    expect(c.rec.previews.at(-1)).toBeUndefined(); // cleared for the settle re-read
    expect(c.rec.gestures[0].ended).toBe(1);
  });
  it('the selection moves as a group from any of its heads', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    c.ctx.setSel(new Set([0, 1]), true);
    scoreDown(c.env, ptr(atEnv(c.env, 4, 30)));
    c.drag()?.move(mv(atEnv(c.env, 4, 28)));
    expect(c.live[0].p).toBe(57); // C4 down a third: A3
    expect(c.live[1].p).toBe(60); // E4 down a third: C4
    c.drag()?.up(mv(atEnv(c.env, 4, 28)));
  });
});

describe('scoreDown: clone, resize, erase', () => {
  it('Shift+drag on a head clones and moves the copy; the click alone toggles', () => {
    const c = makeEnv([note(0, 60)]);
    scoreDown(c.env, ptr(atEnv(c.env, 0, 28), { shift: true }));
    c.drag()?.move(mv(atEnv(c.env, 2, 30), { shift: true }));
    expect(c.live).toHaveLength(2);
    expect(c.live[0].p).toBe(60); // the original stays
    expect(c.live[1].p).toBe(64);
    c.drag()?.up(mv(atEnv(c.env, 2, 30), { shift: true }));
    expect(c.rec.sels.at(-1)).toEqual([1]); // the copy is the selection
    expect(c.rec.gestures.map(g => g.label)).toContain('Clone notes');
    // a Shift+click without a drag is the old toggle-add
    const c2 = makeEnv([note(0, 60), note(4, 64)]);
    scoreDown(c2.env, ptr(atEnv(c2.env, 4, 30), { shift: true }));
    c2.drag()?.up(mv(atEnv(c2.env, 4, 30), { shift: true }));
    expect(c2.sel()).toEqual(new Set([1]));
    expect(c2.live).toHaveLength(2);
  });
  it("a drag at the head's end resizes and shows the caret", () => {
    const c = makeEnv([note(0, 60, 4)]);
    const endX = GEO.kw + 4 * GEO.pps;
    scoreDown(c.env, ptr({ x: endX + 2, y: yOf(c.env, 28), step: 4.125, key: 60 }));
    const g = c.rec.gestures[0];
    expect(g.label).toBe('Note length');
    c.drag()?.move(mv({ x: endX + 2 + 4 * GEO.pps, y: yOf(c.env, 28), step: 8.125, key: 60 }));
    expect(notesOf(g)[0].len).toBe(8);
    expect(c.rec.carets.at(-1)).toBe(GEO.kw + 8 * GEO.pps);
    c.drag()?.up(mv({ x: endX + 2 + 4 * GEO.pps, y: yOf(c.env, 28), step: 8.125, key: 60 }));
    expect(c.rec.carets.at(-1)).toBeUndefined();
    expect(g.ended).toBe(1);
  });
  it('the right button deletes the head under it, sweeping every head it crosses', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    scoreDown(c.env, ptr(atEnv(c.env, 0, 28), { button: 2 }));
    expect(c.live).toHaveLength(1);
    scoreErase(c.env, ptr(atEnv(c.env, 4, 30), { button: 2 }));
    expect(c.live).toHaveLength(0);
    c.drag()?.up(mv(atEnv(c.env, 4, 30))); // release closes the sweep's undo step
    expect(c.rec.gestures.at(-1)?.ended).toBe(1);
    expect(c.rec.sels.at(-1)).toEqual([]); // the sweep clears the selection
  });
  it('slides and muted notes are not on the staff: the sweep leaves them', () => {
    const c = makeEnv([{ ch: CH.id, step: 0, len: 4, p: 60, slide: true }, { ch: CH.id, step: 4, len: 4, p: 64, muted: true }, note(8, 67)]);
    scoreDown(c.env, ptr(atEnv(c.env, 0, 28), { button: 2 }));
    expect(c.live).toHaveLength(3); // nothing hit
    scoreDown(c.env, ptr(atEnv(c.env, 8, 32), { button: 2 }));
    expect(c.live).toHaveLength(2); // the visible one went
    expect(c.live.every(n => n.step === 0 || n.step === 4)).toBe(true);
  });
});

describe('scoreWheel and scoreKey', () => {
  it('the wheel over a head nudges a degree (Shift: a semitone), elsewhere it scrolls', () => {
    wheelCalls.length = 0;
    const c = makeEnv([note(0, 60)]);
    const wheel = (over: Partial<WheelEvent>) => scoreWheel(c.env, ({ clientX: atEnv(c.env, 0, 28).x, clientY: atEnv(c.env, 0, 28).y, deltaY: -120, deltaX: 0, deltaMode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...over } as unknown as WheelEvent));
    expect(wheel({ clientX: 2, clientY: 2 })).toBe(false); // off a head: the scroll keeps it
    expect(wheelCalls).toHaveLength(0);
    expect(wheel({})).toBe(true); // over the head: a degree up (from the stored 60)
    const ops = wheelCalls.at(-1)?.ops.at(0) as { op: string; pattern: { notes: Note[] } };
    expect(ops.pattern.notes[0].p).toBe(62);
    expect(wheelCalls.at(-1)?.label).toBe('Move by degree');
    c.live.splice(0, c.live.length, { ...c.live[0], p: 62 }); // the write landed: the next notch reads it
    expect(wheel({ shiftKey: true })).toBe(true); // a semitone up from the live 62
    expect((wheelCalls.at(-1)?.ops.at(0) as { pattern: { notes: Note[] } }).pattern.notes[0].p).toBe(63);
    expect(wheelCalls.at(-1)?.label).toBe('Transpose');
  });
  it('the bare arrows move a degree, Shift a semitone, Ctrl an octave — one commit each', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    c.ctx.setSel(new Set([1]), true);
    expect(scoreKey(c.env, keyEv({ key: 'ArrowUp' }))).toBe(true);
    expect(c.rec.commits.at(-1)?.label).toBe('Move by degree');
    expect(c.live[1].p).toBe(65); // up a degree from E4: the F line, F natural
    expect(scoreKey(c.env, keyEv({ key: 'ArrowUp', shiftKey: true }))).toBe(true);
    expect(c.live[1].p).toBe(66);
    expect(scoreKey(c.env, keyEv({ key: 'ArrowDown', ctrlKey: true }))).toBe(true);
    expect(c.live[1].p).toBe(54); // an octave down from 66
    expect(scoreKey(c.env, keyEv({ key: 'ArrowRight', shiftKey: true }))).toBe(true);
    expect(c.live[1].step).toBe(5); // a grid step later
    expect(scoreKey(c.env, keyEv({ key: 'ArrowRight' }))).toBe(false); // the roll leaves bare ←→ alone
  });
  it("MuseScore's value keys: 1–7 set the length, the dot toggles, Q/W halve and double", () => {
    const c = makeEnv([note(0, 60, 1)]);
    c.ctx.setSel(new Set([0]), true);
    scoreKey(c.env, keyEv({ key: '5' })); // a quarter
    expect(c.live[0].len).toBe(4);
    scoreKey(c.env, keyEv({ key: '.' }));
    expect(c.live[0].len).toBe(6); // dotted
    scoreKey(c.env, keyEv({ key: '.' }));
    expect(c.live[0].len).toBe(4); // back
    scoreKey(c.env, keyEv({ key: 'w' }));
    expect(c.live[0].len).toBe(8);
    scoreKey(c.env, keyEv({ key: 'q' }));
    expect(c.live[0].len).toBe(4);
    scoreKey(c.env, keyEv({ key: '1' }));
    expect(c.live[0].len).toBe(0.25); // a 64th
  });
  it('Delete removes the selection; with none it says so, bare arrows fall through', () => {
    const c = makeEnv([note(0, 60)]);
    c.ctx.setSel(new Set([0]), true);
    expect(scoreKey(c.env, keyEv({ key: 'Delete' }))).toBe(true);
    expect(c.live).toHaveLength(0);
    expect(c.rec.says.at(-1)).toBe('Deleted 1 note');
    const empty = makeEnv([note(0, 60)]);
    expect(scoreKey(empty.env, keyEv({ key: 'Delete' }))).toBe(true);
    expect(empty.rec.says.at(-1)).toBe('No selection');
    expect(scoreKey(empty.env, keyEv({ key: 'ArrowUp' }))).toBe(false);
  });
  it('with nothing selected the value keys pick the ENTRY length, and the next press writes it', () => {
    const empty = makeEnv([note(0, 60)]);
    // MuseScore's order: pick the value first, then place the notes with it
    expect(scoreKey(empty.env, keyEv({ key: '5' }))).toBe(true);
    expect(empty.ctx.lastLen()).toBe(4); // a quarter becomes the pending length
    expect(empty.rec.says.at(-1)).toBe(`New notes: ${fmtLen(4)}`);
    expect(empty.rec.commits).toHaveLength(0); // nothing edited — the existing notes stay
    scoreDown(empty.env, ptr(atEnv(empty.env, 8, 30))); // the next press writes it
    empty.drag()?.up(mv(atEnv(empty.env, 8, 30))); // release closes the move gesture
    const g = empty.rec.gestures[0];
    expect(g.label).toBe('New note');
    expect(g.ended).toBe(1);
    expect(notesOf(g).at(-1)).toMatchObject({ step: 8, len: 4 });
    // the placement SELECTS its note: clear it — everything below is the pending path again
    empty.ctx.setSel(new Set<number>(), true);
    const seeded = empty.live[0].len;
    // `.` dots the pending length and un-dots again; Q/W halve and double it
    scoreKey(empty.env, keyEv({ key: '.' }));
    expect(empty.ctx.lastLen()).toBe(6);
    scoreKey(empty.env, keyEv({ key: '.' }));
    expect(empty.ctx.lastLen()).toBe(4);
    scoreKey(empty.env, keyEv({ key: 'w' }));
    expect(empty.ctx.lastLen()).toBe(8);
    scoreKey(empty.env, keyEv({ key: 'q' }));
    expect(empty.ctx.lastLen()).toBe(4);
    // a numpad digit stays a pattern shortcut (never a value), as with a selection
    expect(scoreKey(empty.env, keyEv({ key: '4', code: 'Numpad4' }))).toBe(false);
    expect(empty.ctx.lastLen()).toBe(4);
    // the whole pending sequence edited nothing and left the seeded note alone
    expect(empty.rec.commits).toHaveLength(0);
    expect(empty.live[0].len).toBe(seeded);
  });
  it('the pending dot toggles past the value table, and a length past the song bound is refused', () => {
    const c = makeEnv([note(0, 60)]);
    scoreKey(c.env, keyEv({ key: '7' })); // whole = 16
    scoreKey(c.env, keyEv({ key: 'w' }));
    expect(c.ctx.lastLen()).toBe(32); // Q/W double past the 1–7 table…
    scoreKey(c.env, keyEv({ key: '.' }));
    expect(c.ctx.lastLen()).toBe(48); // …and the dot still comes back down
    scoreKey(c.env, keyEv({ key: '.' }));
    expect(c.ctx.lastLen()).toBe(32);
    // doubling to the song's bound, then dotting past it: refused, the pending length retained
    for (let len = 32; len < MAX_STEP; len = Math.min(MAX_STEP, len * 2)) scoreKey(c.env, keyEv({ key: 'w' }));
    expect(c.ctx.lastLen()).toBe(MAX_STEP);
    scoreKey(c.env, keyEv({ key: '.' }));
    expect(c.rec.says.at(-1)).toBe('That length would not fit'); // noFit, not a silently unenterable length
    expect(c.ctx.lastLen()).toBe(MAX_STEP);
    scoreKey(c.env, keyEv({ key: '1' }));
    expect(c.ctx.lastLen()).toBe(0.25); // a number key restores entry
  });
});

describe('review round: the gesture fixes', () => {
  it('Shift+drag one head of a selected group clones each note once', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    c.ctx.setSel(new Set([0, 1]), true);
    scoreDown(c.env, ptr(atEnv(c.env, 0, 28), { shift: true }));
    c.drag()?.move(mv(atEnv(c.env, 2, 30), { shift: true }));
    c.drag()?.up(mv(atEnv(c.env, 2, 30), { shift: true }));
    expect(c.live).toHaveLength(4); // two selected notes, one copy each — not three for one
    // the copies moved with the drag (+2 steps, +2 degrees): 60→64 and 64→67
    expect(c.live.map(n => n.p).sort((a, b) => (a ?? 0) - (b ?? 0)).join()).toBe('60,64,64,67');
  });

  it('a press below the head keeps a horizontal drag at the grabbed pitch', () => {
    const c = makeEnv([note(0, 60)]);
    const pressY = yOf(c.env, 28) + 8; // scoreHit's radius reaches 8 px below the centre
    scoreDown(c.env, ptr({ x: GEO.kw, y: pressY, step: 0, key: 60 }));
    c.drag()?.move(mv({ x: GEO.kw + 4 * GEO.pps, y: pressY, step: 4, key: 60 }));
    expect(notesOf(c.rec.gestures[0]).at(-1)?.p).toBe(60); // horizontal only: no pitch drift
    c.drag()?.up(mv({ x: GEO.kw + 4 * GEO.pps, y: pressY, step: 4, key: 60 }));
  });

  it('a right-click between two close chord heads deletes the nearest one alone', () => {
    const c = makeEnv([note(0, 64), note(0, 67)]); // E4 + G4: heads 8 px apart on one staff
    scoreDown(c.env, ptr(atEnv(c.env, 0, 29), { button: 2 })); // centred between them
    expect(c.live).toHaveLength(1); // one went, not both
    c.drag()?.up(mv(atEnv(c.env, 0, 29)));
    expect(c.live).toHaveLength(1);
  });

  it('a wheel burst keeps applying to the note it started on', () => {
    wheelCalls.length = 0;
    const c = makeEnv([note(0, 60)]);
    const wheel = (over: Partial<WheelEvent>) => scoreWheel(c.env, ({ clientX: atEnv(c.env, 0, 28).x, clientY: atEnv(c.env, 0, 28).y, deltaY: -120, deltaX: 0, deltaMode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...over } as unknown as WheelEvent));
    expect(wheel({})).toBe(true); // the first notch: 60 up a degree
    expect((wheelCalls.at(-1)?.ops.at(0) as { pattern: { notes: Note[] } }).pattern.notes[0].p).toBe(62);
    // the write lands in the live pattern while the engraving still shows the old head: mirror
    // it, so the next notch meets exactly the stale-engraving-meets-live-notes state
    c.live.splice(0, c.live.length, { ...c.live[0], p: 62 });
    expect(wheel({})).toBe(true); // the second: the burst stays bound to that note through the stale head
    expect((wheelCalls.at(-1)?.ops.at(0) as { pattern: { notes: Note[] } }).pattern.notes[0].p).toBe(64);
    expect(wheel({ clientX: 2, clientY: 2 })).toBe(false); // away from a head: released, scroll keeps it
  });

  it('keyboard edits are suppressed while a pointer drag is open, and work again after', () => {
    const c = makeEnv([note(0, 60), note(4, 64)]);
    c.ctx.setSel(new Set([1]), true);
    scoreDown(c.env, ptr(atEnv(c.env, 4, 30))); // grab E4: a drag is open
    expect(scoreGestureOpen()).toBe(true);
    expect(scoreKey(c.env, keyEv({ key: 'Delete' }))).toBe(false); // suppressed
    expect(c.live).toHaveLength(2); // the drag's note array won
    endScoreGesture(); // the release
    expect(scoreGestureOpen()).toBe(false);
    expect(scoreKey(c.env, keyEv({ key: 'Delete' }))).toBe(true);
    expect(c.live).toHaveLength(1);
  });

  it('blur finishes an open drag: later moves are inert and the undo step closed once', () => {
    const c = makeEnv([note(0, 60)]);
    scoreDown(c.env, ptr(atEnv(c.env, 0, 28)));
    const g = c.rec.gestures[0];
    endScoreGesture(); // the blur path
    expect(g.ended).toBe(1);
    expect(c.rec.cancels).toBe(1); // the tracker tore down with it (its forced cursor too)
    const applied = g.opss.length;
    c.drag()?.move(mv(atEnv(c.env, 4, 30))); // a stray move after the blur: must not apply
    expect(g.opss.length).toBe(applied);
    endScoreGesture(); // idempotent
    expect(g.ended).toBe(1);
    expect(scoreGestureOpen()).toBe(false);
  });
});

  it('a right-press and a move at the same spot erase nothing (a stationary sample is not a sweep)', () => {
    const c = makeEnv([note(0, 64), note(0, 67)]); // both heads on step 0, 8 px apart on one staff
    const midY = (yOf(c.env, 30) + yOf(c.env, 32)) / 2;
    const mid = { x: GEO.kw, y: midY, step: 0, key: 64 };
    scoreDown(c.env, ptr(mid, { button: 2 })); // the press takes the nearest head alone
    expect(c.live).toHaveLength(1);
    c.drag()?.move(mv(mid)); // the same spot again: a zero-length segment must not sweep the twin
    expect(c.live).toHaveLength(1);
    c.drag()?.up(mv(mid));
    expect(c.live).toHaveLength(1);
    expect(c.rec.cancels).toBe(1); // the erase's finish tore the tracker down (its forced cursor with it)
  });

  it('a loop repeat has its erase and its length handle at the repeat', () => {
    const c = makeEnv([note(0, 60, 4)]);
    (c.ctx.pt() as { channelLoops?: Record<string, number> }).channelLoops = { [CH.id]: 4 };
    // the engine engraves the head at step 4 as a repeat of the stored step-0 note
    const sp = () => ({
      score: { ...scoreOf([c.live[0]]), events: [
        ev({ onset: 0, lenSteps: 4, midi: 60, step: 0, octave: 4, noteIx: 0, staff: 1 }),
        ev({ onset: 4, lenSteps: 4, midi: 60, step: 0, octave: 4, noteIx: 0, staff: 1 }),
      ] },
      layout: 'grand' as const,
    });
    c.env.sp = sp;
    const repX = GEO.kw + 8 * GEO.pps; // the repeat's end: onset 4 + len 4 = step 8
    expect(scoreHover(c.env, { clientX: repX, clientY: yOf(c.env, 28) })).toBe('ew-resize');
    expect(scoreHover(c.env, { clientX: GEO.kw + 4 * GEO.pps, clientY: yOf(c.env, 28) })).toBe('grab'); // its start: no handle
    // the erase at the repeat head resolves to the stored note
    scoreDown(c.env, ptr({ x: GEO.kw + 4 * GEO.pps, y: yOf(c.env, 28), step: 4, key: 60 }, { button: 2 }));
    expect(c.live).toHaveLength(0);
    c.drag()?.up(mv({ x: GEO.kw + 4 * GEO.pps, y: yOf(c.env, 28), step: 4, key: 60 }));
  });

  it('a loop repeat has a length handle at every repeat (an earlier one resizes too)', () => {
    const c = makeEnv([note(0, 60, 2)]);
    (c.ctx.pt() as { channelLoops?: Record<string, number> }).channelLoops = { [CH.id]: 4 };
    // a two-step note in a four-step loop: repeats at 0, 4 and 8, ending at 2, 6 and 10 —
    // each end its own handle (the old single end kept only the last repeat's)
    c.env.sp = () => ({
      score: { ...scoreOf([c.live[0]]), events: [
        ev({ onset: 0, lenSteps: 2, midi: 60, step: 0, octave: 4, noteIx: 0, staff: 1 }),
        ev({ onset: 4, lenSteps: 2, midi: 60, step: 0, octave: 4, noteIx: 0, staff: 1 }),
        ev({ onset: 8, lenSteps: 2, midi: 60, step: 0, octave: 4, noteIx: 0, staff: 1 }),
      ] },
      layout: 'grand' as const,
    });
    const endX = (step: number) => GEO.kw + step * GEO.pps;
    expect(scoreHover(c.env, { clientX: endX(2), clientY: yOf(c.env, 28) })).toBe('ew-resize'); // the first repeat's end
    expect(scoreHover(c.env, { clientX: endX(6), clientY: yOf(c.env, 28) })).toBe('ew-resize'); // the middle repeat's
    expect(scoreHover(c.env, { clientX: endX(10), clientY: yOf(c.env, 28) })).toBe('ew-resize'); // the last's
    expect(scoreHover(c.env, { clientX: endX(4), clientY: yOf(c.env, 28) })).toBe('grab'); // the next repeat's head: no handle of the one before
    // a resize drag from the MIDDLE repeat's end — not the last — grows the one stored length
    scoreDown(c.env, ptr({ x: endX(6), y: yOf(c.env, 28), step: 6, key: 60 }));
    const g = c.rec.gestures[0];
    expect(g.label).toBe('Note length');
    c.drag()?.move(mv({ x: endX(10), y: yOf(c.env, 28), step: 10, key: 60 }));
    expect(notesOf(g)[0].len).toBe(6); // +4 steps: the middle repeat then ends at 10
    expect(c.rec.carets.at(-1)).toBe(endX(6)); // the caret reads the stored end (step 0 + len 6)
    c.drag()?.up(mv({ x: endX(10), y: yOf(c.env, 28), step: 10, key: 60 }));
    expect(c.live[0].len).toBe(6);
    expect(c.rec.cancels).toBe(1);
  });

  it('a short note keeps its length handle even where the end sits on its own head', () => {
    const c = makeEnv([note(0, 60, 0.25)]);
    // at pps 16 the end is 4 px from the head: inside the handle's few px of its OWN attack —
    // only ANOTHER repeat's head covers an end (a length that meets the loop)
    const endX = GEO.kw + 0.25 * GEO.pps;
    expect(scoreHover(c.env, { clientX: endX, clientY: yOf(c.env, 28) })).toBe('ew-resize');
    // the press lands on the head, whose whole body is the end zone: it resizes
    scoreDown(c.env, ptr({ x: GEO.kw + 2, y: yOf(c.env, 28), step: 0.125, key: 60 }));
    const g = c.rec.gestures[0];
    expect(g.label).toBe('Note length');
    c.drag()?.move(mv({ x: GEO.kw + 5.25 * GEO.pps, y: yOf(c.env, 28), step: 5.25, key: 60 }));
    expect(notesOf(g)[0].len).toBe(5); // the end snaps to the grid (5.25 → 5)
    c.drag()?.up(mv({ x: endX, y: yOf(c.env, 28), step: 0.25, key: 60 }));
    expect(c.live[0].len).toBe(5);
  });

  it('Alt places the note free of the snap grid (the control promises no grid)', () => {
    const c = makeEnv([note(0, 60)]);
    c.ctx.snap = () => 4;
    scoreDown(c.env, ptr(atEnv(c.env, 9, 24), { alt: true }));
    expect(c.live.at(-1)?.step).toBe(9); // the unit is off: the placement is free
    const c2 = makeEnv([note(0, 60)]);
    c2.ctx.snap = () => 4;
    scoreDown(c2.env, ptr(atEnv(c2.env, 9, 24)));
    expect(c2.live.at(-1)?.step).toBe(8); // the plain press snaps to the four-step grid
    expect(c2.live.at(-1)?.len).toBe(2); // and takes the last touched length
  });

  it('Shift-draw near the song\u2019s end starts at one grid step, not the last length', () => {
    const c = makeEnv([]);
    c.ctx.setLastLen(4, false);
    scoreDown(c.env, ptr(atEnv(c.env, MAX - 1, 28), { shift: true }));
    expect(c.live).toHaveLength(1); // the last length would have rejected the start outright
    expect(c.live[0].len).toBe(1);
    c.drag()?.move(mv(atEnv(c.env, MAX, 28)));
    c.drag()?.up(mv(atEnv(c.env, MAX, 28)));
    endScoreGesture();
  });

  it('a resize never pushes an end past the song\u2019s bound', () => {
    const c = makeEnv([note(MAX - 8, 60, 8)]);
    const endX = GEO.kw + MAX * GEO.pps;
    scoreDown(c.env, ptr({ x: endX + 2, y: yOf(c.env, 28), step: MAX + 0.125, key: 60 }));
    const g = c.rec.gestures[0];
    expect(g.label).toBe('Note length');
    c.drag()?.move(mv({ x: endX + 2 + 4 * GEO.pps, y: yOf(c.env, 28), step: MAX + 4.125, key: 60 }));
    expect(notesOf(g)[0].len).toBe(8); // the room is zero: the drag is bounded, not rejected
    c.drag()?.up(mv({ x: endX + 2, y: yOf(c.env, 28), step: MAX + 0.125, key: 60 }));
    expect(c.live[0].len).toBe(8);
  });

  it('a value key that would not fit says so and keeps the default', () => {
    const c = makeEnv([note(MAX - 8, 60, 8)]);
    c.ctx.setSel(new Set([0]), true);
    expect(scoreKey(c.env, keyEv({ key: 'w' }))).toBe(true);
    expect(c.rec.commits).toHaveLength(0);
    expect(c.live[0].len).toBe(8);
    expect(c.rec.says.at(-1)).toBe('That length would not fit');
  });

  it('numpad value keys fall through to the pattern shortcuts', () => {
    const c = makeEnv([note(0, 60)]);
    c.ctx.setSel(new Set([0]), true);
    expect(scoreKey(c.env, keyEv({ key: '4', code: 'Numpad4' }))).toBe(false);
    expect(c.live[0].len).toBe(4);
    expect(scoreKey(c.env, keyEv({ key: '4' }))).toBe(true); // the number row sets the value
    expect(c.live[0].len).toBe(2);
  });

  it('a move never pushes an end past the song\u2019s bound', () => {
    const r = moveDiatonic([note(MAX - 6, 60, 4)], [0], 4, 0, 0, CH);
    expect(r.notes[0].step).toBe(MAX - 4); // the end at MAX caps the move at +2
  });

  it('a press before the notation lands starts no gesture', () => {
    const c = makeEnv([note(0, 60)]);
    const mid = atEnv(c.env, 0, 28);
    c.env.sp = () => null;
    c.env.plane = () => { throw new Error('plane before notation'); }; // the real env dereferences the score here
    expect(() => scoreDown(c.env, ptr(mid, { button: 2 }))).not.toThrow();
    expect(scoreGestureOpen()).toBe(false);
    expect(c.live).toHaveLength(1);
  });

  it('an outside edit releases the wheel binding instead of writing through a stale slot', () => {
    wheelCalls.length = 0;
    const c = makeEnv([note(0, 60)]);
    const wheel = (over: Partial<WheelEvent>) => scoreWheel(c.env, ({ clientX: atEnv(c.env, 0, 28).x, clientY: atEnv(c.env, 0, 28).y, deltaY: -120, deltaX: 0, deltaMode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...over } as unknown as WheelEvent));
    expect(wheel({})).toBe(true); // 60 up a degree, bound
    c.live.splice(0, c.live.length, note(0, 55)); // an outside rewrite: the slot holds a different note
    expect(wheel({})).toBe(false); // the binding released: the scroll keeps it
    expect(wheelCalls).toHaveLength(1); // no write through the stale slot
  });

  it('a same-pitch replacement shifted into the bound slot releases the binding', () => {
    wheelCalls.length = 0;
    const c = makeEnv([note(0, 60), note(4, 62)]);
    const wheel = (over: Partial<WheelEvent>) => scoreWheel(c.env, ({ clientX: atEnv(c.env, 0, 28).x, clientY: atEnv(c.env, 0, 28).y, deltaY: -120, deltaX: 0, deltaMode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...over } as unknown as WheelEvent));
    expect(wheel({})).toBe(true); // C4 up a degree: D4, bound
    c.live.splice(0, c.live.length, { ...c.live[0], p: 62 }, { ...c.live[1], p: 62 }); // the write landed: both notes hold D4
    c.live.splice(0, 1); // an outside delete shifts the other D4 into the bound slot
    expect(wheel({})).toBe(false); // the pitch check alone would pass: the fingerprint (the step) does not
    expect(wheelCalls).toHaveLength(1); // no write through the stale slot
    expect(c.live[0].p).toBe(62); // the survivor untouched
  });
