import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';

// The guided start through the mock: the genre's project, every task checked against the
// project (not clicks), the fills, and the hints that follow the current task.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: vi.fn(async () => 'discard'), confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (f: () => void) => setTimeout(f, 0));
  vi.stubGlobal('cancelAnimationFrame', noop);
});

let mock: MockBackend;
let store: typeof import('./store');
let guide: typeof import('./guide');
let edit: typeof import('./edit');

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  guide = await import('./guide');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
});
afterEach(() => { mock.dispose(); });

const flush = async () => { for (let i = 0; i < 5; i++) await new Promise(r => setTimeout(r, 0)); };
const undone = (st: Parameters<typeof guide.tasks>[0]) => guide.tasks(st).filter(x => !x.done).map(x => x.id);

it('trap opens a two-bar backing with its kit, the 808 row, tempo, key and loop', async () => {
  guide.openGuide();
  expect(await guide.guideStart('trap')).toBe(true);
  await flush();
  const p = store.S.project;
  expect(guide.G.stage).toBe('drums');
  expect(p.bpm).toBe(103);
  expect(p.key).toBe(0);
  expect(p.loop).toEqual({ a: 0, b: 16 });
  const drums = p.patterns.find(x => x.id === guide.G.pat!.drums)!;
  const { U } = await import('./ui');
  expect(U.pat).toBe(drums.id);
  expect(U.cur).toMatchObject({ kind: 'pat', ref: drums.id });
  expect(drums.len).toBe(8);
  expect(new Set(drums.notes.map(n => n.ch))).toEqual(new Set([guide.G.kit.Hat, guide.G.kit.Snare]));
  guide.guideHeard(); // listening to the starter alone does not count
  expect(guide.G.heard.drums).toBe(false);
  expect(guide.G.pat!.bass).toBeNull(); // the 808 is a row of the beat
  expect(p.patterns.filter(x => x.id !== drums.id && guide.G.pat && Object.values(guide.G.pat).includes(x.id)).every(x => x.notes.length === 0)).toBe(true);
  expect(undone('drums')).toEqual(['Kick', 'Clap', '808', 'listen']); // the rack's row order
  // playlist rows close up: drums, chords, melody
  expect(p.clips.filter(c => c.kind === 'pat').map(c => c.track).sort()).toEqual([0, 0, 1, 2]);
});

it('the fill writes the drums but leaves the 808 and the melody to the user', async () => {
  guide.openGuide();
  await guide.guideStart('trap');
  await flush();
  const b808 = guide.G.kit['808']!;
  expect(guide.rackHints(guide.G.pat!.drums)?.get(guide.G.kit.Kick!)).toEqual([0, 9, 16, 30]);
  await guide.guideFill('drums');
  await flush();
  expect(undone('drums')).toEqual(['808', 'listen']);
  expect(guide.rackHints(guide.G.pat!.drums)?.get(b808)).toEqual([0, 9, 16, 30]);
  // the user's 808 hits (plain rack steps, the sample's root) survive a second fill
  const pt = store.S.project.patterns.find(x => x.id === guide.G.pat!.drums)!;
  const hit = (step: number) => ({ ch: b808, step, len: 1, v: 0.8, trig: true, pan: 0, fine: 0, slide: false, muted: false });
  await edit.commit([{ op: 'putPattern', pattern: { ...store.plain(pt), notes: [...store.plain(pt).notes, ...[0, 9, 16, 30].map(hit), { ...hit(3), ch: guide.G.kit.Kick! }] } }], 'test');
  await guide.guideFill('drums');
  await flush();
  expect(store.S.project.patterns.find(x => x.id === pt.id)!.notes).toContainEqual(expect.objectContaining({ ch: guide.G.kit.Kick, step: 3 }));
  expect(undone('drums')).toEqual(['listen']);
});

it('drum tasks tick off from the notes themselves; the hint follows the current row', async () => {
  guide.openGuide();
  await guide.guideStart('lofi');
  await flush();
  const kick = guide.G.kit.Kick!;
  expect(guide.rackHints(guide.G.pat!.drums)?.get(kick)).toEqual([0, 7, 10]);
  const pt = store.S.project.patterns.find(x => x.id === guide.G.pat!.drums)!;
  const hit = (step: number) => ({ ch: kick, step, len: 1, v: 0.8, trig: true, pan: 0, fine: 0, slide: false, muted: false });
  await edit.commit([{ op: 'putPattern', pattern: { ...store.plain(pt), notes: [hit(0), hit(7)] } }], 'test');
  await flush();
  expect(guide.rackHints(guide.G.pat!.drums)?.get(kick)).toEqual([10]); // only what is left
  await guide.guideFill('drums');
  await flush();
  expect(undone('drums')).toEqual(['listen']);
  guide.goStage('melody');
  guide.guideHeard(); // playing on another step does not count for the drums
  guide.goStage('drums');
  expect(undone('drums')).toEqual(['listen']);
  guide.guideHeard(); // playback started (Space or the button: Guide.tsx watches the transport)
  expect(undone('drums')).toEqual([]);
  // the hint moves off the rack once the drum rows are done
  expect(guide.rackHints(guide.G.pat!.drums)).toBeNull();
});

