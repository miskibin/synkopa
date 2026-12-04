// Right-click on the Channel Rack's volume / pan knobs and the mixer's stereo width knob opens the
// parameter menu (Automate, Learn MIDI CC, type in, reset), as on every other automatable knob,
// and "Automate" makes a clip that drives that very control.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import type { AutoTarget } from '../api/types';
import { t } from '../lib/i18n';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let ChannelRack: typeof import('./ChannelRack').ChannelRack;
let MixDockPane: typeof import('./Mixer').MixDockPane;

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  ({ ChannelRack } = await import('./ChannelRack'));
  ({ MixDockPane } = await import('./Mixer'));
  await syncEngine(mock, store, edit);
  ui.setU({ menu: null, mixView: false });
}, 30000);
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

/** A right-click as the browser sends it: the press, then `contextmenu` (which bubbles). */
function rightClick(el: Element) {
  const at = { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 40 };
  el.dispatchEvent(new PointerEvent('pointerdown', at));
  el.dispatchEvent(new MouseEvent('contextmenu', at));
  settle();
}
const menuTitle = () => (ui.U.menu?.items[0] as { label?: string } | undefined)?.label;
const menuLabels = () => (ui.U.menu?.items ?? []).map(i => (i as { label?: string }).label);
const autoOf = (target: AutoTarget) => store.S.project.automations?.filter(a => JSON.stringify(a.target) === JSON.stringify(target)) ?? [];

describe('automation menus', () => {
  it('the Channel Rack row knobs open the parameter menu, not the channel menu', async () => {
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const ch = store.S.project.channels![0];
    const row = document.querySelector(`.crow[data-ch="${ch.id}"]`)!;
    expect(row).not.toBeNull();
    const [pan, vol] = [...row.querySelectorAll('.miniknob')];

    rightClick(vol);
    expect(menuTitle()).toBe(ch.name + ' · ' + t('a.au.vol'));
    expect(menuLabels()).toContain(t('a.au.automate'));
    expect(menuLabels()).toContain(t('a.au.learnCc'));

    rightClick(pan);
    expect(menuTitle()).toBe(ch.name + ' · ' + t('a.au.pan'));
    const automate = ui.U.menu!.items.find(i => (i as { label?: string }).label === t('a.au.automate')) as { act: () => void };
    automate.act();
    await syncEngine(mock, store, edit);
    expect(autoOf({ kind: 'chanPan', id: ch.id })).toHaveLength(1);

    // the row itself still opens the channel menu
    const name = row.querySelector('.cname')!;
    name.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
    settle();
    expect(menuTitle()).not.toBe(ch.name + ' · ' + t('a.au.pan'));
  });

  it('the mixer width knob opens the parameter menu and automates the stereo width', async () => {
    render(() => <MixDockPane />);
    settle();
    const ins = store.S.project.inserts[1];
    const dial = document.querySelector(`.strip[data-ins="${ins.id}"] .wdial`)!;
    expect(dial).not.toBeNull();

    rightClick(dial);
    expect(menuTitle()).toBe(ins.name + ' · ' + t('a.au.width'));
    expect(menuLabels()).toContain(t('a.au.learnCc'));
    const automate = ui.U.menu!.items.find(i => (i as { label?: string }).label === t('a.au.automate')) as { act: () => void };
    automate.act();
    await syncEngine(mock, store, edit);
    const target = { kind: 'insertWidth', id: ins.id } as const;
    const [a] = autoOf(target);
    expect(a).toBeDefined();
    // the envelope starts where the knob sits: 100 % is the middle of the range
    expect(a.points[0].v).toBeCloseTo((ins.width ?? 1) / 2, 6);
    expect(store.S.project.clips.some(c => c.kind === 'auto' && c.ref === a.id)).toBe(true);
    settle();
    expect(dial.classList.contains('auto')).toBe(true);
  });
});
