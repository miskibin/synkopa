import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// MusicXML scores against the mock backend, which imports like app/src/score_actions.rs: one
// pattern with a Keys channel per part, the score's key/meters/tempo marks on the opt-in, one
// undo step.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
beforeAll(() => {
  const noop = () => {};
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout });
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
});

let mock: MockBackend;
let A: typeof import('./actions');
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
const sync = () => syncEngine(mock, store, edit);
const FILE = 'C:\\Music\\Sketch.musicxml';

beforeEach(async () => {
  vi.resetModules();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  A = await import('./actions');
  store = await import('./store');
  ui = await import('./ui');
  await sync();
});

describe('MusicXML scores', () => {
  it('File → Import MusicXML opens the dialog for the picked file at the view start', async () => {
    await A.musicxmlImport();
    expect(ui.U.musicxmlWin?.path).toMatch(/\.musicxml$/);
    mock.dismissNextDialog = true;
    ui.setU('musicxmlWin', null);
    await A.musicxmlImport();
    expect(ui.U.musicxmlWin).toBeNull();
  });

  it('inspect lists the parts, the signature and the tempo marks', async () => {
    const f = await mock.musicxmlInspect(FILE);
    expect(f.title).toBe('Sketch');
    expect(f.num).toBe(4);
    expect(f.den).toBe(4);
    expect(f.fifths).toBe(-3);
    expect(f.mode).toBe('major');
    expect(f.tempoPoints).toEqual([{ beat: 0, bpm: 97 }, { beat: 8, bpm: 105 }]);
    expect(f.parts.map(p => [p.name, p.measures, p.notes, p.staves])).toEqual([['Piano', 4, 9, 2], ['Cello', 4, 2, 1]]);
    await expect(mock.musicxmlInspect('C:\\x.wav')).rejects.toThrow('not a MusicXML file');
  });

  it('an import is one pattern, one clip and a Keys channel per part, undone in one step', async () => {
    const before = store.plain(store.S.project);
    const r = await mock.musicxmlImport({ path: FILE, parts: [0, 1], setTempo: true, beat: 8 });
    await sync();
    const P = store.S.project;
    // placed at beat 8, the score opens there: the beats before it keep the project's tempo
    // (the base moves only when the score's first mark lands at project beat zero)
    expect(P.bpm).toBe(128);
    // the key (Eb major) and the maps travel with the notes: the score's beat-8 marks land at
    // the insertion beat + 8
    expect(P.key).toBe(3);
    expect(P.scale).toBe(1);
    expect(P.tempoPoints).toEqual([{ beat: 8, bpm: 97, ramp: false }, { beat: 16, bpm: 105, ramp: false }]);
    // the score states its opening 4/4 explicitly, so it travels even into another meter
    expect(P.sigPoints).toEqual([{ beat: 8, num: 4, den: 4 }, { beat: 16, num: 6, den: 8 }]);
    const pat = P.patterns.find(p => p.id === r.patternId)!;
    expect(pat.name).toBe('Sketch');
    expect(pat.notes).toHaveLength(11);
    expect(P.clips.find(c => c.id === r.clipId)).toMatchObject({ kind: 'pat', ref: r.patternId, start: 8, len: 4 });
    const chans = r.channelIds.map(id => P.channels!.find(c => c.id === id)!);
    expect(chans.map(c => [c.kind, c.name])).toEqual([['keys', 'Piano'], ['keys', 'Cello']]);
    expect(pat.notes.filter(n => n.ch === chans[0].id).map(n => n.p)).toEqual([72, 71, 67, 69, 72, 48, 55, 60, 64]);
    await A.undo();
    await sync();
    expect(store.S.project.patterns).toEqual(before.patterns);
    expect(store.S.project.channels).toEqual(before.channels);
    expect(store.S.project.bpm).toBe(before.bpm);
    expect(store.S.project.key).toBe(before.key);
    expect(store.S.project.scale).toBe(before.scale);
    expect(store.S.project.tempoPoints).toEqual(before.tempoPoints);
    expect(store.S.project.sigPoints).toEqual(before.sigPoints);
  });

  it('without the opt-in the project keeps its own time and key', async () => {
    const before = store.plain(store.S.project);
    await mock.musicxmlImport({ path: FILE, parts: [1] });
    await sync();
    const P = store.S.project;
    expect(P.bpm).toBe(before.bpm);
    expect(P.key).toBe(before.key);
    expect(P.scale).toBe(before.scale);
    expect(P.tempoPoints ?? []).toEqual(before.tempoPoints ?? []);
    expect(P.sigPoints ?? []).toEqual(before.sigPoints ?? []);
  });

  it('routeFree lands every new channel on its own insert, one undo step (engine `routeFree` parity)', async () => {
    const insBefore = store.plain(store.S.project).inserts;
    const r = await mock.musicxmlImport({ path: FILE, parts: [0, 1], beat: 8, routeFree: true });
    await sync();
    const chans = r.channelIds.map(id => store.S.project.channels!.find(c => c.id === id)!);
    // each channel its own new insert after the last (the demo routes a track into every insert),
    // named and coloured after it
    const maxBefore = Math.max(...insBefore.map(b => b.id));
    const inserts = chans.map(c => store.S.project.inserts.find(m => m.id === c.insert)!);
    expect(new Set(inserts.map(m => m.id)).size).toBe(chans.length);
    expect(inserts.every(m => m.id > maxBefore)).toBe(true);
    chans.forEach((c, k) => {
      expect(inserts[k].name).toBe(c.name);
      expect(inserts[k].color).toBe(c.color);
    });
    // one Ctrl+Z takes the channels and their inserts back
    await A.undo();
    await sync();
    expect(store.S.project.channels!.some(c => r.channelIds.includes(c.id))).toBe(false);
    expect(store.S.project.inserts).toEqual(insBefore);
  });

  it('one part goes into a channel, replacing or adding; only one part may', async () => {    const pat = store.S.project.patterns[0], ch = store.S.project.channels![0].id;
    const others = pat.notes.filter(n => n.ch !== ch).length;
    await mock.musicxmlImport({ path: FILE, parts: [0], into: { pattern: pat.id, ch, replace: true } });
    await sync();
    const after = store.S.project.patterns[0].notes;
    expect(after.filter(n => n.ch === ch).map(n => n.p)).toEqual([72, 71, 67, 69, 72, 48, 55, 60, 64]);
    expect(after.filter(n => n.ch !== ch)).toHaveLength(others);
    await mock.musicxmlImport({ path: FILE, parts: [0], into: { pattern: pat.id, ch, replace: false } });
    await sync();
    expect(store.S.project.patterns[0].notes.filter(n => n.ch === ch)).toHaveLength(18);
    await expect(mock.musicxmlImport({ path: FILE, parts: [0, 1], into: { pattern: pat.id, ch, replace: false } })).rejects.toThrow('exactly one');
    await expect(mock.musicxmlImport({ path: FILE, parts: [] })).rejects.toThrow('no notes');
  });

  // Beat plays drums and Bass a synth: together they are a pattern with both
  const melodic = () => store.S.project.patterns.find(p => p.name === 'Bass')!;
  const save = (pattern: number) => mock.musicxmlExport({ out: 'C:\\x.musicxml', pattern });

  it('export reports what it wrote and refuses an empty pattern', async () => {
    const r = await save(melodic().id);
    expect(r.notes).toBeGreaterThan(0);
    expect([r.parts, r.drums, r.shortened, r.quantized]).toEqual([1, [], 0, 0]);
    await A.musicxmlExport(melodic().id);
    expect(ui.U.readout).toMatch(/Exported|Wyeksportowano/);
    await expect(save(999_999)).rejects.toThrow('no pattern 999999');
  });

  it('export leaves muted notes out, as the engine does (they never sound)', async () => {
    const pat = melodic(), all = (await save(pat.id)).notes;
    const notes = pat.notes.map((n, i) => (i === 0 ? { ...n, muted: true } : { ...n }));
    await mock.applyOps([{ op: 'putPattern', pattern: { ...store.plain(pat), notes } }]);
    expect((await save(pat.id)).notes).toBe(all - 1);
  });

  it('export leaves the drums out and says which', async () => {
    const pat = melodic(), beat = store.S.project.patterns.find(p => p.name === 'Beat')!;
    const drums = [...new Set(beat.notes.map(n => n.ch))].map(id => store.S.project.channels!.find(c => c.id === id)!.name);
    await expect(save(beat.id)).rejects.toThrow('only drums');
    const alone = (await save(pat.id)).notes;
    await mock.applyOps([{ op: 'putPattern', pattern: { ...store.plain(pat), notes: [...store.plain(pat.notes), ...store.plain(beat.notes)] } }]);
    await sync();
    const r = await save(pat.id);
    expect([r.parts, r.notes, [...r.drums].sort()]).toEqual([1, alone, [...drums].sort()]);
    await A.musicxmlExport(pat.id);
    expect(ui.U.readout).toContain('drums left out: ' + r.drums.join(', '));
  });
});
