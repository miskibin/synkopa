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
    expect(grand.score.events.filter(e => !e.rest)).toHaveLength(9);
    expect(new Set(grand.score.events.filter(e => !e.rest).map(e => e.staff))).toEqual(new Set([1, 2]));
    expect(grand.score.timeNum).toBe(4);
    expect(grand.score.divisions).toBe(48);
    const treble = await mock.staffView({ pattern: pid, ch, layout: 'treble' });
    expect(treble.score.events.every(e => e.staff === 1)).toBe(true);
    expect(treble.score.events.filter(e => !e.rest)).toHaveLength(9);
    const bass = await mock.staffView({ pattern: pid, ch, layout: 'bass' });
    expect(bass.score.events.every(e => e.staff === 2)).toBe(true);
  });

  it('a read is not an edit: the project and its revision stay put', async () => {
    const r = await mock.musicxmlImport({ path: FILE, parts: [0] });
    await sync();
    const before = store.S.project, rev = store.S.revision;
    await mock.staffView({ pattern: r.patternId, ch: r.channelIds[0] });
    await sync(); // pull the backend's own state in: a read that had touched it would show here
    expect(store.S.revision).toBe(rev);
    expect(store.S.project).toEqual(before);
  });

  it('errors name what is missing', async () => {
    const r = await mock.musicxmlImport({ path: FILE, parts: [0] });
    await expect(mock.staffView({ pattern: r.patternId, ch: r.channelIds[0], layout: 'alto' as 'grand' })).rejects.toThrow('unknown layout');
    await expect(mock.staffView({ pattern: 999_999 as never, ch: r.channelIds[0] })).rejects.toThrow('no pattern 999999');
    await expect(mock.staffView({ pattern: r.patternId, ch: 12345 as never })).rejects.toThrow('no channel 12345');
  });
});
