import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { libPath } from '../lib/factory';
import { syncEngine } from '../test/engine';

// The chords section of the tempo / key dialog: the model's status and its one download, and
// "Send to piano roll" (the chords become a pattern, the Piano roll opens over the dialog).
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop, querySelector: () => null, activeElement: null };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
let C: typeof import('./chords');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  C = await import('./chords');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

describe('the chord model', () => {
  it('refresh fills the model status from the engine', async () => {
    expect(C.CHORDS.model).toBeNull();
    C.refreshChordModel();
    await new Promise(r => setTimeout(r, 5));
    expect(C.CHORDS.model).toMatchObject({ id: 'chordmini', installed: false });
  });

  it('a second install while one runs does nothing (one download at a time)', async () => {
    let release!: (s: import('../api/types').ChordModelStatus) => void;
    vi.spyOn(mock, 'chordsModelInstall').mockImplementation(() => new Promise(r => { release = r; }));
    const first = C.installChordModel();
    await new Promise(r => setTimeout(r, 5));
    expect(C.CHORDS.download).toBe(0);
    expect(await C.installChordModel(), 'the second call is refused while the first runs').toBe(false);

    release({ id: 'chordmini', installed: true, name: '', bytes: 1, licenseNote: '', licenseUrl: '', path: '' });
    expect(await first, 'the first call finishes the install').toBe(true);
    expect(C.CHORDS.model).toMatchObject({ installed: true });
    expect(C.CHORDS.download, 'the progress bar is cleared').toBeNull();
  });

  it('a failed download sets the error, clears the bar and resolves false', async () => {
    mock.stemsOffline = true;
    expect(await C.installChordModel()).toBe(false);
    expect(C.CHORDS.error).toContain('offline');
    expect(C.CHORDS.download).toBeNull();
    expect(C.CHORDS.model, 'the model status stays unset after a failure').toBeNull();
  });
});

describe('sendChordsToRoll', () => {
  async function audioClip(): Promise<number> {
    const take = await mock.importAudio({ paths: [libPath('triangle.flac')], track: 0, beat: 0 });
    store.replaceState(await mock.getState());
    return store.S.project.clips.find(c => c.kind === 'audio' && c.ref === take.sourceIds[0])!.id;
  }

  it('makes a pattern from the clip\u2019s chords, opens the Piano roll and closes the dialog', async () => {
    (mock as unknown as { chordModel: boolean }).chordModel = true; // the model is installed
    const clipId = await audioClip();
    ui.setU('musicWin', { clipId });
    const patterns = store.S.project.patterns.length;

    expect(await C.sendChordsToRoll({ clipId, from: 0, to: 32, detail: 'full', channel: null })).toBe(true);

    expect(store.S.project.patterns.length, 'a new pattern with the chords').toBeGreaterThan(patterns);
    expect(ui.U.musicWin, 'the dialog is gone').toBeNull();
    expect(ui.U.rollWin, 'the Piano roll shows the pattern').toBeTruthy();
    expect(ui.U.readout).toContain('chord');
  });

  it('with nothing to send it says why and resolves false', async () => {
    expect(await C.sendChordsToRoll({ clipId: 999999, from: 0, to: 8, detail: 'full', channel: null })).toBe(false);
    expect(ui.U.readout).toContain('no such clip');
  });
});