it('melody brings in chords and bass once; arrange and export complete the song', async () => {
  guide.openGuide();
  await guide.guideStart('lofi');
  await flush();
  guide.goStage('melody');
  await flush();
  const p = () => store.S.project;
  const notesOf = (id: number) => p().patterns.find(x => x.id === id)!.notes.length;
  expect(notesOf(guide.G.pat!.chords)).toBeGreaterThan(0);
  expect(notesOf(guide.G.pat!.bass!)).toBeGreaterThan(0);
  expect(undone('melody')).toEqual(['notes', 'pitches', 'listen']);
  guide.guideHeard(); // playing before there is a melody hears nothing of it
  expect(undone('melody')).toEqual(['notes', 'pitches', 'listen']);
  // no fill for the melody: the user draws it (here: four notes, three pitches)
  const mel = p().patterns.find(x => x.id === guide.G.pat!.melody)!;
  const n = (step: number, pitch: number) => ({ ch: guide.G.melodyCh!, step, len: 2, p: pitch, v: 0.8, trig: false, pan: 0, fine: 0, slide: false, muted: false });
  await edit.commit([{ op: 'putPattern', pattern: { ...store.plain(mel), notes: [n(0, 69), n(4, 72), n(8, 76), n(12, 69)] } }], 'test');
  await flush();
  expect(undone('melody')).toEqual(['listen']);
  guide.guideHeard();
  expect(undone('melody')).toEqual([]);
  guide.goStage('arrange');
  await flush();
  expect(p().loop).toBeNull();
  expect(undone('arrange')).toEqual(['length', 'breathe']);
  await guide.guideFill('arrange');
  await flush();
  expect(undone('arrange')).toEqual([]);
  guide.guideExported('C:/beats/first.wav', 'wav'); // the task asks for an MP3
  expect(undone('export')).toEqual(['export']);
  guide.guideExported('C:/beats/first.mp3', 'mp3');
  expect(undone('export')).toEqual([]);
});

it('in the guide the melody keeps to the key and inside the loop; the full studio is free', async () => {
  const pattern = await import('./pattern');
  guide.openGuide();
  await guide.guideStart('trap'); // C minor, four bars of chords
  await flush();
  guide.goStage('melody');
  await flush();
  expect(guide.backingNames().length).toBeGreaterThan(0); // the coach names what was added
  const mel = () => store.S.project.patterns.find(x => x.id === guide.G.pat!.melody)!;
  const n = (step: number, pitch: number, len = 2) => ({ ch: guide.G.melodyCh!, step, len, p: pitch, v: 0.8, trig: false, pan: 0, fine: 0, slide: false, muted: false });
  // E4 and B4 are not in C minor: they land on a scale note next to them; a note past bar 4
  // comes back inside, one that runs over the end is cut at it
  await edit.commit([pattern.putNotes(mel(), [n(0, 64), n(4, 71), n(70, 67), n(60, 63, 8)])], 'test');
  await flush();
  const got = mel().notes.map(x => [x.step, x.len, x.p]);
  expect(got[0][2]).not.toBe(64);
  expect([63, 65]).toContain(got[0][2]);
  expect([70, 72]).toContain(got[1][2]);
  expect(got[2]).toEqual([62, 2, 67]);
  expect(got[3]).toEqual([60, 4, 63]);
  expect(guide.melodyLimits()).toMatchObject({ end: 64, bars: 4 });
  // + bar is refused (the melody stays as long as the chords), a coarser lane step keeps the notes in
  pattern.addBar(mel());
  await flush();
  expect(mel().len).toBe(16);
  await edit.commit([pattern.putLaneRate(mel(), guide.G.melodyCh!, 2)], 'test');
  await flush();
  expect(mel().notes.every(x => x.step + x.len <= 64)).toBe(true);
  // a loop as long as the whole pattern, then a coarser step: the loop is cut to the four bars
  await edit.commit([pattern.putLaneRate(mel(), guide.G.melodyCh!, 4)], 'test');
  await edit.commit([pattern.putChannelLoop(mel(), guide.G.melodyCh!, 64)], 'test');
  await edit.commit([pattern.putLaneRate(mel(), guide.G.melodyCh!, 2)], 'test');
  await flush();
  expect(mel().len).toBe(16);
  expect(mel().channelLoops?.[guide.G.melodyCh!] ?? 0).toBeLessThanOrEqual(32);
  // what the roll auditions is the snapped key
  expect(guide.guideKey(mel().id, 64)).not.toBe(64);
  expect(guide.guideKey(guide.G.pat!.drums, 64)).toBe(64);
  guide.closeGuide();
  expect(guide.guideKey(mel().id, 64)).toBe(64);
  expect(guide.melodyLimits()).toBeNull();
  await edit.commit([pattern.putNotes(mel(), [n(0, 64), n(70, 67)])], 'test');
  await flush();
  expect(mel().notes.map(x => [x.step, x.p])).toEqual([[0, 64], [70, 67]]);
});

it('closing the guide keeps the project', async () => {
  guide.openGuide();
  await guide.guideStart('trap');
  await flush();
  const pats = store.S.project.patterns.length;
  guide.closeGuide();
  expect(guide.G.open).toBe(false);
  expect(store.S.project.patterns.length).toBe(pats);
  expect(store.S.project.bpm).toBe(103);
});

it('leaving while the sounds load stops the start', async () => {
  guide.openGuide();
  const started = guide.guideStart('trap');
  guide.closeGuide();
  expect(await started).toBe(false);
  await flush();
  expect(guide.G.open).toBe(false);
  expect(guide.G.stage).toBeNull();
  expect(guide.G.pat).toBeNull();
});

it('keeps the active editor and the playlist brush on the same pattern between steps', async () => {
  guide.openGuide();
  await guide.guideStart('trap');
  const { U } = await import('./ui');
  for (const stage of ['melody', 'drums', 'arrange'] as const) {
    guide.goStage(stage);
    await flush();
    const id = stage === 'melody' ? guide.G.pat!.melody : guide.G.pat!.drums;
    expect(U.pat).toBe(id);
    expect(U.cur).toMatchObject({ kind: 'pat', ref: id });
  }
});
