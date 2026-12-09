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

it('a genre opens an empty one-bar beat with its kit, tempo, key and loop', async () => {
  guide.openGuide();
  expect(await guide.guideStart('house')).toBe(true);
  await flush();
  const p = store.S.project;
  expect(guide.G.stage).toBe('drums');
  expect(p.bpm).toBe(124);
  expect(p.loop).toEqual({ a: 0, b: 16 });
  const drums = p.patterns.find(x => x.id === guide.G.pat!.drums)!;
  expect(drums.len).toBe(4);
  expect(drums.notes.length).toBe(0);
  expect(p.patterns.filter(x => guide.G.pat && Object.values(guide.G.pat).includes(x.id)).every(x => x.notes.length === 0)).toBe(true);
  expect(undone('drums')).toEqual(['Kick', 'Clap', 'Hat', 'listen']);
});

it('drum tasks tick off from the notes themselves; the hint follows the current row', async () => {
  guide.openGuide();
  await guide.guideStart('house');
  await flush();
  const kick = guide.G.kit.Kick!;
  expect(guide.rackHints(guide.G.pat!.drums)?.get(kick)).toEqual([0, 4, 8, 12]);
  const pt = store.S.project.patterns.find(x => x.id === guide.G.pat!.drums)!;
  const hit = (step: number) => ({ ch: kick, step, len: 1, v: 0.8, trig: true, pan: 0, fine: 0, slide: false, muted: false });
  await edit.commit([{ op: 'putPattern', pattern: { ...store.plain(pt), notes: [hit(0), hit(4)] } }], 'test');
  await flush();
  expect(guide.rackHints(guide.G.pat!.drums)?.get(kick)).toEqual([8, 12]); // only what is left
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
  expect(notesOf(guide.G.pat!.bass)).toBeGreaterThan(0);
  expect(undone('melody')).toEqual(['notes', 'pitches', 'listen']);
  guide.guideHeard(); // playing before there is a melody hears nothing of it
  expect(undone('melody')).toEqual(['notes', 'pitches', 'listen']);
  await guide.guideFill('melody');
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

it('closing the guide keeps the project', async () => {
  guide.openGuide();
  await guide.guideStart('trap');
  await flush();
  const pats = store.S.project.patterns.length;
  guide.closeGuide();
  expect(guide.G.open).toBe(false);
  expect(store.S.project.patterns.length).toBe(pats);
  expect(store.S.project.bpm).toBe(140);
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
