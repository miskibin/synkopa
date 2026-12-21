// The Channel Rack's Icons toggle (right-click the rack's title bar): every row shows its icon by
// default; off, the icon leaves the row, the name takes its room and is centred, and the choice
// stays for the next start.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { t } from '../lib/i18n';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let prefsMod: typeof import('../state/prefs');
let patternState: typeof import('../state/pattern');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  prefsMod = await import('../state/prefs');
  patternState = await import('../state/pattern');
  await syncEngine(mock, store, edit);
  ui.setU({ menu: null, mixView: false });
  prefsMod.resetPrefs();
}, 30000);
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('channel rack icons', () => {
  it('icons show by default; off: the icon leaves every row and the name is centred', async () => {
    const { ChannelRack } = await import('./ChannelRack');
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const rows = () => document.querySelectorAll('.crow[data-ch]');
    expect(rows().length).toBeGreaterThan(0);
    // icons on by default
    expect(document.querySelector('.crow .cicon')).not.toBeNull();
    expect(document.querySelector('.cname.noicon')).toBeNull();
    // off: icons leave the rows, the name button is marked for centring
    prefsMod.setPref('rackIcons', false);
    settle();
    expect(document.querySelector('.crow .cicon')).toBeNull();
    expect(document.querySelector('.cname.noicon')).not.toBeNull();
    // the rows still read the channel names
    expect(document.querySelector('.cname.noicon .ell')?.textContent).toBe(store.S.project.channels![0].name);
    prefsMod.resetPrefs();
    settle();
    expect(document.querySelector('.crow .cicon')).not.toBeNull();
  });

  it('the rack title bar\'s right-click menu carries the toggle, and acting on it updates the rows and the saved prefs', async () => {
    const { ChannelRack } = await import('./ChannelRack');
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    // a right-click as the browser sends it: the press, then contextmenu
    const hd = document.querySelector('.rackwin .winhd')!;
    const at = { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 40 };
    hd.dispatchEvent(new PointerEvent('pointerdown', at));
    hd.dispatchEvent(new MouseEvent('contextmenu', at));
    settle();
    const items = () => (ui.U.menu?.items ?? []) as { label?: string; checked?: boolean; act?: () => void }[];
    const icons = () => items().find(i => i.label === t('b.dk.icons'));
    expect(icons()?.checked).toBe(true);
    // acting on the menu item is the user journey: rows lose their icons, the choice is saved
    icons()!.act!();
    settle();
    expect(prefsMod.prefs().rackIcons).toBe(false);
    expect(JSON.parse(localStorage.getItem('wave.prefs')!).rackIcons).toBe(false);
    expect(document.querySelector('.crow .cicon')).toBeNull();
    expect(document.querySelector('.cname.noicon')).not.toBeNull();
    // back on through the same path
    hd.dispatchEvent(new PointerEvent('pointerdown', at));
    hd.dispatchEvent(new MouseEvent('contextmenu', at));
    settle();
    expect(icons()?.checked).toBe(false);
    icons()!.act!();
    settle();
    expect(document.querySelector('.crow .cicon')).not.toBeNull();
    prefsMod.resetPrefs();
  });
});

describe('channel rack knobs', () => {
  it('a knob drag keeps the same row and knob while the engine echoes every change (a rebuilt knob lost its pointer lock and jumped)', async () => {
    const { ChannelRack } = await import('./ChannelRack');
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const row = document.querySelector('.crow[data-ch]')!;
    const id = Number(row.getAttribute('data-ch'));
    const knob = row.querySelectorAll('.miniknob')[1];
    const vol0 = store.S.project.channels!.find(c => c.id === id)!.vol;
    knob.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, buttons: 1, clientX: 50, clientY: 100 }));
    for (let i = 1; i <= 3; i++) {
      window.dispatchEvent(new PointerEvent('pointermove', { buttons: 1, clientX: 50, clientY: 100 + 10 * i }));
      await new Promise(r => setTimeout(r, 20));
      settle();
    }
    window.dispatchEvent(new PointerEvent('pointerup', { clientX: 50, clientY: 130 }));
    await new Promise(r => setTimeout(r, 20));
    settle();
    const vol = store.S.project.channels!.find(c => c.id === id)!.vol;
    expect(vol).toBeCloseTo(vol0 - 30 / 150, 3);
    expect(row.isConnected).toBe(true);
    expect(knob.isConnected).toBe(true);
  });

  it('a knob held while the wheel scrolls its row far out of view keeps the row and the knob (rows out of view are not drawn)', async () => {
    edit.commit(patternState.addChannelOps(Array.from({ length: 80 }, () => patternState.keysChannel(store.allocId()))), 'test channels');
    await syncEngine(mock, store, edit);
    const { ChannelRack } = await import('./ChannelRack');
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const rows = () => [...document.querySelectorAll('.crow[data-ch]')];
    const drawn = (id: number) => !!document.querySelector(`.crow[data-ch="${id}"] .miniknob`);
    // the selected row always stays: hold the next one
    const id = Number(rows()[1].getAttribute('data-ch'));
    const body = document.querySelector('.rackbody')!;
    const wheel = (dy: number) => { for (let i = 0; i < 30; i++) body.dispatchEvent(new WheelEvent('wheel', { deltaY: dy, bubbles: true, cancelable: true })); settle(); };
    // without a press the row leaves when the view moves far below it (the check is real)
    wheel(400);
    expect(drawn(id)).toBe(false);
    wheel(-400);
    expect(drawn(id)).toBe(true);
    const knob = document.querySelector(`.crow[data-ch="${id}"]`)!.querySelectorAll('.miniknob')[1];
    knob.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, buttons: 1, clientX: 50, clientY: 100 }));
    wheel(400);
    expect(knob.isConnected).toBe(true);
    window.dispatchEvent(new PointerEvent('pointerup', { clientX: 50, clientY: 100 }));
    settle();
    // released: it goes like any other row out of view
    expect(drawn(id)).toBe(false);
  });
});
