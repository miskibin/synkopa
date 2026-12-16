import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { MockBackend } from './mock';

// The history listing and the jump, mock side. The expectations mirror the engine's
// tests/undo_history.rs case for case — same labels, same order, same index meaning, same
// truncation, same error text — so the browser cannot read the two backends differently.
beforeAll(() => {
  vi.stubGlobal('window', {});
  const noop = () => {};
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
});

let mock: MockBackend;
afterEach(() => mock.dispose());

const setVol = (backend: MockBackend, vol: number, label?: string) =>
  backend.getState().then(({ project }) => backend.applyOps([{ op: 'putTrack', track: { ...project.tracks[0], vol } }], { label }));

const rows = async (backend: MockBackend) => {
  const h = await backend.undoHistory();
  return {
    undo: h.undo.map(s => [s.index, s.label] as const),
    redo: h.redo.map(s => [s.index, s.label] as const),
  };
};

describe('undo history (mock)', () => {
  it('lists labels only, oldest first, the redo tail nearest first', async () => {
    mock = new MockBackend();
    expect(await rows(mock)).toEqual({ undo: [], redo: [] });
    await setVol(mock, 0.3, 'First edit');
    await setVol(mock, 0.4, 'Second edit');
    await setVol(mock, 0.5); // a script ran without --label: the row keeps no name
    expect(await rows(mock)).toEqual({
      undo: [[0, 'First edit'], [1, 'Second edit'], [2, null]],
      redo: [],
    });
    await mock.undo();
    expect(await rows(mock)).toEqual({
      undo: [[0, 'First edit'], [1, 'Second edit']],
      redo: [[3, null]],
    });
  });

  it('timeTravelTo lands where repeating undo/redo would, one state event per jump', async () => {
    mock = new MockBackend();
    const start = (await mock.getState()).project.tracks[0].vol;
    await setVol(mock, 0.3, 'First edit');
    await setVol(mock, 0.4, 'Second edit');
    await setVol(mock, 0.5, 'Third edit');
    const revTop = (await mock.getState()).revision;
    const seen: number[] = [];
    await mock.on('state', dto => seen.push((dto as { revision: number }).revision));

    await mock.timeTravelTo(0);
    await new Promise(r => setTimeout(r, 0)); // the mock emits its state event on a timer
    expect((await mock.getState()).project.tracks[0].vol).toBe(start);
    expect((await mock.getState()).revision).toBe(revTop + 3);
    expect(seen).toEqual([revTop + 3]);
    expect(await rows(mock)).toEqual({
      undo: [],
      redo: [[1, 'First edit'], [2, 'Second edit'], [3, 'Third edit']],
    });

    await mock.timeTravelTo(3);
    await new Promise(r => setTimeout(r, 0));
    expect((await mock.getState()).project.tracks[0].vol).toBe(0.5);
    expect(await rows(mock)).toEqual({ undo: [[0, 'First edit'], [1, 'Second edit'], [2, 'Third edit']], redo: [] });

    await mock.timeTravelTo(1);
    await new Promise(r => setTimeout(r, 0));
    expect((await mock.getState()).project.tracks[0].vol).toBe(0.3);
    expect(await rows(mock)).toEqual({
      undo: [[0, 'First edit']],
      redo: [[2, 'Second edit'], [3, 'Third edit']],
    });

    const rev = (await mock.getState()).revision;
    const before = seen.length;
    await mock.timeTravelTo(1); // the now is not a hop
    await new Promise(r => setTimeout(r, 0));
    expect((await mock.getState()).revision).toBe(rev);
    expect(seen.length).toBe(before);
  });

  it('a new edit after a jump back truncates the redo tail', async () => {
    mock = new MockBackend();
    for (const [v, label] of [[0.3, 'First'], [0.4, 'Second'], [0.5, 'Third'], [0.6, 'Fourth'], [0.7, 'Fifth']] as const) {
      await setVol(mock, v, label);
    }
    await mock.timeTravelTo(2);
    let h = await rows(mock);
    expect([h.undo.length, h.redo.length]).toEqual([2, 3]);
    await setVol(mock, 0.9, 'After jump');
    h = await rows(mock);
    expect(h.redo).toEqual([]);
    expect(h.undo.map(s => s[1])).toEqual(['First', 'Second', 'After jump']);
    expect((await mock.getState()).project.tracks[0].vol).toBe(0.9);
  });

  it('an out-of-range index rejects with the engine message', async () => {
    mock = new MockBackend();
    await expect(mock.timeTravelTo(1)).rejects.toThrow('no undo step at index 1: history holds 0 undo and 0 redo steps (indices 0..=0)');
    await setVol(mock, 0.3, 'First edit');
    await expect(mock.timeTravelTo(2)).rejects.toThrow('no undo step at index 2: history holds 1 undo and 0 redo steps (indices 0..=1)');
  });

  it('rows carry the step id, and a jump takes it back like the engine expect binding', async () => {
    mock = new MockBackend();
    await setVol(mock, 0.3, 'First edit');
    await setVol(mock, 0.4, 'Second edit');
    const h = await mock.undoHistory();
    const [id0, id1] = [h.undo[0].id, h.undo[1].id];
    expect(id0).not.toBe(id1);

    // a listed row still jumps after the jump itself moved the stacks (the listing is fresh)
    await mock.timeTravelTo(h.undo[1].index, id1);
    await new Promise(r => setTimeout(r, 0));
    expect((await mock.getState()).project.tracks[0].vol).toBe(0.3);
    await mock.timeTravelTo(0);
    await new Promise(r => setTimeout(r, 0));
    const redo = await mock.undoHistory();
    expect(redo.redo.map(s => s.id)).toEqual([id0, id1]); // ids travel with their steps
    await mock.timeTravelTo(redo.redo[0].index, redo.redo[0].id);
    await new Promise(r => setTimeout(r, 0));
    expect((await mock.getState()).project.tracks[0].vol).toBe(0.3);

    // a stale pair (an id under an index that names another step now) is refused, nothing moves
    const rev = (await mock.getState()).revision;
    await expect(mock.timeTravelTo(h.undo[0].index, id1)).rejects.toThrow('the history moved since it was listed; refresh the undo history');
    expect((await mock.getState()).revision).toBe(rev);
  });

  it('a moving jump drops the live gesture: endGesture pushes no spurious step', async () => {
    mock = new MockBackend();
    await setVol(mock, 0.3, 'First edit');
    await setVol(mock, 0.4, 'Second edit');
    await mock.beginGesture('Fader drag');
    const s = (await mock.getState()).project;
    await mock.applyOps([{ op: 'putTrack', track: { ...s.tracks[0], vol: 0.9 } }], { transient: true });
    await mock.timeTravelTo(0); // engine.rs time_travel: a jump, like a single undo, drops the gesture
    await new Promise(r => setTimeout(r, 0));
    expect(await rows(mock)).toEqual({ undo: [], redo: [[1, 'First edit'], [2, 'Second edit']] });
    await mock.endGesture();
    await new Promise(r => setTimeout(r, 0));
    expect(await rows(mock)).toEqual({ undo: [], redo: [[1, 'First edit'], [2, 'Second edit']] }); // no spurious step
  });
});
