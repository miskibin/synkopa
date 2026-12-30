import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Mock } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// The project-level guards: the unsaved-changes question (busy and cancel paths), Escape on the
// export dialog (abort an in-flight bounce, otherwise just close), and the autosave recovery copy.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: vi.fn(async () => 'discard'), confirmRecover: async () => 'later' }));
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
const sync = () => syncEngine(mock, store, edit);
/** The mocked Confirm module's `confirmUnsaved`, to script the user's answer per test. */
async function confirmMock(): Promise<Mock> {
  return (await import('../ui/Confirm')).confirmUnsaved as unknown as Mock;
}

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  A = await import('./actions');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
  const { confirmUnsaved } = await import('../ui/Confirm');
  (confirmUnsaved as unknown as Mock).mockClear();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

describe('guardUnsaved', () => {
  it('refuses while a project is opening, without asking', async () => {
    ui.setU('openingProject', true);
    expect(await A.guardUnsaved('closing the app')).toBe(false);
    expect(ui.U.readout).toContain('still opening');
    const { confirmUnsaved } = await import('../ui/Confirm');
    expect(confirmUnsaved).not.toHaveBeenCalled();
    ui.setU('openingProject', false);
  });

  it('cancel answers the question and stops there', async () => {
    await mock.applyOps([{ op: 'setBpm', bpm: 100 }]); // unsaved work: the question actually asks
    await sync();
    const m = await confirmMock();
    m.mockResolvedValueOnce('cancel');
    const open = vi.spyOn(mock, 'projectOpen');

    expect(await A.guardUnsaved('closing the app')).toBe(false);
    expect(open).not.toHaveBeenCalled();
  });

  it('asks again when an edit landed while Save was writing', async () => {
    await mock.applyOps([{ op: 'setBpm', bpm: 100 }]);
    await sync();
    const m = await confirmMock();
    m.mockResolvedValueOnce('save').mockResolvedValueOnce('cancel');
    const save = mock.projectSave.bind(mock);
    vi.spyOn(mock, 'projectSave').mockImplementationOnce(async (...a) => {
      const r = await save(...a);
      await mock.applyOps([{ op: 'setBpm', bpm: 101 }]);
      return r;
    });
    expect(await A.guardUnsaved('closing the app')).toBe(false);
    expect(m).toHaveBeenCalledTimes(2);
  });

  it('lands a running take before asking, so the question covers it', async () => {
    await mock.subscribeTelemetry(noop); // the mock records on its telemetry tick
    await mock.transportSet({ rec: true, countIn: false });
    await sync();
    await A.play(0);
    await new Promise(r => setTimeout(r, 500)); // a take needs a tenth of a second to land
    const m = await confirmMock();
    let playing = true, dirty = false;
    m.mockImplementationOnce(async () => { playing = (await mock.getState()).transport.playing; dirty = store.S.dirty; return 'cancel'; });
    expect(await A.closeWindowGuarded()).toBe(false);
    expect([playing, dirty]).toEqual([false, true]);
  });

  it('a take that cannot be written keeps the window open', async () => {
    await mock.transportSet({ rec: true });
    await sync();
    await A.play(0);
    vi.spyOn(mock, 'transportStop').mockRejectedValueOnce(new Error('disk full'));
    expect(await A.closeWindowGuarded()).toBe(false);
    expect(await confirmMock()).not.toHaveBeenCalled();
  });

  it('closing does not wait for an engine that never answers', async () => {
    void edit.enqueue(() => new Promise(() => {}));
    const m = await confirmMock();
    m.mockResolvedValueOnce('cancel').mockResolvedValueOnce('discard');
    expect(await A.closeWindowGuarded()).toBe(false);
    expect(m).toHaveBeenLastCalledWith(expect.any(String), true); // asked, although nothing is known to be unsaved
    expect(await A.closeWindowGuarded()).toBe(true);
  });

  it('nor for a take the engine never stops', async () => {
    await mock.transportSet({ rec: true });
    await sync();
    await A.play(0);
    vi.spyOn(mock, 'transportStop').mockImplementationOnce(() => new Promise(() => {}));
    const m = await confirmMock();
    m.mockResolvedValueOnce('cancel');
    expect(await A.closeWindowGuarded()).toBe(false);
    expect(m).toHaveBeenCalledTimes(1);
  }, 10_000);

  it.each(['open', 'template'])('%s lands a running take before asking too', async how => {
    await mock.subscribeTelemetry(noop);
    await mock.transportSet({ rec: true, countIn: false });
    await sync();
    await A.play(0);
    await new Promise(r => setTimeout(r, 500));
    const m = await confirmMock();
    let playing = true, dirty = false;
    m.mockImplementationOnce(async () => { playing = (await mock.getState()).transport.playing; dirty = store.S.dirty; return 'cancel'; });
    await (how === 'open' ? A.projectOpen('other.synkopa') : A.templateNew('Empty'));
    expect(m).toHaveBeenCalledTimes(1);
    expect([playing, dirty]).toEqual([false, true]);
  });

  it('a latched control that is still writing does not make New or Open busy', async () => {
    await mock.transportSet({ rec: true });
    await sync();
    await A.play(0);
    // the latch tail: its gesture ends a frame after the transport stops
    const latch = new edit.Gesture('latch');
    const tail = setInterval(() => { if (!ui.U.playing) { clearInterval(tail); latch.end(); } }, 5);
    const m = await confirmMock();
    m.mockImplementation(async () => 'cancel');
    await A.projectOpen('other.synkopa');
    expect(m).toHaveBeenCalledTimes(1);
    m.mockImplementation(async () => 'discard');
  });

  it('Ctrl+Z during the very first drag takes it back', async () => {
    edit.acceptReply(await mock.projectNew());
    expect(store.S.canUndo).toBe(false);
    const vol = store.S.project.tracks[0].vol, track = store.plain(store.S.project.tracks[0]);
    const g = new edit.Gesture('drag');
    g.update([{ op: 'putTrack', track: { ...track, vol: 0.2 } }]);
    await new Promise(r => setTimeout(r, 30));
    await A.undo();
    expect(store.S.project.tracks[0].vol).toBe(vol);
    g.end();
    await sync();
    expect((await mock.getState()).project.tracks[0].vol).toBe(vol);
  });

  it('lanes wait for Stop while a take runs, so it lands on the lane it was recorded on', async () => {
    const names = () => store.S.project.tracks.map(tr => tr.name);
    const before = names();
    await mock.transportSet({ rec: true });
    await sync();
    await A.play(0);
    A.insertTrack(0);
    A.moveTrackTo(0, 2);
    expect(names()).toEqual(before);
    A.addTrack(); // below the last one nothing moves
    expect(names().length).toBe(before.length + 1);
    await A.stop();
    await sync();
    A.insertTrack(0);
    expect(names().length).toBe(before.length + 2);
  });

  it('discard on a clean project goes ahead', async () => {
    expect(store.S.dirty).toBe(false);
    expect(await A.guardUnsaved('closing the app')).toBe(true);
  });
});

