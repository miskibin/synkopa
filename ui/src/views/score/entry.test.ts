import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Channel, Note, Pattern } from '../../api/types';
import { mockNotation } from '../../api/mockNotation';
import type { RollCtx } from '../roll/types';
import type { Reading, Surface } from './edit';
import { armed, pressAccidental } from './accidental';
import { engrave } from './engrave';
import { caret, entryClicked, entryKey, keepOnStaff, startEntry, stopEntry } from './entry';

const chan = { id: 1, root: 60 } as Channel;
const note = (p: number, step: number, len: number, ch = 1): Note => ({ ch, step, len, p, trig: false });

/** A page the keys are pressed on. `stale`: it is never read again, as while typing fast. */
function desk(notes: Note[], o: { bars?: number; fifths?: number; loop?: number; auto?: boolean; stale?: boolean; tab?: boolean; layout?: 'grand' | 'treble' } = {}) {
  const s = { notes: notes.slice(), sel: new Set<number>(), len: 4, said: '', undo: [] as Note[][] };
  const pt = () => ({ id: 1, name: '', color: '', len: (o.bars ?? 2) * 4, bar: 4, notes: s.notes, ...(o.loop ? { channelLoops: { 1: o.loop } } : {}), ...(o.auto ? { channelLoopModes: { 1: 'bar' } } : {}) }) as unknown as Pattern;
  const ctx = {
    pt, ch: () => chan, notes: () => s.notes, sel: () => s.sel, setSel: (n: Set<number>) => { s.sel = n; }, lastLen: () => s.len, setLastLen: (l: number) => { s.len = l; }, lastVel: () => 1,
    commitNotes: (n: Note[]) => { s.undo.push(s.notes); s.notes = n; }, audition: vi.fn(), say: (m: string) => { s.said = m; },
  } as unknown as RollCtx;
  const look = (): Reading => {
    const m = mockNotation(pt(), chan, o.layout ?? 'treble', o.fifths ?? 0);
    return { page: engrave(m.score, { width: 140, layout: m.layout, staves: true, octaveUp: false }), score: m.score, notes: m.notes, was: s.notes, places: new Map() };
  };
  const first = look(), read = () => (o.stale ? first : look());
  const surface = { ctx, read, tuning: () => (o.tab ? [64, 59, 55, 50, 45, 40] : null) } as unknown as Surface;
  const key = (k: string, more: object = {}) => entryKey(surface, { key: k, code: '', altKey: false, shiftKey: false, ctrlKey: false, metaKey: false, repeat: false, preventDefault() {}, stopPropagation() {}, ...more } as unknown as KeyboardEvent);
  return { s, ctx, read, key, type: (keys: string) => { for (const k of keys) key(k, k !== k.toLowerCase() ? { shiftKey: true } : {}); }, on: () => startEntry(ctx, read()) };
}
const short = (n: Note) => [n.p, n.step, n.len];
beforeEach(stopEntry);

describe('turning it on', () => {
  it('nothing but N does anything while it is off', () => {
    const d = desk([note(60, 0, 4)]);
    for (const k of ['a', 'c', 'g', '0', 'Backspace', 'ArrowLeft', 'ArrowUp', 'Escape']) expect(d.key(k), k).toBe(false);
    expect([d.s.notes.length, d.s.undo.length, caret()]).toEqual([1, 0, null]);
  });
  it('N turns it on after the last note, Esc and N turn it off', () => {
    const d = desk([note(60, 0, 4), note(62, 4, 8)]);
    expect(d.key('n')).toBe(true);
    expect(caret()).toMatchObject({ step: 12, staff: 1 });
    d.key('Escape');
    expect(caret()).toBeNull();
    d.key('n'); d.key('n');
    expect(caret()).toBeNull();
  });
  it('starts on the selected note', () => {
    const d = desk([note(60, 0, 4), note(62, 4, 8)]);
    d.s.sel = new Set([1]); d.on();
    expect([caret()!.step, d.s.sel.size]).toEqual([4, 0]);
  });
  it('the Tab view does not have it', () => {
    const d = desk([], { tab: true });
    expect([d.key('n'), caret()]).toEqual([false, null]);
  });
});

