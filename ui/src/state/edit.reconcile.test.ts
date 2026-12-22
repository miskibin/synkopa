import { beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// After the UI's own edit, the full reconcile of its state waits for an idle moment. A newer
// state that lands meanwhile from outside the UI (CLI, an agent, another window) is installed at
// once, and the late reconcile must not roll the view back to the older state.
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

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await syncEngine(mock, store, edit);
});

const volOp = (v: number) => {
  const ins = store.S.project.inserts[0];
  return [{ op: 'putInsert', insert: { ...store.plain(ins), vol: v } }] as never;
};

it('an outside change right after an own edit survives the idle reconcile', async () => {
  await edit.commit(volOp(0.5), 'own');
  await mock.applyOps(volOp(0.25)); // not through the UI: only its state event reaches the view
  await new Promise(r => setTimeout(r, 30));
  expect(store.S.project.inserts[0].vol).toBe(0.25);
  await new Promise(r => setTimeout(r, 400)); // past the idle reconcile of the own edit
  expect(store.S.project.inserts[0].vol).toBe(0.25);
});

it('undo takes back an edit made a moment ago, before the engine has answered', async () => {
  const { undo } = await import('./actions');
  const before = store.S.project.inserts[0].vol;
  expect(store.S.canUndo).toBe(false);
  void edit.commit(volOp(0.5), 'own');
  expect(edit.editsPending()).toBe(true);
  await undo();
  expect(store.S.project.inserts[0].vol).toBe(before);
  expect((await mock.getState()).project.inserts[0].vol).toBe(before);
  expect(edit.editsPending()).toBe(false);
});
