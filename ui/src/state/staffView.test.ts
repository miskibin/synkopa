// The mock's staff_view against the same sketch score the MusicXML tests import: which staff
// each layout puts the notes on, that a read is not an edit, and the error paths. The mock has
// no notation engine (score_actions.rs `staff_view` does the real quantizing, voicing and
// spelling), so only the layout contract is asserted here, not the engraving.
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
beforeAll(() => {
  const noop = () => {};
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout });
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
});

let mock: MockBackend;
let store: typeof import('./store');
let edit: typeof import('./edit');
const sync = () => syncEngine(mock, store, edit);
const FILE = 'C:\\Music\\Sketch.musicxml';

beforeEach(async () => {
  vi.resetModules();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  await sync();
});

describe('the Score view read (mock staff_view)', () => {
  it('the grand layout splits the sketch at C4, the single-staff layouts move everything', async () => {
    const r = await mock.musicxmlImport({ path: FILE, parts: [0] });
    const pid = r.patternId, ch = r.channelIds[0];
    const grand = await mock.staffView({ pattern: pid, ch });
    // every note is written, a tied one as more than one head
    const written = (r: typeof grand) => new Set(r.score.events.filter(e => !e.rest).map(e => e.noteIx)).size;
    expect(written(grand)).toBe(9);
    expect(new Set(grand.score.events.filter(e => !e.rest).map(e => e.staff))).toEqual(new Set([1, 2]));
    expect(grand.score.timeNum).toBe(4);
    expect(grand.score.divisions).toBe(48);
    const treble = await mock.staffView({ pattern: pid, ch, layout: 'treble' });
    expect(treble.score.events.every(e => e.staff === 1)).toBe(true);
    expect(written(treble)).toBe(9);
    const bass = await mock.staffView({ pattern: pid, ch, layout: 'bass' });
    expect(bass.score.events.every(e => e.staff === 2)).toBe(true);
  });

  it('a read is not an edit: the project and its revision stay put', async () => {
    const r = await mock.musicxmlImport({ path: FILE, parts: [0] });
    await sync();
    // a clone: `store.S.project` is a live reference the store merges into in place
    const before = JSON.parse(JSON.stringify(store.S.project)), rev = store.S.revision;
    await mock.staffView({ pattern: r.patternId, ch: r.channelIds[0] });
    await sync(); // pull the backend's own state in: a read that had touched it would show here
    expect(store.S.revision).toBe(rev);
    expect(store.S.project).toEqual(before);
  });

  it('chord groups keep their voice per staff when the staves interleave', async () => {
    // grand layout, five notes at step 0: staff 1 takes C4/16, E4/8, G4/2 — staff 2 takes
    // G3/12, A3/4. The two groups interleave in onset order; the engine groups by staff and
    // keeps every note (notation.rs groups one onset's notes per staff before voicing).
    const ch = 9001, pid = 9002;
    const note = (p: number, len: number) => ({ ch, step: 0, len, p, v: 0.9, trig: false });
    await mock.applyOps([
      { op: 'putChannel', channel: { id: ch, name: 'Stack', kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
      { op: 'putPattern', pattern: { id: pid, name: 'Interleave', color: '#7c8cf8', bar: 4, len: 4, minLen: 4, notes: [note(60, 16), note(55, 12), note(64, 8), note(57, 4), note(67, 2)] } },
    ]);
    const r = await mock.staffView({ pattern: pid, ch, layout: 'grand' });
    expect(r.score.shortened).toBe(0);
    expect(r.score.events.filter(e => !e.rest)).toHaveLength(5);
    expect(r.score.events.filter(e => e.staff === 1).every(e => e.voice === 1)).toBe(true);
    expect(r.score.events.filter(e => e.staff === 2).every(e => e.voice === 1)).toBe(true);
  });

  it('errors name what is missing', async () => {
    const r = await mock.musicxmlImport({ path: FILE, parts: [0] });
    await expect(mock.staffView({ pattern: r.patternId, ch: r.channelIds[0], layout: 'alto' as 'grand' })).rejects.toThrow('unknown layout');
    await expect(mock.staffView({ pattern: 999_999 as never, ch: r.channelIds[0] })).rejects.toThrow('no pattern 999999');
    await expect(mock.staffView({ pattern: r.patternId, ch: 12345 as never })).rejects.toThrow('no channel 12345');
  });

  it('a flat key spells its own side, and a return to the key reads natural while the flat reads flat', async () => {
    const ch = 4423, pid = 4424;
    const note = (p: number, step: number, len = 4) => ({ ch, step, len, p, v: 0.9, trig: false });
    await mock.applyOps([
      { op: 'setKey', key: 5, scale: 1 }, // F major
      { op: 'putChannel', channel: { id: ch, name: 'F', kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 65 } },
      { op: 'putPattern', pattern: { id: pid, name: 'B natural', color: '#7c8cf8', bar: 4, len: 4, minLen: 4, notes: [note(71, 0), note(70, 4)] } },
    ]);
    const r = await mock.staffView({ pattern: pid, ch });
    const bs = r.score.events.filter(e => !e.rest).map(e => ({ step: e.step, alter: e.alter, acc: e.accidental }));
    // the key spells its own side: B flat as letter B alter −1 (no glyph), the natural with
    // a natural glyph, the flat after it with a flat glyph
    expect(bs[0]).toEqual({ step: 6, alter: 0, acc: 'natural' });
    expect(bs[1]).toEqual({ step: 6, alter: -1, acc: 'flat' });
  });

  it('a third line at once is written shorter, never left out', async () => {
    const ch = 4531, pid = 4532;
    const note = (p: number, step: number, len: number) => ({ ch, step, len, p, v: 0.9, trig: false });
    const notes = [note(62, 0, 16), note(64, 2, 12), note(61, 4, 4), note(61, 14, 4)];
    await mock.applyOps([
      { op: 'putChannel', channel: { id: ch, name: 'Lines', kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
      { op: 'putPattern', pattern: { id: pid, name: 'Lines', color: '#7c8cf8', bar: 4, len: 4, minLen: 4, notes } },
    ]);
    const r = await mock.staffView({ pattern: pid, ch });
    expect(r.score.shortened).toBeGreaterThan(0);
    expect([...new Set(r.score.events.filter(e => !e.rest).map(e => r.notes[e.noteIx!]))].sort()).toEqual([0, 1, 2, 3]);
    // one sharp for the bar's two C sharps
    expect(r.score.events.filter(e => e.midi === 61 && !e.tieStop).map(e => e.accidental)).toEqual(['sharp', undefined]);
  });

  it('a channel loop counts its own lane steps: repeats land where the engine folds them', async () => {
    const ch = 4641, pid = 4642;
    const note = (p: number, step: number) => ({ ch, step, len: 4, p, v: 0.9, trig: false });
    await mock.applyOps([
      { op: 'putChannel', channel: { id: ch, name: 'Rate', kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
      // a 1/32 lane (8 steps per beat): its loop of 4 lane steps is 2 sixteenths
      { op: 'putPattern', pattern: { id: pid, name: 'Rate', color: '#7c8cf8', bar: 4, len: 4, minLen: 4, channelLoops: { [String(ch)]: 4 }, channelRates: { [String(ch)]: 8 }, notes: [note(60, 0)] } },
    ]);
    const r = await mock.staffView({ pattern: pid, ch });
    const onsets = r.score.events.filter(e => !e.rest).map(e => e.onset);
    expect(onsets).toEqual([0, 2, 4, 6, 8, 10, 12, 14]);
  });
});