describe('writing', () => {
  for (const stale of [false, true]) it('letters go on by the value, each to the nearest octave; 0 leaves a rest' + (stale ? ' (page not read again yet)' : ''), () => {
    const d = desk([], { stale });
    d.on(); d.type('cg0c'); // C5 is nearest to the middle line, G4 a fourth below it
    expect(d.s.notes.map(short)).toEqual([[72, 0, 4], [67, 4, 4], [72, 12, 4]]);
    expect(caret()!.step).toBe(16);
    expect(d.s.undo).toHaveLength(3); // a rest with nothing under it is no edit
  });
  it('writes in the key', () => {
    const d = desk([], { fifths: 1 });
    d.on(); d.type('f');
    expect(d.s.notes[0].p).toBe(66);
  });
  it('Shift and a letter build a chord upwards, then the melody goes on after it', () => {
    const d = desk([]);
    d.on(); d.type('cEGcf');
    // from the note the chord was built on: a row of chords does not climb
    expect(d.s.notes.map(short)).toEqual([[72, 0, 4], [76, 0, 4], [79, 0, 4], [72, 4, 4], [77, 8, 4]]);
  });
  it('writes over what the staff starts there, and nothing else', () => {
    const other = note(50, 4, 4, 2), d = desk([note(60, 0, 4), note(62, 4, 2), note(64, 6, 2), note(65, 8, 4), other]);
    d.s.sel = new Set([1]); d.on(); d.type('g');
    expect(d.s.notes.map(short)).toEqual([[60, 0, 4], [65, 8, 4], [50, 4, 4], [67, 4, 4]]);
    d.type('0');
    expect(d.s.notes.some(n => n.step === 8)).toBe(false);
  });
  it('goes on past the end of the pattern', () => {
    const d = desk([note(60, 0, 32)]);
    d.on(); d.type('0c');
    expect(short(d.s.notes[1]).slice(1)).toEqual([36, 4]);
  });
  it('stops where a loop set by hand starts over; an automatic loop grows', () => {
    const d = desk([note(60, 0, 4)], { loop: 4 });
    d.on(); d.s.said = '';
    while (caret()!.step > 4) d.key('ArrowLeft');
    d.type('c0');
    expect([d.s.notes.length, caret()!.step, d.s.said !== '']).toEqual([1, 4, true]);
    stopEntry();
    const a = desk([note(60, 0, 4)], { loop: 16, auto: true });
    a.on(); a.type('c');
    expect(a.s.notes).toHaveLength(2);
    stopEntry();
    // from its end, not from the end of its repeats, and never folded back over what is there
    const full = desk([note(60, 0, 4), note(62, 12, 4)], { loop: 16, auto: true, bars: 4 });
    full.on();
    expect(caret()!.step).toBe(16);
    full.type('c');
    expect(full.s.notes.map(short)).toEqual([[60, 0, 4], [62, 12, 4], [60, 16, 4]]);
  });
});

