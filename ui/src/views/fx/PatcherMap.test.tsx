// @vitest-environment jsdom
// The Patcher's map (#679): the two fixed ends, a box per effect and a line per cable; a new box
// goes beside the selected one without overlapping; the keyboard lays a cable (L, Tab, Enter), a
// loop is refused without leaving a cable behind, a cable's level and mute are one undo step
// each, a box moves with the arrows and goes with Delete, and a new effect lands on the selected
// cable.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../api/mock';
import type { Fx, Id, PatchModule } from '../../api/types';
import { newFx } from '../../lib/presets';
import { nextTask, settle } from '../../test/settle';

let mock: MockBackend;
let store: typeof import('../../state/store');
let edit: typeof import('../../state/edit');
let ui: typeof import('../../state/ui');
let Map_: typeof import('./PatcherMap');
let Picker: typeof import('../FxPicker');
let A: typeof import('../../state/actions');

const PID = 700;
const tick = async () => {
  await vi.waitFor(async () => { await nextTask(); await edit.settled(); settle(); }, { timeout: 5000, interval: 25 });
};
const owner = () => store.findFx(PID)!.f;
const g = () => owner().patch!;
const engineG = async () => (await mock.getState()).project.inserts.find(m => m.id === 1)!.fx.find(f => f.id === PID)!.patch!;

/** A Patcher on insert 1: From → Comp (701) → To, and the passthrough cable From → To. */
async function open() {
  cleanup();
  const p: Fx = { id: PID, type: 'patcher', bypass: false, preset: null, params: {} };
  await mock.applyOps([{ op: 'putFx', insertId: 1, fx: p }]);
  const comp = newFx(store.S.catalog!, PID + 1, 'comp', 120);
  await mock.applyOps([{ op: 'editPatch', patcherId: PID, changes: [
    { change: 'add', module: { fx: comp, label: '', x: 300, y: 140 } },
    { change: 'connect', cable: { id: PID + 2, from: { kind: 'input' }, to: { kind: 'module', id: PID + 1 }, gain: 1, mute: false } },
    { change: 'connect', cable: { id: PID + 3, from: { kind: 'module', id: PID + 1 }, to: { kind: 'output' }, gain: 1, mute: false } },
  ] }]);
  store.replaceState(await mock.getState());
  settle();
  render(() => <Map_.PatcherMap fx={owner()} width={800} />);
  settle();
  return document.querySelector('[data-patchmap]') as HTMLElement;
}
const press = (el: HTMLElement, key: string, shift = false) => fireEvent.keyDown(el, { key, shiftKey: shift });
const cableBetween = (from: string | Id, to: string | Id) => g().cables.find(c =>
  (c.from.kind === 'module' ? c.from.id : c.from.kind) === from && (c.to.kind === 'module' ? c.to.id : c.to.kind) === to);

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../../state/store');
  edit = await import('../../state/edit');
  ui = await import('../../state/ui');
  await mock.projectNew();
  store.replaceState(await mock.getState());
  store.setS('catalog', await mock.fxCatalog());
  await settle();
  Map_ = await import('./PatcherMap');
  Picker = await import('../FxPicker');
  A = await import('../../state/actions');
  ui.setU('fxPicker', null);
});

describe('placing a new box', () => {
  const box = (id: Id, x: number, y: number): PatchModule => ({ fx: { id, type: 'eq', bypass: false, preset: null, params: {} }, label: '', x, y });
  it('goes after the rightmost box, in the middle, on an empty or simple map', () => {
    const at = Map_.placeBox([], 800);
    expect(at.y).toBe((Map_.MAP_H - Map_.BOX_H) / 2);
    const next = Map_.placeBox([box(1, at.x, at.y)], 800);
    expect(next.x).toBeGreaterThan(at.x + Map_.BOX_W);
  });
  it('goes beside the selected box and steps down past the boxes in the way', () => {
    const a = box(1, 120, 140), b = box(2, 120 + Map_.BOX_W + 40, 140);
    const at = Map_.placeBox([a, b], 800, a);
    expect(at.x).toBe(b.x);
    expect(at.y).toBeGreaterThanOrEqual(140 + Map_.BOX_H);
    for (const m of [a, b]) expect(Math.abs(m.x - at.x) < Map_.BOX_W && Math.abs(m.y - at.y) < Map_.BOX_H).toBe(false);
  });
  it('stays on the map when there is no room to the right', () => {
    const at = Map_.placeBox([box(1, 560, 140)], 800, box(1, 560, 140));
    expect(at.x + Map_.BOX_W).toBeLessThanOrEqual(800);
  });
});

