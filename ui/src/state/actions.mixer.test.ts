import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// The mixer strip lights (FL): lit = heard. A lit light goes out (a mute, with the strip's
// group); a dark one comes back on (unmute, or joining the soloed ones), so the click is always
// heard. Solo is exclusive unless Ctrl is held; "N FX" remembers what was on.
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

const ins = (id: number) => store.S.project.inserts.find(m => m.id === id)!;
const mute = async (id: number, muted: boolean) => {
  await mock.applyOps([{ op: 'putInsert', insert: { ...store.plain(ins(id)), muted } }]);
};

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
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

describe('the strip light ("the click is always heard")', () => {
  it('a lit light goes out: the click mutes the strip', async () => {
    const id = store.S.project.inserts[1].id; // unmuted, nothing soloed: heard
    A.toggleInsertLed(id);
    await sync();
    expect(ins(id).muted).toBe(true);
  });

  it('a muted strip comes back on when clicked', async () => {
    const id = store.S.project.inserts[1].id;
    await mute(id, true);
    await sync();
    A.toggleInsertLed(id);
    await sync();
    expect(ins(id).muted).toBe(false);
    expect(ins(id).solo).toBe(false);
  });

  it('a muted strip left out by another strip\u2019s solo joins the soloed ones', async () => {
    const a = store.S.project.inserts[1].id, b = store.S.project.inserts[2].id;
    await mock.applyOps([
      { op: 'putInsert', insert: { ...store.plain(ins(b)), solo: true } },
      { op: 'putInsert', insert: { ...store.plain(ins(a)), muted: true } },
    ]);
    await sync();

    A.toggleInsertLed(a);
    await sync();

    expect(ins(a).muted).toBe(false);
    expect(ins(a).solo, 'the clicked strip is heard again: it joined the solo set').toBe(true);
    expect(ins(b).solo).toBe(true);
  });

  it('a strip of the selected group brings the whole group back', async () => {
    const a = store.S.project.inserts[1].id, b = store.S.project.inserts[2].id;
    await mock.applyOps([
      { op: 'putInsert', insert: { ...store.plain(ins(a)), muted: true } },
      { op: 'putInsert', insert: { ...store.plain(ins(b)), muted: true } },
    ]);
    await sync();
    ui.setU({ mixSel: a, mixMulti: [a, b] });

    A.toggleInsertLed(a);
    await sync();

    expect(ins(a).muted).toBe(false);
    expect(ins(b).muted).toBe(false);
  });
});

describe('solo', () => {
  it('soloInsertLed toggles off when the strip is the only soloed one', async () => {
    const id = store.S.project.inserts[1].id;
    await mock.applyOps([{ op: 'putInsert', insert: { ...store.plain(ins(id)), solo: true } }]);
    await sync();

    A.soloInsertLed(id);
    await sync();

    expect(ins(id).solo).toBe(false);
  });

  it('soloInsertLed takes the solo from every other strip', async () => {
    const a = store.S.project.inserts[1].id, b = store.S.project.inserts[2].id;
    await mock.applyOps([{ op: 'putInsert', insert: { ...store.plain(ins(b)), solo: true } }]);
    await sync();

    A.soloInsertLed(a);
    await sync();

    expect(ins(a).solo).toBe(true);
    expect(ins(b).solo).toBe(false);
  });

  it('toggleInsertSolo is exclusive; add=true joins without clearing', async () => {
    const a = store.S.project.inserts[1].id, b = store.S.project.inserts[2].id;
    A.toggleInsertSolo(a);
    await sync();
    expect(ins(a).solo).toBe(true);
    A.toggleInsertSolo(b);
    await sync();
    expect(ins(b).solo).toBe(true);
    expect(ins(a).solo, 'exclusive: the earlier solo went').toBe(false);

    A.toggleInsertSolo(a, true);
    await sync();
    expect(ins(a).solo).toBe(true);
    expect(ins(b).solo, 'add keeps the other solo').toBe(true);
  });

  it('soloing clears the strip\u2019s mute; the master never solos', async () => {
    const a = store.S.project.inserts[1].id;
    await mute(a, true);
    await sync();
    A.toggleInsertSolo(a);
    await sync();
    expect(ins(a).muted).toBe(false);
    expect(ins(a).solo).toBe(true);
    expect(ins(0).solo).toBe(false);
  });
});

describe('the insert mute and the N FX switch with a group', () => {
  it('toggleInsertMute mutes the whole selected group and takes the solo out', async () => {
    const a = store.S.project.inserts[1].id, b = store.S.project.inserts[2].id;
    await mock.applyOps([{ op: 'putInsert', insert: { ...store.plain(ins(b)), solo: true } }]);
    await sync();
    ui.setU({ mixSel: a, mixMulti: [a, b] });

    A.toggleInsertMute(a);
    await sync();

    expect(ins(a).muted).toBe(true);
    expect(ins(b).muted).toBe(true);
    expect(ins(b).solo, 'muting clears the strip\u2019s solo').toBe(false);
  });

  it('toggleInsertFx off remembers what was on; on restores exactly those', async () => {
    const m = store.S.project.inserts.find(x => x.fx.length >= 3)!; // the sketch's FX insert: eq, comp, reverb
    // the eq was already off before the switch: restoring must leave it off
    await mock.applyOps([{ op: 'putFx', insertId: m.id, fx: { ...store.plain(m.fx[0]), bypass: true } }]);
    await sync();

    A.toggleInsertFx(m.id); // off
    await sync();
    expect(m.fx.every(f => f.bypass), 'everything is bypassed').toBe(true);

    A.toggleInsertFx(m.id); // on
    await sync();
    expect(m.fx.map(f => f.bypass), 'the eq stays off, the rest come back').toEqual([true, false, false]);
  });
});
