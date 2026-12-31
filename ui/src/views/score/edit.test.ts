import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Channel, Note, Op, Pattern } from '../../api/types';
import { mockNotation } from '../../api/mockNotation';
import type { Mods, RollCtx } from '../roll/types';
vi.mock('../../state/edit', async original => ({ ...await original<object>(), wheelEdit: (_k: string, _l: string, ops: unknown[]) => { turned = ops[0] as Note[]; } }));
import { endGesture, eventsOf, gestureOpen, hover, isDotted, dotted, key, moveNotes, moveStrings, press, rollOnly, setValue, spotOn, storedOf, type Moving, type Reading, type Surface, spans, wheel } from './edit';
import { armed, disarm, litNow, pressAccidental } from './accidental';
import { engrave } from './engrave';
import { xOfStep, yOfDia, type Head } from './model';
import { fingerScore, TUNINGS } from './tab';

let turned: Note[] = [];
const chan = { id: 1, root: 60 } as Channel;
const note = (p: number, step: number, len: number, more: Partial<Note> = {}): Note => ({ ch: 1, step, len, p, trig: false, ...more });

/** A page of `notes` with fake hands: `at` presses, `to` drags, `up` lets go. */
function desk(notes: Note[], o: { tab?: boolean; noStaff?: boolean; bars?: number; fifths?: number; loop?: number; snap?: number } = {}) {
  const pattern = { id: 1, name: '', color: '', len: (o.bars ?? 1) * 4, bar: 4, notes, ...(o.loop ? { channelLoops: { 1: o.loop } } : {}) } as unknown as Pattern;
  const s = { notes: notes.slice(), sel: new Set<number>(), len: 4, vel: 1, said: '', shown: null as Moving | null, steps: 0, open: 0 };
  const ctx = {
    pt: () => ({ ...pattern, notes: s.notes }), ch: () => chan, notes: () => s.notes, snap: () => o.snap ?? 1, scaleLock: () => null,
    sel: () => s.sel, setSel: (n: Set<number>) => { s.sel = n; }, lastLen: () => s.len, setLastLen: (l: number) => { s.len = l; }, lastVel: () => s.vel, setLastVel: (v: number) => { s.vel = v; },
    commitNotes: (n: Note[]) => { s.notes = n; s.steps++; }, notesOp: (n: readonly Note[]) => n as unknown as Op,
    gest: () => { s.open++; return { update: ([n]: Op[]) => { s.notes = n as unknown as Note[]; }, end: () => { s.open--; s.steps++; } }; },
    audition: vi.fn(), hold: vi.fn(), say: (m: string) => { s.said = m; }, setDragging: () => {}, setDragCursor: vi.fn(), bindMods: (cb: (m: Mods) => void) => { mods = cb; return () => {}; },
  } as unknown as RollCtx;
  let mods: (m: Mods) => void = () => {};
  const m = mockNotation(pattern, chan, o.tab ? 'treble' : 'auto', o.fifths ?? 0), places = o.tab ? fingerScore(m.score, TUNINGS.guitar, ix => { const k = notes[m.notes[ix]]?.string; return k == null ? undefined : k - 1; }) : new Map();
  const page = engrave(m.score, { width: 140, layout: m.layout, staves: !o.noStaff, octaveUp: o.tab, ...(o.tab ? { tab: { strings: 6, at: places } } : {}) });
  const read: Reading = { page, score: m.score, notes: m.notes, was: notes, places };
  let move: (e: PointerEvent) => void = () => {}, up = () => {};
  const surface: Surface = {
    ctx, read: () => read, spot: e => spotOn(page, e.clientX / 10, e.clientY / 10), tuning: () => (o.tab ? TUNINGS.guitar : null),
    show: x => { s.shown = x; }, marquee: () => {}, track: (_, a, b) => { move = a; up = b; return () => {}; }, autoScroll: () => ({ move() {}, stop() {} }),
  };
  const ev = (x: number, y: number, more = {}) => ({ clientX: x * 10, clientY: y * 10, button: 0, altKey: false, shiftKey: false, ctrlKey: false, metaKey: false, preventDefault() {}, ...more }) as unknown as PointerEvent;
  const sys = page.systems[0], five = sys.staves.find(b => b.staff)!, tabStaff = sys.staves.find(b => !b.staff);
  const turn = (h: Head, by: number) => { const was = wheel(surface, ev(h.x, sys.y + h.y, { deltaY: -100 * by, deltaX: 0, deltaMode: 0 }) as unknown as WheelEvent); s.notes = turned; return was; };
  return {
    s, ctx, surface, read, sys, ev, turn, mods: (x: Mods) => mods(x),
    at: (x: number, y: number, more = {}) => press(surface, ev(x, sys.y + y, more)), to: (x: number, y: number, more = {}) => move(ev(x, sys.y + y, more)), up: () => up(),
    /** Where a pitch's line and a step meet on the staff. */
    place: (d: number, step: number): [number, number] => [xOfStep(sys, step), yOfDia(five, 0, d)],
    string: (n: number, step: number): [number, number] => [xOfStep(sys, step), tabStaff!.y + (n - 1) * tabStaff!.gap],
    head: (i: number, onTab = false): Head => sys.heads.find(h => read.notes[h.e.noteIx!] === i && (h.string != null) === onTab)!,
    key: (k: string, more = {}) => key(surface, { key: k, code: '', altKey: false, shiftKey: false, ctrlKey: false, metaKey: false, preventDefault() {}, stopPropagation() {}, ...more } as unknown as KeyboardEvent),
  };
}
const C4 = 35, short = (n: Note) => [n.p, n.step, n.len];
beforeEach(() => { endGesture(); disarm(); });