describe('the map', () => {
  it('draws the two ends, a box per effect and a line per cable', async () => {
    await open();
    expect(document.querySelectorAll('[data-module]').length).toBe(1);
    expect(document.querySelectorAll('[data-cable]').length).toBe(3);
    expect(document.querySelector('[data-port-out="input"]')).toBeTruthy();
    expect(document.querySelector('[data-port-in="output"]')).toBeTruthy();
  });

  it('lays a cable from the keyboard, and refuses a loop without drawing it', async () => {
    const el = await open();
    // select the compressor (Tab: From, then the box) and lay a cable back into itself
    press(el, 'Tab'); press(el, 'Tab');
    press(el, 'l');
    // the first inlet Tab reaches from To Synkopa is the compressor's own
    press(el, 'Tab');
    const before = g().cables.length;
    press(el, 'Enter');
    await tick();
    expect(g().cables.length).toBe(before);
    expect((await engineG()).cables.length).toBe(before);
    expect(document.querySelectorAll('[data-cable]').length).toBe(before);
    // a new box gets a real cable
    const r = await mock.applyOps([{ op: 'editPatch', patcherId: PID, changes: [{ change: 'add', module: { fx: newFx(store.S.catalog!, PID + 10, 'sat', 120), label: '', x: 300, y: 40 } }] }]);
    expect(r).toBeTruthy();
    store.replaceState(await mock.getState());
    settle();
    // the compressor is still selected: lay a cable from it to the saturator
    expect(document.querySelector(`[data-module="${PID + 1}"]`)?.classList.contains('sel')).toBe(true);
    press(el, 'l'); // starts at To Synkopa
    press(el, 'Tab'); press(el, 'Tab'); // comp, then sat
    press(el, 'Enter');
    await tick();
    expect(cableBetween(PID + 1, PID + 10)).toBeTruthy();
    expect((await engineG()).cables.some(c => c.from.kind === 'module' && c.from.id === PID + 1 && c.to.kind === 'module' && c.to.id === PID + 10)).toBe(true);
  });

  it('sets a cable’s level and mute, one undo step each', async () => {
    const el = await open();
    fireEvent.pointerDown(document.querySelector(`[data-cable="${PID + 3}"]`)!);
    settle();
    expect(document.querySelector('[data-patch-level]')).toBeTruthy();
    press(el, 'ArrowDown', true);
    await tick();
    expect(cableBetween(PID + 1, 'output')?.gain).toBeCloseTo(0.9, 5);
    press(el, 'm');
    await tick();
    expect(cableBetween(PID + 1, 'output')?.mute).toBe(true);
    expect((await engineG()).cables.find(c => c.id === PID + 3)?.mute).toBe(true);
    await mock.undo();
    store.replaceState(await mock.getState());
    expect(cableBetween(PID + 1, 'output')?.mute ?? false).toBe(false);
    expect(cableBetween(PID + 1, 'output')?.gain).toBeCloseTo(0.9, 5);
  });

  it('moves a box with the arrows and deletes it with its cables', async () => {
    const el = await open();
    press(el, 'Tab'); press(el, 'Tab');
    press(el, 'ArrowRight');
    await tick();
    expect(g().modules[0].x).toBe(310);
    press(el, 'Delete');
    await tick();
    expect(g().modules.length).toBe(0);
    expect(g().cables.every(c => c.from.kind !== 'module' && c.to.kind !== 'module')).toBe(true);
  });

  it('adds through the effect picker, pointed at this Patcher, and puts it on the selected cable', async () => {
    await open();
    fireEvent.pointerDown(document.querySelector(`[data-cable="${PID + 3}"]`)!);
    settle();
    fireEvent.click(document.querySelector('[data-patch-add]')!);
    settle();
    const into = ui.U.fxPicker?.into;
    expect(ui.U.fxPicker?.insId).toBe(1);
    expect(into).toEqual({ patcher: PID, width: 800, cable: PID + 3 });
    render(() => <Picker.FxPickerHost />);
    settle();
    // a Patcher, the notebook and the Chords tool are not offered inside a Patcher
    const names = [...document.querySelectorAll('.fxpick [data-i]')].map(e => e.textContent ?? '');
    expect(names.some(n => n.includes(store.S.catalog!.types.sat!.name))).toBe(true);
    expect(names.some(n => n.includes('Patcher'))).toBe(false);
    expect(names.some(n => n.includes('Notebook'))).toBe(false);
    const search = document.querySelector('.fxpick input') as HTMLInputElement;
    fireEvent.input(search, { target: { value: 'Saturator' } });
    settle();
    fireEvent.keyDown(search, { key: 'Enter' });
    await tick();
    expect(ui.U.fxPicker).toBeNull();
    const added = g().modules.find(m => m.fx.type === 'sat')!;
    expect(added).toBeTruthy();
    expect(cableBetween(PID + 1, added.fx.id)).toBeTruthy();
    expect(cableBetween(added.fx.id, 'output')).toBeTruthy();
    expect(cableBetween(PID + 1, 'output')).toBeUndefined();
    // and nothing went onto the insert itself
    expect(store.S.project.inserts.find(m => m.id === 1)!.fx.map(f => f.id)).toEqual([PID]);
  });

  it('puts a Community effect inside, and replaces a module with one from the picker', async () => {
    await open();
    const desc = (await mock.communityList())[0];
    const comm = A.communityFx(desc);
    expect(Map_.putIntoPatcher({ patcher: PID, width: 800, beside: PID + 1 }, comm)).toBe(true);
    await tick();
    expect(g().modules.find(m => m.fx.id === comm.id)?.fx.community?.id).toBe(desc.manifest.id);
    expect((await engineG()).modules.some(m => m.fx.id === comm.id)).toBe(true);
    // the module menu's Replace opens the picker on that module
    fireEvent.contextMenu(document.querySelector(`[data-module="${PID + 1}"]`)!);
    settle();
    const rep = (ui.U.menu?.items ?? []).find(i => i.t === 'item' && i.label === 'Replace with') as { act: () => void } | undefined;
    rep!.act();
    settle();
    expect(ui.U.fxPicker?.into).toEqual({ patcher: PID, width: 800, replace: PID + 1 });
    const sat = A.builtinFx('sat')!;
    expect(Map_.putIntoPatcher(ui.U.fxPicker!.into!, sat)).toBe(true);
    await tick();
    expect(g().modules.some(m => m.fx.id === PID + 1)).toBe(false);
    expect(cableBetween('input', sat.id)).toBeTruthy();
    expect(cableBetween(sat.id, 'output')).toBeTruthy();
  });
});
