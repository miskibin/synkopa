// @vitest-environment jsdom
// The MIDI mappings manager (Ctrl+Alt+M): the list mirrors the project's ccMaps sorted by
// CC, a range edit / invert / on-off / delete is one `setCcMaps` undo step, an edit that
// changes nothing commits nothing, an out-of-range type-in is refused whole, and Esc or
// Ctrl+Alt+M again closes. Inversion surviving the op is the applyOps parity the engine
// shares (its own RT test proves a rising controller drives the target down).
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { resetDblCheck } from '../ui/drag';
import { t } from '../lib/i18n';
import type { MockBackend } from '../api/mock';
import type { MidiMap } from '../api/types';

let mock: MockBackend;
let store: typeof import('../state/store');
let ui: typeof import('../state/ui');
let edit: typeof import('../state/edit');
let dialog: typeof import('./MidiMapsDialog');

/** Waits until a macrotask passed and the edit queue answered everything (bounded). */
const tick = async () => {
  await vi.waitFor(async () => { await nextTask(); await edit.settled(); settle(); }, { timeout: 5000, interval: 25 });
};

beforeEach(async () => {
  localStorage.clear();
  resetDblCheck();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  ui = await import('../state/ui');
  edit = await import('../state/edit');
  dialog = await import('./MidiMapsDialog');
  // each case starts from the sketch on both sides (an earlier case's bindings must not leak)
  await mock.projectOpen();
  await mock.applyOps([{ op: 'setCcMaps', maps: [] }]);
  store.replaceState(await mock.getState());
  await settle();
});

afterEach(() => {
  cleanup();
});

const seed = async (maps: MidiMap[]) => {
  await mock.applyOps([{ op: 'setCcMaps', maps }]);
  store.replaceState(await mock.getState());
  await settle();
};

const map = (id: number, cc: number, min = 0, max = 1, enabled = true): MidiMap =>
  ({ id, cc, target: { kind: 'insertVol', id: 1 }, min, max, enabled });

const open = async () => {
  ui.setU('midiMaps', true);
  const r = render(() => dialog.MidiMapsDialog());
  await settle();
  return r;
};

const rowOf = (cc: number) => document.querySelector(`[data-mm-cc="${cc}"]`) as HTMLElement;
const minFieldOf = (cc: number) => rowOf(cc).querySelector('.numf') as HTMLElement;

/** A drag on a NumField: +5 CC (10 px, half-scale drag) and release — the edit commits on end. */
const dragMin = (el: HTMLElement, dy: number) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 0, clientY: 100 });
  fireEvent.pointerMove(window, { clientX: 0, clientY: 100 - dy });
  fireEvent.pointerUp(window, {});
};

describe('MIDI mappings manager', () => {
  it('the empty list says how to learn a first link', async () => {
    await open();
    expect(document.querySelector('[data-mm-empty]')).toBeTruthy();
    expect(document.querySelector('[data-mm-list]')).toBeNull();
  });

  it('lists every binding sorted by CC with its label, range and state', async () => {
    await seed([map(102, 10, 0.2, 0.8, false), map(101, 7)]);
    await open();
    const rows = [...document.querySelectorAll('[data-mm-row]')];
    expect(rows.map(r => (r as HTMLElement).dataset.mmCc)).toEqual(['7', '10']);
    expect(rowOf(10).querySelector('.mm-name')!.textContent).toContain('·');
    expect(rowOf(10).querySelector('.numf')!.textContent).toContain('25'); // 0.2 × 127
    expect(rowOf(10)!.textContent).toContain(t('d.mm.off'));
  });

  it('a range edit is one undo step with the normalized value', async () => {
    await seed([map(101, 7)]);
    const rev = store.S.revision;
    await open();
    dragMin(minFieldOf(7), 10); // +5 CC
    await tick();
    const maps = (await mock.getState()).project.ccMaps ?? [];
    expect(maps[0].min).toBeCloseTo(5 / 127, 6);
    expect(maps[0].max).toBe(1);
    expect((await mock.getState()).revision).toBeGreaterThan(rev);
    // one undo step: undo walks the edit back
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    expect((store.S.project.ccMaps ?? [])[0].min).toBe(0);
  });

  it('an edit that changes nothing commits nothing', async () => {
    await seed([map(101, 7)]);
    await open();
    // one drag out and back lands on the CC number it started at: the pending value equals
    // the stored one, so setRange skips and no op is queued
    const el = minFieldOf(7);
    fireEvent.pointerDown(el, { button: 0, clientX: 0, clientY: 100 });
    fireEvent.pointerMove(window, { clientX: 0, clientY: 96 });
    fireEvent.pointerMove(window, { clientX: 0, clientY: 100 });
    fireEvent.pointerUp(window, {});
    await tick();
    expect((await mock.getState()).revision).toBe(store.S.revision);
  });

  it('invert swaps the ends and the op keeps the inverted range', async () => {
    await seed([map(101, 7, 0.2, 0.8)]);
    await open();
    fireEvent.click(rowOf(7).querySelectorAll('button.mm-btn')[0]); // ⇄
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.min).toBeCloseTo(0.8, 6);
    expect(m.max).toBeCloseTo(0.2, 6);
    // undo puts the original range back
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    const m0 = (store.S.project.ccMaps ?? [])[0];
    expect(m0.min).toBeCloseTo(0.2, 6);
    expect(m0.max).toBeCloseTo(0.8, 6);
  });

  it('off parks the link, on brings it back', async () => {
    await seed([map(101, 7)]);
    await open();
    const toggle = () => [...rowOf(7).querySelectorAll('button.mm-btn')].find(b => b.textContent === t('d.mm.on') || b.textContent === t('d.mm.off'))!;
    fireEvent.click(toggle());
    await tick();
    expect((await mock.getState()).project.ccMaps![0].enabled).toBe(false);
    fireEvent.click(toggle());
    await tick();
    expect((await mock.getState()).project.ccMaps![0].enabled).toBe(true);
  });

  it('delete removes the row; undo brings the binding back', async () => {
    await seed([map(101, 7), map(102, 10)]);
    await open();
    fireEvent.click(rowOf(10).querySelector('.mm-del')!);
    await tick();
    expect(((await mock.getState()).project.ccMaps ?? []).map(m => m.cc)).toEqual([7]);
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    expect((store.S.project.ccMaps ?? []).map(m => m.cc)).toEqual([7, 10]);
  });

  it('a type-in out of 0–127 is refused whole', async () => {
    await seed([map(101, 7)]);
    const rev = (await mock.getState()).revision;
    await open();
    const dbl = () => { fireEvent.pointerDown(minFieldOf(7), { button: 0 }); fireEvent.pointerUp(window, {}); fireEvent.pointerDown(minFieldOf(7), { button: 0 }); };
    dbl();
    const input = await screen.findByRole('textbox');
    (input as HTMLInputElement).value = '200';
    fireEvent.keyDown(input, { key: 'Enter' });
    expect((await mock.getState()).revision).toBe(rev);
    expect(screen.queryByRole('textbox')).toBeNull();
  });

  it('Esc and Ctrl+Alt+M again close the dialog', async () => {
    await open();
    const dlg = document.querySelector('[data-mm-dialog]') as HTMLElement;
    fireEvent.keyDown(dlg, { key: 'Escape' });
    expect(ui.U.midiMaps).toBe(false);
    ui.setU('midiMaps', true);
    await settle();
    fireEvent.keyDown(document.querySelector('[data-mm-dialog]') as HTMLElement, { ctrlKey: true, altKey: true, code: 'KeyM', key: 'm' });
    expect(ui.U.midiMaps).toBe(false);
  });
});