describe('writing', () => {
  it('a click writes the line it is on, in the key, one undo step', () => {
    const d = desk([], { fifths: 1 });
    d.at(...d.place(C4 + 3, 4)); d.up(); // the F space in G major
    expect(d.s.notes.map(short)).toEqual([[66, 4, 4]]);
    expect([d.s.steps, d.s.open, [...d.s.sel]]).toEqual([1, 0, [0]]);
  });
  it('a click above a note joins its chord, off the grid too', () => {
    const d = desk([note(64, 4 / 3, 4 / 3), note(64, 0, 4 / 3), note(64, 8 / 3, 4 / 3)]), [x] = d.place(0, 4 / 3), [, y] = d.place(C4 + 7, 0);
    d.at(x + 0.2, y); d.up();
    expect(d.s.notes[3].step).toBeCloseTo(4 / 3, 5);
    expect(d.s.notes[3].p).toBe(72);
  });
  it('Shift draws the length, back to front as well', () => {
    const d = desk([]);
    d.at(...d.place(C4 + 4, 4), { shiftKey: true }); d.to(...d.place(C4 + 4, 10)); d.up();
    expect(d.s.notes.map(short)).toEqual([[67, 4, 6]]);
  });
  it('a click in a repeat of the loop writes into the loop', () => {
    const d = desk([note(72, 0, 2)], { loop: 8 });
    d.at(...d.place(C4 + 4, 12)); d.up();
    expect(d.s.notes[1].step).toBe(4);
  });
  it('shows what a click would write', () => {
    const d = desk([]), [x, y] = d.place(C4 + 4, 4), h = hover(d.surface, d.ev(x, d.sys.y + y + 0.1));
    expect(h.write).toMatchObject({ x, y });
  });
});

