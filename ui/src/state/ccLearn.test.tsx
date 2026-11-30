// @vitest-environment jsdom
// MIDI learn (FL Studio's "Link to controller"): the parameter menu arms a target, the next
// controller move binds with the pickup anchor behind it, a reserved CC keeps the arm and
// explains itself, Esc cancels, re-learning a CC moves the binding, and the menu can find
// and remove the map.
import { cleanup } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { t } from '../lib/i18n';
import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let learn: typeof import('./ccLearn');
let armSpy: ReturnType<typeof vi.spyOn>;

/** The mock's events ride setTimeout(0): a microtask flush (settle) is not enough — wait one
 *  real timer tick so the 'midi-cc' emit and the commit's backend round trip have landed. */
const tick = async () => { await new Promise(r => setTimeout(r, 10)); settle(); };

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('./store');
  ui = await import('./ui');
  learn = await import('./ccLearn');
  // each case starts from the sketch on both sides: an earlier case's binding lives on in the
  // mock's project and in the store, and would leak into the next case's maps
  await mock.applyOps([{ op: 'setCcMaps', maps: [] }]);
  store.replaceState(await mock.getState());
  await settle();
  // the spy exists before the subscription: armMidiCc is the contract to observe
  armSpy = vi.spyOn(mock, 'armMidiCc');
  await learn.startCcLearn();
  await settle();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('MIDI learn', () => {
  it('binds the next controller move, arms the pickup anchor, and says so', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    expect(learn.ccLearning()).toEqual({ target: { kind: 'insertVol', id: 1 }, label: 'Drums volume' });
    mock.sendMidiCc(7, 100);
    await tick();
    // the binding lands in the project (id is whatever the allocator gave)
    expect(store.S.project.ccMaps).toEqual([
      { id: expect.any(Number), cc: 7, target: { kind: 'insertVol', id: 1 }, min: 0, max: 1, enabled: true },
    ]);
    // the pickup anchor went to the backend before the commit: the Drums insert's fader
    // position is the envelope domain's normalized value (unity sits at 0.7937, the 0.5
    // fallback would be a jump)
    expect(armSpy).toHaveBeenCalledTimes(1);
    const [cc, anchor] = armSpy.mock.calls[0] as [number, number];
    expect(cc).toBe(7);
    expect(anchor).toBe(0.7937);
    expect(learn.ccLearning()).toBeNull();
    // the toast lands after the commit's backend round trip (finish awaits the settled queue):
    // one more macrotask than the binding itself needed
    await tick();
    expect(ui.U.readout).toBe(t('a.au.ccLearned', { label: 'Drums volume', cc: 7 }));
  });

  it('a reserved CC keeps the arm and explains itself', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(64, 100); // the sustain pedal keeps its fixed meaning
    await tick();
    expect(store.S.project.ccMaps ?? []).toEqual([]);
    expect(learn.ccLearning()).not.toBeNull();
    expect(armSpy).not.toHaveBeenCalled();
    expect(ui.U.readout).toBe(t('a.au.ccReserved', { cc: 64 }));
    // the arm survives the refusal: the next free controller still binds
    mock.sendMidiCc(11, 90);
    await tick();
    expect((store.S.project.ccMaps ?? []).map(m => m.cc)).toEqual([11]);
    expect(learn.ccLearning()).toBeNull();
  });

  it('cancel (the Esc key chain) disarms, and re-learning the same CC moves the binding', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    learn.cancelCcLearn();
    await settle();
    expect(learn.ccLearning()).toBeNull();
    mock.sendMidiCc(7, 100);
    await tick();
    expect(store.S.project.ccMaps ?? []).toEqual([]);
    // re-learning the same CC moves the binding to the new target (one map per CC)
    learn.armCcLearn({ kind: 'insertPan', id: 1 }, 'Drums pan');
    mock.sendMidiCc(7, 100);
    await tick();
    const maps = store.S.project.ccMaps ?? [];
    expect(maps.map(m => m.cc)).toEqual([7]);
    expect(maps[0]?.target).toEqual({ kind: 'insertPan', id: 1 });
  });

  it('a second binding lands while one exists (store proxies must not reach the op)', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    expect(store.S.project.ccMaps).toHaveLength(1);
    // the second learn reads the first binding out of the store: its maps must arrive as
    // plain objects (a store proxy cannot be cloned into the op or across the backend)
    learn.armCcLearn({ kind: 'insertPan', id: 1 }, 'Drums pan');
    mock.sendMidiCc(11, 90);
    await tick();
    const maps = store.S.project.ccMaps ?? [];
    expect(maps.map(m => m.cc)).toEqual([7, 11]);
    expect(maps[1]?.target).toEqual({ kind: 'insertPan', id: 1 });
    // and removing one link while the other remains works the same way
    learn.removeCcMap({ kind: 'insertVol', id: 1 }, 'Drums volume');
    await settle();
    expect((store.S.project.ccMaps ?? []).map(m => m.cc)).toEqual([11]);
  });

  it('a project change disarms the learn and re-arms the restored bindings\' anchors', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    expect(learn.ccLearning()).toBeNull();
    learn.armCcLearn({ kind: 'insertPan', id: 1 }, 'Drums pan');
    expect(learn.ccLearning()).not.toBeNull();
    armSpy.mockClear();
    // the new project lands: the armed learn belonged to the old one
    learn.afterProjectChange();
    await settle();
    expect(learn.ccLearning()).toBeNull();
    // and the project's own bindings got their pickup anchors back — at the parameter's
    // true position (the Drums fader's 0.7937), not the 0.5 a stateless binding guesses
    expect(armSpy.mock.calls.map((c: unknown[]) => c[0])).toEqual([7]);
    expect(armSpy.mock.calls[0]?.[1]).toBe(0.7937);
  });

  it('a queued learn dies with the project it was built for (a load landing mid-queue)', async () => {
    const A = await import('./edit');
    ui.setU('readout', ''); // an earlier case's toast must not vouch for this one
    const applySpy = vi.spyOn(mock, 'applyOps');
    let release!: (v: { revision: number }) => void;
    // the first backend call holds the edit queue, like a projectOpen in flight would
    applySpy.mockImplementationOnce(() => new Promise(r => { release = r; }));
    void A.commit([{ op: 'setBpm', bpm: 150 }], 'held');
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    expect(store.S.project.ccMaps).toHaveLength(1); // applied optimistically
    // the load's state event lands while the learn sits queued behind it: the project it
    // was built for is gone (its revision moved), and the optimistic copy went with it
    // a revision the shared mock could never have reached on its own: the load moved the
    // project far past the one the learn was built for
    store.replaceState({ ...(await mock.getState()), revision: 999_999 });
    await settle();
    expect(store.S.project.ccMaps ?? []).toEqual([]);
    release({ revision: 2 }); // the queue proceeds: the learn's guard now refuses
    await tick();
    await settle();
    expect((await mock.getState()).project.ccMaps ?? []).toEqual([]);
    expect(learn.ccLearning()).toBeNull();
    expect(ui.U.readout).not.toContain('←');
  });

  it('a refused edit never says it learned', async () => {
    vi.spyOn(mock, 'applyOps').mockRejectedValueOnce(new Error('backend refused'));
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(11, 90);
    await tick();
    await settle();
    expect(store.S.project.ccMaps ?? []).toEqual([]);
    expect(ui.U.readout).not.toContain('←');
  });

  it('a refused re-learn of a linked parameter keeps the old binding and stays quiet', async () => {
    // link cc7 → Drums volume for real, then refuse a re-learn of the same parameter:
    // the recovery restores the OLD binding, which must not read as success
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    expect((store.S.project.ccMaps ?? []).map(m => m.cc)).toEqual([7]);
    const originalId = store.S.project.ccMaps?.[0]?.id;
    ui.setU('readout', '');
    vi.spyOn(mock, 'applyOps').mockRejectedValueOnce(new Error('backend refused'));
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    await settle();
    // the recovery restored the old binding, but the new edit was refused: no toast.
    // The ID proves it is the ORIGINAL binding (a fresh learn would carry a new id).
    expect(ui.U.readout).not.toContain('←');
    expect((store.S.project.ccMaps ?? []).map(m => m.cc)).toEqual([7]);
    expect(store.S.project.ccMaps?.[0]?.id).toBe(originalId);
  });

  it('a failed recovery after a refusal also stays quiet', async () => {
    ui.setU('readout', '');
    const applySpy = vi.spyOn(mock, 'applyOps').mockRejectedValueOnce(new Error('backend refused'));
    const stateSpy = vi.spyOn(mock, 'getState').mockRejectedValueOnce(new Error('recovery read failed'));
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(12, 90);
    await tick();
    await settle();
    // the test only means something if both rejection paths were really reached
    expect(applySpy).toHaveBeenCalled();
    expect(stateSpy).toHaveBeenCalled();
    expect(ui.U.readout).not.toContain('←');
  });

  it('a plugin binding parks before its anchor is fetched', async () => {
    ui.setU('readout', '');
    const parkSpy = vi.spyOn(mock, 'parkMidiCc');
    // a plugin target has no project value: the load path parks the binding (no step may
    // engage against a guessed anchor) and only arms once the plugin's value arrives
    store.replaceState({
      ...(await mock.getState()),
      project: { ...(await mock.getState()).project, ccMaps: [{ id: 41, cc: 9, target: { kind: 'plugin', fxId: 903, paramId: 7 }, min: 0, max: 1, enabled: true }] },
    });
    learn.afterProjectChange();
    await settle();
    await tick();
    expect(parkSpy).toHaveBeenCalledWith(9);
  });

  it('the menu finds the map, and its remove item clears it', async () => {
    learn.armCcLearn({ kind: 'insertVol', id: 1 }, 'Drums volume');
    mock.sendMidiCc(7, 100);
    await tick();
    expect(learn.ccMapOf({ kind: 'insertVol', id: 1 })?.cc).toBe(7);
    learn.removeCcMap({ kind: 'insertVol', id: 1 }, 'Drums volume');
    await settle();
    expect(store.S.project.ccMaps ?? []).toEqual([]);
    expect(learn.ccMapOf({ kind: 'insertVol', id: 1 })).toBeUndefined();
  });
});