describe('cancelExportOrClose (Escape on the export dialog)', () => {
  it('with no dialog open it is a no-op', () => {
    expect(ui.U.exportOpen).toBe(false);
    const cancel = vi.spyOn(mock, 'exportCancel');
    A.cancelExportOrClose();
    expect(cancel).not.toHaveBeenCalled();
    expect(ui.U.exportOpen).toBe(false);
  });

  it('while a bounce is in flight it cancels it and closes the dialog', async () => {
    ui.setU({ exportOpen: true, exportBusy: true });
    const cancel = vi.spyOn(mock, 'exportCancel');

    A.cancelExportOrClose();

    expect(cancel).toHaveBeenCalled();
    expect(ui.U.exportOpen).toBe(false);
    expect(ui.U.exportBusy).toBe(false);
    expect(ui.U.readout).toBe('Export cancelled');
  });

  it('a closed-but-idle dialog just closes, without cancelling anything', () => {
    ui.setU({ exportOpen: true, exportBusy: false });
    const cancel = vi.spyOn(mock, 'exportCancel');
    A.cancelExportOrClose();
    expect(cancel).not.toHaveBeenCalled();
    expect(ui.U.exportOpen).toBe(false);
  });
});

describe('recoveryTick', () => {
  it('an edit made while a new project waits for a copy keeps the project', async () => {
    await A.projectNew();
    await sync();
    const write = mock.recoveryWrite.bind(mock);
    let finish = () => {};
    const slow = new Promise<void>(r => { finish = r; });
    vi.spyOn(mock, 'recoveryWrite').mockImplementationOnce(async () => { await slow; return write(); });
    const tick = A.recoveryTick();
    const open = vi.spyOn(mock, 'projectNew');
    open.mockClear();
    const next = A.projectNew();
    await new Promise(r => setTimeout(r, 60));
    expect(await edit.commit([{ op: 'setBpm', bpm: 97 }], 'Tempo')).toBe(true);
    finish();
    await tick;
    expect(await next).toBe(false);
    expect(open).not.toHaveBeenCalled();
    expect((await mock.getState()).project.bpm).toBe(97);
  });

  it('a slow recovery copy holds up no edit, and a new project waits for it', async () => {
    const write = mock.recoveryWrite.bind(mock);
    let finish = () => {};
    const slow = new Promise<void>(r => { finish = r; });
    vi.spyOn(mock, 'recoveryWrite').mockImplementationOnce(async () => { await slow; return write(); });
    const tick = A.recoveryTick();
    await edit.commit([{ op: 'setBpm', bpm: 93 }], 'Tempo'); // would wait for the copy in the old queue
    expect((await mock.getState()).project.bpm).toBe(93);

    const open = vi.spyOn(mock, 'projectNew');
    const next = A.projectNew();
    await new Promise(r => setTimeout(r, 60));
    expect(open).not.toHaveBeenCalled();
    finish();
    await tick;
    expect(await next).toBe(true);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it('enqueues a recovery write for a dirty project, which a later start would offer back', async () => {
    await mock.applyOps([{ op: 'setBpm', bpm: 90 }]); // unsaved: the snapshot has something to keep
    await sync();
    const write = vi.spyOn(mock, 'recoveryWrite');

    await A.recoveryTick();

    expect(write).toHaveBeenCalled();

    // the copy outlives the "crash": the next session lists it
    mock.simulateCrash();
    expect(await mock.recoveryList().then(l => l.length)).toBe(1);
    await sync();
  });
});