describe('dragging', () => {
  it('moves along the lines in time and pitch, with what is selected', () => {
    const d = desk([note(60, 0, 2), note(64, 4, 2), note(67, 8, 2)]);
    d.s.sel = new Set([0, 1]);
    const h = d.head(1), [x] = d.place(0, 8);
    d.at(h.x, h.y); d.to(x, h.y - 0.5); d.up();
    expect(d.s.notes.map(short)).toEqual([[62, 4, 2], [65, 8, 2], [67, 8, 2]]);
    expect(d.s.steps).toBe(1);
  });
  it('a press beside the middle of a head does not move its pitch', () => {
    const d = desk([note(66, 0, 2)]), h = d.head(0), [x] = d.place(0, 4);
    d.at(h.x, h.y + 0.45); d.to(x, h.y + 0.45); d.up();
    expect(d.s.notes.map(short)).toEqual([[66, 4, 2]]);
  });
  it('a click only selects', () => {
    const d = desk([note(60, 0, 2), note(64, 4, 2)]), h = d.head(1);
    d.at(h.x, h.y); d.up();
    expect(d.s.notes.map(short)).toEqual([[60, 0, 2], [64, 4, 2]]);
    expect([...d.s.sel]).toEqual([1]);
    expect(d.s.shown).toBeNull();
  });
  it('Shift copies, and toggles when nothing moved', () => {
    const d = desk([note(60, 0, 2)]), h = d.head(0), [x] = d.place(0, 8);
    d.at(h.x, h.y, { shiftKey: true }); d.to(x, h.y); d.up();
    expect(d.s.notes.map(short)).toEqual([[60, 0, 2], [60, 8, 2]]);
    d.at(h.x, h.y, { shiftKey: true }); d.up();
    expect([...d.s.sel].sort()).toEqual([0, 1]);
  });
  it('the end of a selected note sets its length', () => {
    const d = desk([note(60, 0, 4), note(72, 12, 4)]);
    d.s.sel = new Set([0]);
    const h = d.head(0), x = xOfStep(d.sys, 4) - 0.95;
    d.at(x, h.y); d.to(x + xOfStep(d.sys, 8) - xOfStep(d.sys, 4), h.y); d.up();
    expect(d.s.notes.map(short)).toEqual([[60, 0, 8], [72, 12, 4]]);
  });
  it('the right button takes every head it crosses, in one undo step', () => {
    const d = desk([note(72, 0, 4), note(72, 4, 4), note(72, 8, 4), note(60, 12, 4)]), a = d.head(0), b = d.head(2);
    d.at(a.x, a.y, { button: 2 }); d.to(b.x, b.y); d.up();
    expect(d.s.notes.map(short)).toEqual([[60, 12, 4]]);
    expect(d.s.steps).toBe(1);
  });
  it('a lost release ends the drag, and the late one does nothing', () => {
    const d = desk([note(60, 0, 2)]), h = d.head(0), [x] = d.place(0, 4);
    d.at(h.x, h.y); d.to(x, h.y);
    endGesture();
    expect([gestureOpen(), d.s.open]).toEqual([false, 0]);
    d.to(x + 20, h.y); d.up();
    expect(d.s.notes[0].step).toBe(4);
  });
  it('Alt pressed in the middle of a drag frees it from the grid', () => {
    const d = desk([note(60, 0, 2)], { snap: 4 }), h = d.head(0), x = xOfStep(d.sys, 5.5);
    d.at(h.x, h.y); d.to(x, h.y);
    expect(d.s.notes[0].step).toBe(4);
    d.mods({ alt: true, shift: false, ctrl: false });
    expect(d.s.notes[0].step).toBeCloseTo(5.5, 1);
    d.up();
  });
});

describe('on a page that is about to be read again', () => {
  it('a press on a head the wheel just moved takes that note', () => {
    const d = desk([note(72, 0, 4), note(60, 8, 4)]), h = d.head(0), [x] = d.place(0, 4);
    expect(d.turn(h, 1)).toBe(true);
    expect(d.s.notes.map(n => n.p)).toEqual([74, 60]);
    d.at(h.x, h.y); d.to(x, h.y);
    expect([...d.s.shown!.gone]).toHaveLength(1);
    d.up();
    expect(d.s.notes.map(short)).toEqual([[74, 4, 4], [60, 8, 4]]);
  });
  it('and the right button erases it', () => {
    const d = desk([note(72, 0, 4), note(60, 8, 4)]), h = d.head(0);
    d.turn(h, -1);
    d.at(h.x, h.y, { button: 2 }); d.up();
    expect(d.s.notes.map(short)).toEqual([[60, 8, 4]]);
  });
  it('a press on a head whose note changed elsewhere writes nothing', () => {
    const d = desk([note(72, 0, 4)]), h = d.head(0);
    d.s.notes = [note(79, 0, 4)];
    d.at(h.x, h.y); d.up();
    expect(d.s.notes).toHaveLength(1);
  });
});

