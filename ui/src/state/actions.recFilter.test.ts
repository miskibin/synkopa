import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// The recording filter (FL's right-click on Record): what a recording captures. One input kind
// always stays on unless automation captures instead; the choice lives in localStorage and is
// handed to the engine again at start-up.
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
const sync = () => syncEngine(mock, store, edit);

let saved: Record<string, string>;
beforeEach(async () => {
  vi.resetModules();
  saved = {};
  vi.stubGlobal('localStorage', { getItem: (k: string) => saved[k] ?? null, setItem: (k: string, v: string) => { saved[k] = v; }, removeItem: (k: string) => { delete saved[k]; } });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  A = await import('./actions');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

/** The transport flags the filter is about, set the way the engine's reply would. */
function setTr(patch: Partial<typeof store.S.transport>) {
  store.setS('transport', { ...store.S.transport, ...patch });
}

describe('the recording filter refuses to leave nothing capturing', () => {
  it('refuses to untick the last input kind and says so', async () => {
    setTr({ recAudio: true, recNotes: false, recAutomation: false });
    const set = vi.spyOn(mock, 'transportSet');

    await A.setRecFilter('audio', false);

    expect(ui.U.readout).toBe('Record must capture something: tick the other kind first');
    expect(set).not.toHaveBeenCalled();
    expect(store.S.transport.recAudio).toBe(true);
  });

  it('refuses to untick automation when both input kinds are already off', async () => {
    setTr({ recAudio: false, recNotes: true, recAutomation: true });
    await A.setRecFilter('notes', false); // automation still captures: allowed
    setTr({ recAudio: false, recNotes: false, recAutomation: true });
    const set = vi.spyOn(mock, 'transportSet');

    await A.setRecAutomation(false);

    expect(set).not.toHaveBeenCalled();
    expect(store.S.transport.recAutomation).toBe(true);
  });
});

describe('a filter change is kept on this computer', () => {
  it('ticking and unticking a kind persists the whole filter to localStorage', async () => {
    await A.setRecFilter('audio', false); // notes stay on: allowed
    expect(JSON.parse(saved['wave.recFilter'])).toMatchObject({ audio: false, notes: true });

    await A.setRecFilter('audio', true);
    expect(JSON.parse(saved['wave.recFilter'])).toMatchObject({ audio: true, notes: true });
    expect(store.S.transport.recAudio).toBe(true);
  });

  it('quantize persists and the readout names the choice', async () => {
    await A.setRecQuantize(1);
    expect(JSON.parse(saved['wave.recFilter'])).toMatchObject({ quantize: 1 });
    expect(store.S.transport.recQuantize).toBe(1);
    expect(ui.U.readout).toContain('1/4');
  });
});

describe('restoreRecFilter at start-up', () => {
  it('with nothing stored it leaves the engine alone', async () => {
    const set = vi.spyOn(mock, 'transportSet');
    await A.restoreRecFilter();
    await sync();
    expect(set).not.toHaveBeenCalled();
  });

  it('restores the filter this computer chose last', async () => {
    saved['wave.recFilter'] = JSON.stringify({ audio: false, notes: true, quantize: 0.25, automation: true, latch: true });
    const set = vi.spyOn(mock, 'transportSet');
    await A.restoreRecFilter();
    await sync();
    expect(set).toHaveBeenCalled();
    expect(store.S.transport).toMatchObject({ recAudio: false, recNotes: true, recQuantize: 0.25, recAutomation: true, recAutoLatch: true });
  });

  it('unreadable storage does not crash and touches nothing', async () => {
    saved['wave.recFilter'] = '{not json';
    const set = vi.spyOn(mock, 'transportSet');
    await expect(A.restoreRecFilter()).resolves.toBeUndefined();
    expect(set).not.toHaveBeenCalled();
  });

  it('a stored filter equal to the current one sends nothing', async () => {
    const cur = store.S.transport;
    saved['wave.recFilter'] = JSON.stringify({ audio: cur.recAudio, notes: cur.recNotes, quantize: cur.recQuantize, automation: cur.recAutomation, latch: cur.recAutoLatch });
    const set = vi.spyOn(mock, 'transportSet');
    await A.restoreRecFilter();
    expect(set).not.toHaveBeenCalled();
  });
});

describe('recFilterName describes what Record captures', () => {
  it('names the combinations and the automation suffix', () => {
    setTr({ recAudio: true, recNotes: true, recAutomation: false });
    expect(A.recFilterName()).toBe('audio and notes');
    setTr({ recAudio: true, recNotes: false });
    expect(A.recFilterName()).toBe('audio');
    setTr({ recAudio: false, recNotes: true });
    expect(A.recFilterName()).toBe('notes');
    setTr({ recAudio: false, recNotes: false });
    expect(A.recFilterName()).toBe('no input');
    setTr({ recAudio: true, recNotes: true, recAutomation: true });
    expect(A.recFilterName()).toBe('audio and notes + automation');
  });
});

it('a second quick press of Record or monitoring takes the first one back', async () => {
  const set = vi.spyOn(mock, 'transportSet');
  for (const [toggle, k] of [[A.toggleRec, 'rec'], [A.toggleMonitor, 'monitor']] as const) {
    set.mockClear();
    await Promise.all([toggle(), toggle()]);
    expect(set.mock.calls.map(c => c[0])).toEqual([{ [k]: true }, { [k]: false }]);
    expect(store.S.transport[k]).toBe(false);
    await Promise.all([toggle(), toggle(), toggle()]);
    expect(store.S.transport[k]).toBe(true);
    await toggle();
    expect(store.S.transport[k]).toBe(false);
  }
});

it('says what is recorded when Record is armed without microphone access', async () => {
  const { notice, dismissNotice } = await import('./notice');
  setTr({ recAudio: true, recNotes: true, recAutomation: false });
  const real = mock.transportSet.bind(mock);
  vi.spyOn(mock, 'transportSet').mockImplementation(p => real({ ...p, recAudio: false }));
  await A.toggleRec();
  expect(store.S.transport).toMatchObject({ rec: true, recAudio: false, recNotes: true });
  expect(notice()?.msg).toContain('Record captures notes');
  dismissNotice();
});

it('keeps recording and monitoring off and shows the permission error when access is denied', async () => {
  const { notice, dismissNotice } = await import('./notice');
  vi.spyOn(mock, 'transportSet').mockRejectedValue('Microphone access is blocked');
  for (const toggle of [A.toggleRec, A.toggleMonitor]) {
    const pending = toggle();
    expect(store.S.transport).toMatchObject({ rec: false, monitor: false });
    await pending;
    expect(store.S.transport).toMatchObject({ rec: false, monitor: false });
    expect(notice()?.msg).toContain('Microphone access is blocked');
    dismissNotice();
  }
});
