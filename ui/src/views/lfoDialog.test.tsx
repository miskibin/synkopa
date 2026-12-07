// The LFO tool (issue #478): "Create LFO automation…" on a knob menu opens the dialog and
// its Apply writes the generated shape as an ordinary driving clip; "Generate LFO…" on an
// automation clip's menu regenerates that envelope. One commit each, mock and engine agree.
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
let ChannelRack: typeof import('./ChannelRack').ChannelRack;
let LfoDialog: typeof import('./LfoDialog').LfoDialog;

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  ({ ChannelRack } = await import('./ChannelRack'));
  ({ LfoDialog } = await import('./LfoDialog'));
  await syncEngine(mock, store, edit);
  ui.setU({ menu: null, lfo: null });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const menuItems = () => (ui.U.menu?.items ?? []).map(i => (i as { label?: string }).label ?? '');
function rightClick(el: Element) {
  const at = { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 40 };
  el.dispatchEvent(new PointerEvent('pointerdown', at));
  el.dispatchEvent(new MouseEvent('contextmenu', at));
  settle();
}
const clickItem = (label: string) => {
  const item = ui.U.menu!.items.find(i => (i as { label?: string }).label === label) as { act: () => void };
  expect(item, 'menu item ' + label).toBeTruthy();
  item.act();
};

describe('the LFO tool', () => {
  it('creates a shaped driving clip from a knob menu, in one op batch', async () => {
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const ch = store.S.project.channels![0];
    const row = document.querySelector(`.crow[data-ch="${ch.id}"]`)!;
    const knob = [...row.querySelectorAll('.miniknob')][1]; // volume, like the Automate test
    rightClick(knob);
    expect(menuItems()).toContain(t('a.au.lfoCreate'));
    clickItem(t('a.au.lfoCreate'));
    expect(ui.U.lfo?.mode).toBe('create');
    settle();

    render(() => <LfoDialog />);
    settle();
    const apply = [...document.querySelectorAll('button')].find(b => b.textContent === t('a.au.lfoApplyCreate'))!;
    apply.click();
    await syncEngine(mock, store, edit);

    expect(ui.U.lfo).toBeNull(); // apply ran to the end (it clears the request)
    const a = store.S.project.automations?.find(x => x.target.kind === 'chanVol' && (x.target as { id: number }).id === ch.id);
    expect(a).toBeDefined();
    // the shape is real: wave segments alternating around the center (0.5 ± 0.35)
    const waves = a!.points.filter(q => q.shape === 'wave');
    expect(waves.length).toBeGreaterThan(4);
    expect(waves.some(q => Math.abs(q.v - 0.85) < 1e-6)).toBe(true);
    expect(waves.some(q => Math.abs(q.v - 0.15) < 1e-6)).toBe(true);
    const clip = store.S.project.clips.find(c => c.kind === 'auto' && c.ref === a!.id);
    expect(clip).toBeDefined();
    // engine-side agreement for these ops rides the ops.json fixture rows (mockParity);
    // here the journey is the point: the clip exists and drives, and the dialog closed
    expect(ui.U.lfo).toBeNull();
  });

  it('the mock refuses the lfo params the engine refuses', async () => {
    await expect(mock.applyOps([{ op: 'transformNotes', pattern: 1, verb: { kind: 'lfo', rate: 0.1 } }])).rejects.toThrow('lfo rate');
    await expect(mock.applyOps([{ op: 'transformNotes', pattern: 1, verb: { kind: 'lfo', phase: Number.NaN } }])).rejects.toThrow('lfo phase');
  });

  it('regenerates an existing automation clip from its menu, one undo restores', async () => {
    ui.setU('rackWin', { x: 10, y: 60, w: 700, h: 400, z: 3 });
    render(() => <ChannelRack z={3} />);
    settle();
    const ch = store.S.project.channels![0];
    const row = document.querySelector(`.crow[data-ch="${ch.id}"]`)!;
    const knob = [...row.querySelectorAll('.miniknob')][0]; // pan: a different target than test 1 (the mock persists within the file)
    rightClick(knob);
    clickItem(t('a.au.automate'));
    await syncEngine(mock, store, edit);
    const before = store.S.project.automations!.find(x => x.target.kind === 'chanPan' && (x.target as { id: number }).id === ch.id)!;
    const flat = before.points.length; // the plain two-point envelope
    expect(flat).toBe(2);

    const clip = store.S.project.clips.find(c => c.kind === 'auto' && c.ref === before.id)!;
    const { generateLfo } = await import('../state/automation');
    generateLfo(clip.id);
    expect(ui.U.lfo?.mode).toBe('clip');
    render(() => <LfoDialog />);
    settle();
    const apply = [...document.querySelectorAll('button')].find(b => b.textContent === t('a.au.lfoApplyRegen'))!;
    apply.click();
    await syncEngine(mock, store, edit);

    const after = store.S.project.automations!.find(x => x.id === before.id)!;
    expect(after.points.length).toBeGreaterThan(4);
    expect(after.points.some(q => q.shape === 'wave')).toBe(true); // the dialog's default sine
    // one undo step: back to the flat envelope (undo lives on the actions facade)
    const A = await import('../state/actions');
    await A.undo();
    await syncEngine(mock, store, edit);
    const restored = store.S.project.automations!.find(x => x.id === before.id)!;
    expect(restored.points.length).toBe(flat);
  });
});