it('the length handle works in the repeat it is in', () => {
  const d = desk([note(72, 0, 8)], { loop: 8 });
  d.s.sel = new Set([0]);
  const [first, second] = spans(d.read, d.ctx, d.s.sel);
  expect([first.rep, second.rep]).toEqual([0, 8]);
  d.at(first.x1, first.y); d.to(first.x1 - 2, first.y);
  expect(d.s.shown!.rep).toBe(0);
  d.up();
});

describe('on a tab', () => {
  it('a click beside the strings writes nothing', () => {
    const d = desk([], { tab: true, noStaff: true }), [x, y] = d.string(6, 4);
    d.at(x, y + 6); d.up();
    expect(d.s.notes).toEqual([]);
  });
  it('arrows move by a fret', () => {
    const d = desk([note(72, 0, 4)], { tab: true });
    d.s.sel = new Set([0]);
    d.key('ArrowUp');
    expect(d.s.notes[0].p).toBe(73);
  });
  it('a fret goes on the string the note is shown on when its own cannot play it', () => {
    const d = desk([note(63, 0, 4, { string: 1 })], { tab: true });
    expect(d.head(0, true).string).toBe(1);
    d.s.sel = new Set([0]);
    d.key('3');
    expect(d.s.notes[0]).toMatchObject({ p: 62, string: 2 });
  });
  it('a click writes on the string, and digits set its fret', () => {
    const d = desk([], { tab: true });
    d.at(...d.string(2, 4)); d.up();
    expect(d.s.notes[0]).toMatchObject({ step: 4, string: 2 });
    d.key('1'); d.key('2');
    expect(d.s.notes[0]).toMatchObject({ p: 59 + 12, string: 2 });
  });
  it('a drag up or down changes the string, not the sound', () => {
    const d = desk([note(64, 0, 4, { string: 2 })], { tab: true }), h = d.head(0, true);
    expect(h.string).toBe(1);
    d.at(h.x, h.y); d.to(...d.string(3, 0)); d.up();
    expect(d.s.notes[0]).toMatchObject({ p: 64, string: 3, step: 0 });
    d.key('ArrowUp', { altKey: true });
    expect(d.s.notes[0].string).toBe(2);
  });
  it('does not put two notes on one string, or a note where it is not', () => {
    const strings = new Map([[0, 0], [1, 1]]), at = (i: number) => strings.get(i), notes = [note(64, 0, 4), note(60, 0, 4)];
    expect(moveStrings(notes, [1], -1, at, TUNINGS.guitar, chan)).toBeNull();
    expect(moveStrings(notes, [0], 6, at, TUNINGS.guitar, chan)).toBeNull();
    expect(moveStrings(notes, [0, 1], 1, at, TUNINGS.guitar, chan)!.map(n => n.string)).toEqual([2, 3]);
  });
  it('only blocks a group on the destination string of an unmoved attack on the same channel', () => {
    const notes = [note(64, 0, 4), note(64, 2, 4), note(60, 2.049, 4, { ch: 2 }), note(60, 0.05, 4), note(60, 2.049, 4)];
    const strings = [0, 0, 1, 1, 1], at = (i: number) => strings[i];
    expect(moveStrings(notes.slice(0, 4), [0, 1], 1, at, TUNINGS.guitar, chan)?.slice(0, 2).map(n => n.string)).toEqual([2, 2]);
    expect(moveStrings(notes, [0, 1], 1, at, TUNINGS.guitar, chan)).toBeNull();
    expect(moveStrings([notes[0], notes[1], { ...notes[4], step: 1.951 }], [0, 1], 1, i => i === 2 ? 1 : 0, TUNINGS.guitar, chan)).toBeNull();
  });
  it('moves a large tab selection without changing the other notes', () => {
    const selected = Array.from({ length: 1000 }, (_, i) => note(64, i * 2, 1));
    const other = Array.from({ length: 1000 }, (_, i) => note(60, i * 2 + 1, 1));
    const at = (i: number) => i < selected.length ? 0 : 1;
    let reads = 0;
    const notes = new Proxy([...selected, ...other], { get(target, key, receiver) {
      if (typeof key === 'string' && /^\d+$/.test(key)) reads++;
      return Reflect.get(target, key, receiver);
    } });
    const moved = moveStrings(notes, selected.map((_, i) => i), 1, at, TUNINGS.guitar, chan)!;
    expect(moved.slice(0, selected.length)).toEqual(selected.map(n => ({ ...n, string: 2 })));
    expect(moved.slice(selected.length)).toEqual(other);
    // A structural performance guard, independent of CPU speed: do not revisit the
    // pattern for each selected note (the old scan reads millions of entries here).
    expect(reads).toBeLessThan(notes.length * 12);
  });
});

