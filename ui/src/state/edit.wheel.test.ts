import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// Wheel bursts (edit.ts wheelEdit): steps inside the quiet window ride one gesture — the engine
// sees one begin, transient frames, one end, i.e. one undo step — and the quiet closes it by
// itself. undo() closes an open gesture before it undoes (endWheelGestures), so a burst is
// undoable even before its quiet has passed.
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let edit: typeof import('./edit');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});

const volOp = (v: number) => {
  const ins = store.S.project.inserts[0];
  return [{ op: 'putInsert', insert: { ...store.plain(ins), vol: v } }] as never;
};
const settle = (ms = 30) => new Promise(r => setTimeout(r, ms));

describe('wheel bursts', () => {
  it('a burst rides one gesture — one begin, one end after the quiet — and undo closes an open one', async () => {
    const begin = vi.spyOn(mock, 'beginGesture');
    const apply = vi.spyOn(mock, 'applyOps');
    const end = vi.spyOn(mock, 'endGesture');

    edit.wheelEdit('k1', 'mixer send', volOp(0.5));
    await settle(); // the first frame flush lands
    edit.wheelEdit('k1', 'mixer send', volOp(0.6));
    edit.wheelEdit('k1', 'mixer send', volOp(0.7));
    expect(begin).toHaveBeenCalledTimes(1); // three steps, one gesture

    await settle(560); // past the 450 ms quiet: the gesture closes itself
    // the quiet's end() flushes the rest through the serial queue and every mock call waits its
    // own timer, so a sleep alone cannot know when the closure finished — wait for the spy (the
    // endGesture is enqueued behind the final ops, so seeing it proves they went out), then
    // drain the queue before judging anything
    await vi.waitFor(() => expect(end).toHaveBeenCalledTimes(1));
    await sync();
    expect(begin).toHaveBeenCalledTimes(1); // and it stayed one gesture throughout
    expect(apply.mock.calls.length).toBeGreaterThan(0);
    expect(apply.mock.calls.every(([, o]) => (o as { transient: boolean }).transient)).toBe(true);

    // a burst the quiet never gets to close: undo's endWheelGestures closes it on the spot
    const ends = end.mock.calls.length;
    edit.wheelEdit('k1', 'mixer send', volOp(0.8));
    edit.endWheelGestures();
    await sync(); // the close rides the queue (final ops, then endGesture): wait for it, not a sleep
    expect(end.mock.calls.length).toBe(ends + 1);
  });

  it('gestureDepth opens with a gesture and closes after it ends (the score read gates on it)', async () => {
    const g = new edit.Gesture('depth');
    expect(edit.gestureDepth()).toBe(1); // open: the notation read skips its per-frame versions
    g.end();
    await vi.waitFor(() => expect(edit.gestureDepth()).toBe(0));
    await sync();
    expect(edit.gestureDepth()).toBe(0);
  });
});
