import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// Commands on several tracks, inserts or channels: each lands in the engine as one undo step.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
let A: typeof import('./actions');
let B: typeof import('./bulk');
let P: typeof import('./pattern');
const sync = () => syncEngine(mock, store, edit);
const press = (id: number, keys: Partial<{ shiftKey: boolean; ctrlKey: boolean }> = {}) => B.pressTrack(id, { shiftKey: false, ctrlKey: false, metaKey: false, ...keys });
const music = () => { const { tracks, clips, inserts, channels, patterns } = store.plain(store.S.project); return JSON.stringify({ tracks, clips, inserts, channels, patterns }); };
/** Runs an edit, checks it, and that a single undo restores everything. */
const oneStep = async (run: () => void, check: () => void) => {
  const before = music();
  run(); await sync(); check();
  await A.undo(); await sync();
  expect(music()).toBe(before);
};

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
  mock = (await (await import('../api/backend')).getBackend()) as MockBackend;
  edit = await import('./edit'); store = await import('./store'); ui = await import('./ui');
  A = await import('./actions'); P = await import('./pattern'); B = await import('./bulk');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => vi.clearAllMocks());

describe('track selection', () => {
  it('takes a range with Shift, single tracks with Ctrl, and a plain press lets go', () => {
    const ids = store.S.project.tracks.map(t => t.id);
    expect(press(ids[1])).toBe(false);
    expect(ui.U.trackSel).toEqual([]);
    expect(press(ids[3], { shiftKey: true })).toBe(true);
    expect(B.selectedTracks()).toEqual([1, 2, 3]);
    press(ids[2], { ctrlKey: true });
    expect(B.selectedTracks()).toEqual([1, 3]);
    press(ids[0]);
    expect(B.selectedTracks()).toEqual([]);
  });
  it('follows the tracks when one is inserted above them or they move', async () => {
    const names = () => B.selectedTracks().map(i => store.S.project.tracks[i].name);
    const ids = store.S.project.tracks.map(t => t.id);
    press(ids[1], { ctrlKey: true }); press(ids[2], { ctrlKey: true });
    const was = names();
    A.insertTrack(0); await sync();
    expect(names()).toEqual(was);
    A.moveTrackTo(0, 4); await sync();
    expect(names()).toEqual(was);
  });
});