describe('pitch and value', () => {
  it('moves by degree, an altered note keeping its distance', () => {
    expect(moveNotes([note(64, 0, 1), note(66, 1, 1)], [0, 1], 0, 1, 0, chan).map(n => n.p)).toEqual([65, 68]);
  });
  it('stops as a group at the edges', () => {
    const notes = [note(60, 1, 1), note(126, 4, 1)];
    expect(moveNotes(notes, [0, 1], -9, 9, 0, chan).map(short)).toEqual([[60, 0, 1], [126, 3, 1]]);
  });
  it('sets values on the selection, or for the next note', () => {
    const d = desk([note(60, 0, 2)]);
    setValue(d.ctx, () => 8);
    expect([d.s.len, d.s.notes[0].len]).toEqual([8, 2]);
    d.s.sel = new Set([0]);
    d.key('5'); d.key('.');
    expect(d.s.notes[0].len).toBe(6);
    d.key('.');
    expect(d.s.notes[0].len).toBe(4);
  });
  it('knows a dotted value', () => {
    expect([1.5, 3, 6, 24, 48].map(isDotted)).toEqual([true, true, true, true, true]);
    expect([1, 2, 16, 32, 5].map(isDotted)).toEqual([false, false, false, false, false]);
    expect(dotted(dotted(4))).toBe(4);
  });
  it('arrows without a selection change nothing', () => {
    const d = desk([note(60, 0, 2)]);
    expect(d.key('ArrowUp')).toBe(false);
    expect(d.s.steps).toBe(0);
  });
  it('leaves copying, undo and the transport to the roll and the app', () => {
    const k = (key: string, code = '', more = {}) => ({ key, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more });
    for (const e of [k('c', '', { ctrlKey: true }), k('z', '', { ctrlKey: true }), k(' '), k('Delete'), k('r')]) expect(rollOnly(e)).toBe(false);
    for (const e of [k('p'), k('s'), k('1', 'Digit1', { shiftKey: true }), k('a', '', { altKey: true })]) expect(rollOnly(e)).toBe(true);
  });
});

it('a second click on a deleted note does not take the next one of its pitch', () => {
  const d = desk([note(60, 0, 2), note(60, 4, 2)]), h = d.head(0);
  d.at(h.x, h.y, { button: 2 }); d.up();
  d.at(h.x, h.y, { button: 2 }); d.up();
  expect(d.s.notes.map(short)).toEqual([[60, 4, 2]]);
});

it('a page older than the pattern never points at another note', () => {
  const d = desk([note(60, 0, 2), note(64, 4, 2)]);
  d.s.notes = [note(64, 4, 2)];
  expect(d.read.score.events.map((_, k) => storedOf(d.read, d.ctx, k)).filter(i => i >= 0)).toEqual([]);
  expect(eventsOf(d.read, d.ctx, () => true).size).toBe(0);
});