describe('correcting', () => {
  for (const stale of [false, true]) it('Backspace takes notes back one by one' + (stale ? ' (page not read again yet)' : ''), () => {
    const d = desk([], { stale });
    d.on(); d.type('cEd'); d.key('Backspace');
    expect([d.s.notes.map(n => n.p), caret()!.step]).toEqual([[72, 76], 4]);
    d.key('Backspace');
    expect([d.s.notes, caret()!.step]).toEqual([[], 0]);
    d.key('Backspace');
    expect(d.s.undo).toHaveLength(5);
  });
  it('the arrows move the note just written: a degree, a semitone, an octave', () => {
    const d = desk([]);
    d.on(); d.type('c'); d.key('ArrowUp');
    expect(d.s.notes[0].p).toBe(74);
    d.key('ArrowDown', { shiftKey: true });
    expect(d.s.notes[0].p).toBe(73);
    d.key('ArrowDown', { ctrlKey: true });
    expect(d.s.notes[0].p).toBe(61);
    d.type('e'); // near the note as it is now
    expect(d.s.notes[1].p).toBe(64);
  });
  it('left and right walk the notes and the bars', () => {
    const d = desk([note(60, 0, 2), note(62, 2, 6), note(64, 16, 4)]), at = () => caret()!.step;
    d.on();
    expect(at()).toBe(20);
    d.key('ArrowLeft'); expect(at()).toBe(16);
    d.key('ArrowLeft', { ctrlKey: true }); expect(at()).toBe(0);
    d.key('ArrowRight'); expect(at()).toBe(2);
    d.key('ArrowRight'); expect(at()).toBe(8);
    d.key('ArrowRight', { ctrlKey: true }); expect(at()).toBe(16);
  });
  it('Alt and an arrow change the staff, and letters go near it', () => {
    const d = desk([], { layout: 'grand' });
    d.on(); d.key('ArrowDown', { altKey: true });
    expect(caret()!.staff).toBe(2);
    d.type('c');
    expect(d.s.notes[0].p).toBe(48);
  });
  it('undo and redo take the caret along, edit by edit', () => {
    const d = desk([]), undo = () => { d.key('z', { ctrlKey: true }); d.s.notes = d.s.undo.pop()!; };
    d.on(); d.type('cE'); d.key('ArrowUp'); d.type('d');
    undo(); // the d
    expect([caret()!.step, caret()!.made?.keys]).toEqual([4, [72, 77]]);
    undo(); // the arrow: the caret stays behind the chord
    expect([caret()!.step, caret()!.made?.keys]).toEqual([4, [72, 76]]);
    const chord = d.s.notes;
    undo(); // the chord's second note
    expect([caret()!.step, caret()!.made?.keys]).toEqual([4, [72]]);
    d.key('Z', { ctrlKey: true, shiftKey: true }); d.s.notes = chord;
    expect(caret()!.made?.keys).toEqual([72, 76]);
  });
  it('undo of somebody else\'s edit leaves the caret alone', () => {
    const d = desk([]);
    d.on(); d.type('c'); d.s.notes = [...d.s.notes, note(50, 12, 4)];
    d.key('z', { ctrlKey: true });
    expect(caret()!.step).toBe(4);
  });
  it('two undos before the page answers go back two notes', () => {
    const d = desk([]);
    d.on(); d.type('cde'); d.key('z', { ctrlKey: true }); d.key('z', { ctrlKey: true });
    expect(caret()!.step).toBe(4);
  });
  it('the caret goes to a staff that is there when the layout changes', () => {
    const d = desk([note(48, 0, 4)], { layout: 'grand' });
    d.on(); expect(caret()!.staff).toBe(2);
    keepOnStaff(desk([note(48, 0, 4)], { layout: 'treble' }).read());
    expect(caret()!.staff).toBe(1);
  });
  it('undo puts the caret back before the note', () => {
    const d = desk([]);
    d.on(); d.type('c');
    const near = caret()!.near;
    d.type('g');
    expect([d.key('z', { ctrlKey: true }), caret()!.step, caret()!.near]).toEqual([false, 4, near]);
  });
  it('a click moves the caret: after a note it wrote, onto one that was there', () => {
    const d = desk([note(60, 0, 4), note(62, 4, 4)]);
    d.on(); d.s.sel = new Set([0]); entryClicked(d.ctx, d.read(), 1);
    expect(caret()!.step).toBe(0);
    const before = d.read();
    d.s.notes = [...d.s.notes, note(64, 8, 4)]; d.s.sel = new Set([2]); entryClicked(d.ctx, before, 1);
    expect(caret()!.step).toBe(12);
  });
});

it('an accidental pressed first goes on the next letter only', () => {
  const d = desk([]);
  d.on();
  pressAccidental(d.ctx, d.read(), -1);
  d.type('ee');
  expect(d.s.notes.map(n => [n.p, n.spell])).toEqual([[75, -3], [76, undefined]]);
  expect(armed()).toBeNull();
});

it('an accidental on a note the caret stands behind: the chord goes on, Backspace takes all of it, undo gives it back', () => {
  const d = desk([]);
  d.on(); d.type('d');
  d.s.sel = new Set([0]);
  pressAccidental(d.ctx, d.read(), -1);
  expect([d.s.notes[0].p, caret()!.made!.keys]).toEqual([73, [73]]);
  d.type('F');
  expect(caret()!.made!.keys).toEqual([73, 77]);
  d.key('Backspace');
  expect([d.s.notes.length, caret()!.step]).toEqual([0, 0]);
  d.type('d');
  d.s.sel = new Set([0]);
  pressAccidental(d.ctx, d.read(), -1);
  d.key('z', { ctrlKey: true });
  expect(caret()!.made!.keys).toEqual([74]);
});