describe('bulk edits', () => {
  it('deletes tracks with their clips, but never every track', async () => {
    const n = store.S.project.tracks.length, gone = [0, 2].map(i => store.S.project.tracks[i].id);
    await oneStep(() => B.deleteTracks([0, 2]), () => {
      expect(store.S.project.tracks).toHaveLength(n - 2);
      expect(store.S.project.tracks.some(t => gone.includes(t.id))).toBe(false);
    });
    B.deleteTracks(store.S.project.tracks.map((_, i) => i)); await sync();
    expect(store.S.project.tracks).toHaveLength(n);
  });
  it('gives each track an insert of its own that plays on into the old one', async () => {
    // on an insert of their own already: nothing to do
    const own = [0, 1].map(i => store.S.project.tracks[i].insert);
    B.routeTracksOwn([0, 1]); await sync();
    expect([0, 1].map(i => store.S.project.tracks[i].insert)).toEqual(own);
    B.routeTracks([0, 1], 1); await sync();
    await oneStep(() => B.routeTracksOwn([0, 1]), () => {
      const now = [0, 1].map(i => store.S.project.inserts.find(m => m.id === store.S.project.tracks[i].insert)!);
      expect(now[0].id).not.toBe(now[1].id);
      now.forEach((m, i) => { expect(m.name).toBe(store.S.project.tracks[i].name); expect(m.sends).toEqual([{ to: 1, gain: 1 }]); });
    });
  });
  it('groups, colours and mutes tracks', async () => {
    const names = [1, 3].map(i => store.S.project.tracks[i].name);
    await oneStep(() => B.groupTracks([1, 3]), () => {
      const i = store.S.project.tracks.findIndex(t => t.name === names[0]);
      expect(store.S.project.tracks[i + 1]).toMatchObject({ name: names[1], grouped: true });
    });
    await oneStep(() => B.colorTracks([0, 1], ['#112233', '#445566']), () => expect(store.S.project.tracks.slice(0, 2).map(t => t.color)).toEqual(['#112233', '#445566']));
    await oneStep(() => B.muteTracks([0, 1], true), () => expect(store.S.project.tracks.slice(0, 2).every(t => t.muted)).toBe(true));
  });
  it('sends inserts into a new bus instead of the Master, and deletes several without the Master', async () => {
    const ids = store.S.project.inserts.filter(m => m.id !== 0 && m.master !== false).slice(0, 2).map(m => m.id);
    await oneStep(() => B.newBus(ids, 'Test bus'), () => {
      const bus = store.S.project.inserts.find(m => m.name === 'Test bus')!;
      for (const id of ids) expect(store.S.project.inserts.find(m => m.id === id)).toMatchObject({ master: false, sends: expect.arrayContaining([{ to: bus.id, gain: 1 }]) });
      expect(B.canBus([bus.id], ids[0])).toBe(false); // would loop
    });
    await oneStep(() => B.deleteInserts([0, ...ids]), () => {
      expect(store.S.project.inserts.some(m => ids.includes(m.id))).toBe(false);
      expect(store.S.project.inserts[0].id).toBe(0);
    });
  });
  it('routes, groups and deletes channels', async () => {
    const cs = P.channels().slice(0, 2), ids = cs.map(c => c.id);
    await oneStep(() => B.routeChannelsOwn(cs), () => {
      const now = P.channels().filter(c => ids.includes(c.id));
      expect(new Set(now.map(c => c.insert)).size).toBe(2);
      for (const c of now) expect(store.S.project.inserts.find(m => m.id === c.insert)?.name).toBe(c.name);
    });
    await oneStep(() => B.groupChannels(cs, 'Drums'), () => expect(P.channels().filter(c => c.group === 'Drums')).toHaveLength(2));
    await oneStep(() => B.deleteChannels(cs), () => expect(P.channels().some(c => ids.includes(c.id))).toBe(false));
  });
  it('keeps an Instrument track linked: routed with its channel, and left on its own insert', async () => {
    B.routeTracks([0, 1], 1); await sync(); // a shared insert, so there is something to split
    P.linkInstrument({ kind: 'musicbox' }, 7); await sync();
    const at = store.S.project.tracks.findIndex(t => t.instrumentChannel != null), lane = () => store.S.project.tracks[at];
    const c = () => P.chanById(lane().instrumentChannel!)!;
    expect(at).toBeGreaterThanOrEqual(0);
    const own = lane().insert, other = P.channels().find(x => x.id !== c().id)!;
    await oneStep(() => B.routeTracksOwn([0, at]), () => { expect(lane()).toMatchObject({ insert: own }); expect(c().insert).toBe(own); });
    await oneStep(() => B.routeChannelsOwn([other, c()]), () => { expect(lane()).toMatchObject({ insert: own }); expect(c().insert).toBe(own); });
    await oneStep(() => B.routeTracks([0, at], 3), () => { expect(lane().insert).toBe(3); expect(c().insert).toBe(3); });
  });
  it('blocks shared, occupied and Master destinations without breaking instrument links in either menu', async () => {
    for (const i of [6, 7]) { P.linkInstrument({ kind: 'musicbox' }, i); await sync(); }
    const lanes = [6, 7], cs = lanes.map(i => P.chanById(store.S.project.tracks[i].instrumentChannel!)!);
    expect(new Set(cs.map(c => c.insert)).size).toBe(2);
    const before = music();
    for (const [selection, to] of [[[6, 7], 3], [[6], 0], [[6], cs[1].insert!]] as const) {
      const channels = selection.map(i => cs[i - 6]);
      expect(B.trackRoutes(selection)(to)).toBe(false);
      expect(B.channelRoutes(channels)(to)).toBe(false);
      B.routeTracks(selection, to); await sync();
      B.routeChannels(channels, to); await sync();
      expect(music()).toBe(before);
    }
  });
  it('leaves a channel heard through two different inserts as it is', async () => {
    const p = store.S.project, pat = p.patterns.find(x => x.notes.some(n => P.chanById(n.ch)?.insert == null))!;
    const c = P.chanById(pat.notes.find(n => P.chanById(n.ch)?.insert == null)!.ch)!;
    const src = store.plain(p.clips.find(x => x.kind === 'pat' && x.ref === pat.id)!), lane = p.tracks.findIndex(x => x.insert !== p.tracks[src.track].insert);
    edit.commit([{ op: 'putClips', clips: [{ ...src, id: 99001, track: lane, start: 200 }] }], 'test'); await sync();
    B.routeChannelsOwn([c]); await sync();
    expect(P.chanById(c.id)!.insert ?? null).toBeNull();
  });
  it('forgets the selected tracks on undo: the lanes move back, the slots do not', async () => {
    const ids = store.S.project.tracks.map(t => t.id);
    press(ids[1], { ctrlKey: true }); press(ids[3], { ctrlKey: true });
    B.groupTracks(B.selectedTracks()); await sync();
    expect(B.selectedTracks()).toEqual([1, 2]);
    await A.undo(); await sync();
    expect(B.selectedTracks()).toEqual([]);
  });
  it('selects a range of strips from the current one', () => {
    const ids = store.mixerInserts().map(m => m.id);
    A.selectInsert(ids[1]); A.selectInsertRange(ids[3]);
    expect([...A.selectedInserts()].sort((a, b) => a - b)).toEqual(ids.slice(1, 4).sort((a, b) => a - b));
  });
});