describe('the accidental buttons', () => {
  const pick = (d: ReturnType<typeof desk>, ...i: number[]) => { d.s.sel = new Set(i); };
  it('a flat keeps the note on its line, and comes off again', () => {
    const d = desk([note(62, 0, 4), note(64, 4, 4)]);
    pick(d, 0);
    pressAccidental(d.ctx, d.read, -1);
    expect(d.s.notes[0]).toMatchObject({ p: 61, spell: -5 }); // D♭, not C♯
    expect([d.s.steps, litNow(d.ctx, d.read), d.s.notes[1].p]).toEqual([1, -1, 64]);
    // straight to another one, before the page is read again
    pressAccidental(d.ctx, d.read, 1);
    expect(d.s.notes[0]).toMatchObject({ p: 63, spell: 9 }); // D♯
    pressAccidental(d.ctx, d.read, 1);
    expect(d.s.notes[0].p).toBe(62);
    expect('spell' in d.s.notes[0]).toBe(false);
    expect(litNow(d.ctx, d.read)).toBeNull();
  });
  it('the page writes the chosen name', () => {
    const at = (n: Note) => { const e = desk([n]).read.score.events.find(x => !x.rest)!; return [e.step, e.alter, e.octave, e.accidental]; };
    expect(at(note(61, 0, 4, { spell: -5 }))).toEqual([1, -1, 4, 'flat']);
    expect(at(note(61, 0, 4, { spell: 7 }))).toEqual([0, 1, 4, 'sharp']);
    expect(at(note(60, 0, 4, { spell: 12 }))).toEqual([6, 1, 3, 'sharp']);
    expect(at(note(62, 0, 4, { spell: -5 }))).toEqual([1, 0, 4, undefined]);
  });
  it('taking it off goes back to the key signature, which also needs no button of its own', () => {
    const d = desk([note(66, 0, 4)], { fifths: 1 }); // F♯ in G major
    pick(d, 0);
    expect(litNow(d.ctx, d.read)).toBeNull();
    pressAccidental(d.ctx, d.read, 1);
    expect([d.s.steps, d.s.said !== '']).toEqual([0, true]);
    pressAccidental(d.ctx, d.read, 0);
    expect([d.s.notes[0].p, litNow(d.ctx, d.read)]).toEqual([65, 0]);
    pressAccidental(d.ctx, d.read, 0);
    expect(d.s.notes[0].p).toBe(66);
  });
  it('several notes each get it on their own line, in one step', () => {
    const d = desk([note(60, 0, 4), note(64, 0, 4), note(71, 4, 4)]);
    pick(d, 0, 1, 2);
    pressAccidental(d.ctx, d.read, 1);
    expect([d.s.notes.map(n => n.p), d.s.steps]).toEqual([[61, 65, 72], 1]);
  });
  it('nothing past the last key', () => {
    const d = desk([note(0, 0, 4)]);
    pick(d, 0);
    pressAccidental(d.ctx, d.read, -1);
    expect([d.s.notes[0].p, d.s.steps]).toEqual([0, 0]);
  });
  it('with nothing selected it waits for one note', () => {
    const d = desk([]);
    pressAccidental(d.ctx, d.read, -1);
    expect([armed(), litNow(d.ctx, d.read)]).toEqual([-1, -1]);
    pressAccidental(d.ctx, d.read, -1);
    expect(armed()).toBeNull();
    pressAccidental(d.ctx, d.read, -1);
    d.at(...d.place(C4 + 1, 0)); d.up();
    expect(d.s.notes[0]).toMatchObject({ p: 61, spell: -5 });
    expect(armed()).toBeNull();
  });
  it('a named note dragged by a line takes its accidental along', () => {
    const n = note(61, 0, 4, { spell: -5 });
    expect(moveNotes([n], [0], 0, 1, 0, chan)[0]).toMatchObject({ p: 63, spell: -4 + 1 }); // E♭
    expect(moveNotes([n], [0], 4, 0, 0, chan)[0]).toMatchObject({ p: 61, step: 4, spell: -5 });
  });
});
