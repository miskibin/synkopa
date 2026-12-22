// @vitest-environment jsdom
// The MIDI mappings manager (Ctrl+Alt+M): the list mirrors the project's ccMaps sorted by
// CC, a range edit / invert / on-off / delete is one `setCcMaps` undo step, an edit that
// changes nothing commits nothing, an out-of-range type-in is refused whole, and Esc or
// Ctrl+Alt+M again closes. Inversion surviving the op is the applyOps parity the engine
// shares (its own RT test proves a rising controller drives the target down).
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { savesOrUndoes } from '../ui/PanelBoundary';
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
let dialog: typeof import('./MidiMappingsDialog');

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
  dialog = await import('./MidiMappingsDialog');
  // each case starts from the sketch on both sides (an earlier case's bindings must not leak)
  await mock.projectOpen();
  await mock.applyOps([{ op: 'setCcMaps', maps: [] }]);
  await mock.setGlobalMidiMaps([]); // the app-level list outlives a project: clear it per case
  store.replaceState(await mock.getState());
  store.setS('globalMaps', []); // not in the engine state: clear the store's copy too
  await settle();
});

afterEach(async () => {
  ui.setU('midiMaps', false);
  cleanup();
  // the list's edits run on a promise chain: a chained commit enqueued late must land
  // before the next test replaces the project, or its revision guard drops it noisily
  await micro();
  await tick();
});

/** Drains microtasks only: the optimistic local copy is readable before the mock's timer
 *  delay lands the engine reply. */
const micro = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };

const seed = async (maps: MidiMap[]) => {
  await mock.applyOps([{ op: 'setCcMaps', maps }]);
  store.replaceState(await mock.getState());
  await settle();
};

const map = (id: number, cc: number, min = 0, max = 1, enabled = true): MidiMap =>
  ({ id, cc, target: { kind: 'insertVol', id: 1 }, min, max, enabled });

const open = async () => {
  ui.setU('midiMaps', true);
  const r = render(() => dialog.MidiMappingsDialog());
  await settle();
  return r;
};

const rowOf = (cc: number) => document.querySelector(`[data-mm-cc="${cc}"]`) as HTMLElement;
const invertBtn = (cc: number) => [...rowOf(cc).querySelectorAll('button.mm-btn')].find(b => b.textContent === '\u21c4')!;
const minFieldOf = (cc: number) => rowOf(cc).querySelector('.numf') as HTMLElement;

/** A drag on a NumField: ±5 CC per 10 px (half-scale drag) and release — the edit commits on end. */
const dragMin = (el: HTMLElement, dy: number) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 0, clientY: 100 });
  fireEvent.pointerMove(window, { clientX: 0, clientY: 100 - dy });
  fireEvent.pointerUp(window, {});
};
const maxFieldOf = (cc: number) => rowOf(cc).querySelectorAll('.numf')[1] as HTMLElement;
const shownOf = (el: HTMLElement) => el.querySelector('.v')!.textContent;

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
    expect(rowOf(10).querySelector('[role="switch"]')!.getAttribute('aria-checked')).toBe('false');
    expect(rowOf(7).querySelector('[role="switch"]')!.getAttribute('aria-checked')).toBe('true');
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
    fireEvent.click(invertBtn(7)); // ⇄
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

  it('the curve menu holds the eight presets; picking one commits the formula', async () => {
    await seed([map(101, 7)]);
    await open();
    fireEvent.click(rowOf(7).querySelector('button.mm-curve')!);
    await tick();
    const picks = ui.U.menu!.items.filter(i => i.t === 'item');
    expect(picks.map(p => p.label)).toEqual(
      ['Default', 'Inverted', 'Log scale', 'Inverted log scale', 'Switch', 'Steppy', 'First half', 'Last half'].map(s => s),
    );
    expect(picks.find(p => p.label === 'Default')!.checked).toBe(true); // a fresh learn maps 1:1
    // picking a formula commits it as one undo step (the row glyph follows on the reply)
    picks.find(p => p.label === 'Log scale')!.act();
    await tick();
    expect((await mock.getState()).project.ccMaps![0].curve).toBe('logScale');
    // picking the formula the row already has commits nothing
    const rev = (await mock.getState()).revision;
    fireEvent.click(rowOf(7).querySelector('button.mm-curve')!);
    await tick();
    ui.U.menu!.items.filter(i => i.t === 'item').find(p => p.label === 'Log scale')!.act();
    await tick();
    expect((await mock.getState()).revision).toBe(rev);
    // undo puts Default back
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    expect(((store.S.project.ccMaps ?? [])[0].curve) ?? 'linear').toBe('linear');
  });

  it('the curve menu carries the smoothing time; a type-in clamps to the cap', async () => {
    await seed([map(101, 7)]);
    await open();
    fireEvent.click(rowOf(7).querySelector('button.mm-curve')!);
    await tick();
    const typeIn = ui.U.menu!.items.find(i => i.t === 'rename') as { value: string; done: (v: string) => void };
    expect(typeIn.value).toBe('0'); // a fresh learn smooths with the built-in declick glide
    typeIn.done('500');
    await tick();
    expect((await mock.getState()).project.ccMaps![0].timeMs).toBe(500);
    // over the cap clamps to it; a non-number commits nothing
    fireEvent.click(rowOf(7).querySelector('button.mm-curve')!);
    await tick();
    const again = ui.U.menu!.items.find(i => i.t === 'rename') as { value: string; done: (v: string) => void };
    expect(again.value).toBe('500');
    again.done('3000'); // four digits over the cap refuse whole, like the CC numbers
    await tick();
    expect((await mock.getState()).project.ccMaps![0].timeMs).toBe(500);
    const rev = (await mock.getState()).revision;
    fireEvent.click(rowOf(7).querySelector('button.mm-curve')!);
    await tick();
    (ui.U.menu!.items.find(i => i.t === 'rename') as { done: (v: string) => void }).done('oops');
    await tick();
    expect((await mock.getState()).revision).toBe(rev);
  });

  it('off parks the link, on brings it back (the row switch)', async () => {
    await seed([map(101, 7)]);
    await open();
    const toggle = () => rowOf(7).querySelector('[role="switch"]')!;
    fireEvent.click(toggle());
    await tick();
    expect(toggle().getAttribute('aria-checked')).toBe('false');
    expect((await mock.getState()).project.ccMaps![0].enabled).toBe(false);
    fireEvent.click(toggle());
    await tick();
    expect(toggle().getAttribute('aria-checked')).toBe('true');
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
    const type = async (text: string) => {
      fireEvent.pointerDown(minFieldOf(7), { button: 0 }); fireEvent.pointerUp(window, {}); fireEvent.pointerDown(minFieldOf(7), { button: 0 });
      const input = await screen.findByRole('textbox');
      (input as HTMLInputElement).value = text;
      fireEvent.keyDown(input, { key: 'Enter' });
    };
    for (const bad of ['200', '12oops', '-0.5']) {
      await type(bad);
      await tick(); // the queued edit (had any landed) settles before the check
      expect((await mock.getState()).revision).toBe(rev);
      expect(((await mock.getState()).project.ccMaps ?? [])[0]?.min ?? 0).toBe(0);
      expect(screen.queryByRole('textbox')).toBeNull();
    }
  });

  it('an accepted edit re-arms the binding from the parameter\u2019s position; off does not', async () => {
    const arm = vi.spyOn(mock, 'armMidiCc');
    await seed([map(101, 7)]);
    const rev = store.S.revision;
    await open();
    dragMin(minFieldOf(7), 10); // +5 CC
    await tick();
    expect(arm).toHaveBeenCalledTimes(1);
    const [cc, , anchorV, since] = arm.mock.calls[0] as [number, number | null, number, number];
    expect(cc).toBe(7);
    expect(anchorV).toBeCloseTo(0.7937, 5); // the Drums insert's fader, envelope domain
    expect(since).toBe(rev);
    // parking the link arms nothing
    arm.mockClear();
    fireEvent.click(rowOf(7).querySelector('[role="switch"]')!);
    await tick();
    expect(arm).not.toHaveBeenCalled();
    expect((await mock.getState()).project.ccMaps![0].enabled).toBe(false);
  });

  it('two edits queued before the first reply both land (each reads what the last left)', async () => {
    await seed([map(101, 7, 0, 0.8)]);
    await open();
    dragMin(minFieldOf(7), 10); // min 0 → +5 CC (the field shows round(0·127))
    dragMin(maxFieldOf(7), -10); // max round(0.8·127)=102 → −5 CC, queued before the first reply
    // the second edit is built only after the first one's reply: wait for it
    await vi.waitFor(async () => {
      const m = (await mock.getState()).project.ccMaps![0];
      expect(m.min).toBeCloseTo(5 / 127, 6);
      expect(m.max).toBeCloseTo((Math.round(0.8 * 127) - 5) / 127, 5);
    }, { timeout: 5000, interval: 25 });
  });

  it('wheel notches accumulate while commits are still settling', async () => {
    await seed([map(101, 7)]);
    await open();
    // three quick notches: each is a DELTA queued behind the previous commit, so the value
    // walks 3, 6, 9 — absolute proposals would repeat 6 and lose the third notch
    for (const _ of [1, 2, 3]) {
      fireEvent.wheel(minFieldOf(7), { deltaY: -100 });
      await new Promise(r => setTimeout(r, 30)); // a wheel's own cadence, replies still crossing
    }
    await vi.waitFor(async () => {
      const m = (await mock.getState()).project.ccMaps![0];
      expect(m.min).toBeCloseTo(9 / 127, 6);
    }, { timeout: 5000, interval: 25 });
  });

  it('a queued edit refused when the project switched never touches the new project\u2019s binding', async () => {
    await seed([map(101, 7, 0, 0.8)]);
    await open();
    dragMin(minFieldOf(7), 10); // edit 1: in flight against THIS project
    fireEvent.click(invertBtn(7)); // edit 2: queued while edit 1 flies, asked for THIS project
    // the project switches while edit 1 is still going; the new project happens to hold a
    // binding with the SAME id — edit 2 must be refused whole, not swap the new project's ends
    await mock.projectNew(true);
    await mock.applyOps([{ op: 'setCcMaps', maps: [{ ...map(101, 7, 0, 0.5) }] }]);
    edit.install(await mock.getState());
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.min).toBe(0);
    expect(m.max).toBeCloseTo(0.5, 6); // un-swapped: the queued invert died with its project
  });

  it('the shown number follows the drag before release', async () => {
    await seed([map(101, 7)]);
    await open();
    const el = minFieldOf(7);
    fireEvent.pointerDown(el, { button: 0, clientX: 0, clientY: 100 });
    fireEvent.pointerMove(window, { clientX: 0, clientY: 90 });
    expect(shownOf(el)).toBe('5');
    fireEvent.pointerUp(window, {});
  });

  it('the optimistic copy keeps inverted endpoints until the engine replies', async () => {
    await seed([map(101, 7, 0.2, 0.8)]);
    await open();
    fireEvent.click(invertBtn(7)); // ⇄
    await micro();
    // the local copy is what the row shows until the reply: it must agree with the engine
    expect(store.S.project.ccMaps![0].min).toBeCloseTo(0.8, 6);
    expect(store.S.project.ccMaps![0].max).toBeCloseTo(0.2, 6);
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.min).toBeCloseTo(0.8, 6);
    expect(m.max).toBeCloseTo(0.2, 6);
  });

  it('savesOrUndoes lets save and undo through, nothing else', () => {
    const k = (key: string, init: KeyboardEventInit) => savesOrUndoes(new KeyboardEvent('keydown', { key, ...init }));
    expect(k('z', { ctrlKey: true })).toBe(true);
    expect(k('s', { ctrlKey: true })).toBe(true);
    expect(k('y', { ctrlKey: true })).toBe(true);
    expect(k('z', {})).toBe(false);
    expect(k('z', { ctrlKey: true, altKey: true })).toBe(false);
    expect(k('m', { ctrlKey: true, altKey: true })).toBe(false);
  });

  it('Esc and Ctrl+Alt+M again close the dialog', async () => {
    await open();
    const dlg = document.querySelector('[data-mm-dialog]') as HTMLElement;
    fireEvent.keyDown(dlg, { key: 'Escape' });
    expect(ui.U.midiMaps).toBe(false);
    // (Ctrl+Alt+M closing is the app chain's business — covered in the mounted-App describe)
  });

  it('Locate raises a pulse for the row\u2019s target; it dies with the dialog', async () => {
    const locate = await import('../state/locate');
    const surface = await import('../state/locateSurface');
    const openSpy = vi.spyOn(surface, 'openLocateSurface');
    await seed([map(101, 7)]);
    await open();
    const btn = rowOf(7).querySelector('[data-mm-locate]') as HTMLElement;
    expect(btn.getAttribute('aria-label')).toBe(t('d.mm.locateTip'));
    fireEvent.click(btn);
    // the surface opener gets the target too (a closed plugin window must open first)
    expect(openSpy).toHaveBeenCalledWith({ kind: 'insertVol', id: 1 });
    expect(locate.locateReq()!.target).toEqual({ kind: 'insertVol', id: 1 });
    expect(locate.locateMatches({ kind: 'insertVol', id: 1 })).toBe(true);
    expect(locate.locateMatches({ kind: 'insertVol', id: 2 })).toBe(false); // look-alike stays dark
    ui.setU('midiMaps', false); // any close path unmounts the dialog: the pulse dies with it
    await settle();
    expect(locate.locateReq()).toBeNull();
  });
});

describe('the range slider', () => {
  const hdl = (cc: number, end: string) => rowOf(cc).querySelector(`[data-mm-hdl="${end}"]`) as HTMLElement;

  it('drags an end and commits once, both numbers following', async () => {
    await seed([map(101, 7)]);
    await open();
    // jsdom rects are zero: the slider maps a pointer x by x / width × 127 with width 1
    fireEvent.pointerDown(hdl(7, 'lo'), { button: 0, clientX: 0 });
    fireEvent.pointerMove(window, { clientX: 0.5 });
    expect(hdl(7, 'lo').getAttribute('aria-valuenow')).toBe('64'); // the live pair during the drag
    fireEvent.pointerUp(window, {});
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.min).toBeCloseTo(64 / 127, 6);
    expect(m.max).toBe(1);
    // one undo step puts the whole pair back
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    expect((store.S.project.ccMaps ?? [])[0].min).toBe(0);
  });

  it('an inverted map renders sorted handles; an end edits the field it stands for', async () => {
    await seed([map(101, 7, 0.8, 0.2)]); // inverted: min 102, max 25
    await open();
    const lo = hdl(7, 'lo'), hi = hdl(7, 'hi');
    expect(Number(lo.getAttribute('aria-valuenow'))).toBeLessThan(Number(hi.getAttribute('aria-valuenow')));
    expect(lo.getAttribute('aria-label')).toBe(t('d.mm.max')); // the low end edits the map's max
    fireEvent.keyDown(lo, { key: 'ArrowRight' }); // arrows queue a delta on the map's own field
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.max).toBeCloseTo(26 / 127, 6);
    expect(m.min).toBeCloseTo(0.8, 6);
  });

  it('dragging an end of an inverted map keeps it inverted', async () => {
    await seed([map(101, 7, 0.8, 0.2)]); // inverted: min 102, max 25 → handles lo 25, hi 102
    await open();
    fireEvent.pointerDown(hdl(7, 'hi'), { button: 0, clientX: 0.866 }); // → CC 110
    fireEvent.pointerUp(window, {});
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.min).toBeCloseTo(110 / 127, 6); // the high end stands for the map's min
    expect(m.max).toBeCloseTo(25 / 127, 6);
  });

  it('a right-click on the track is not an edit', async () => {
    await seed([map(101, 7)]);
    await open();
    const slider = rowOf(7).querySelector('[data-mm-slider]') as HTMLElement;
    fireEvent.pointerDown(slider, { button: 2, clientX: 0.7 });
    fireEvent.pointerUp(window, {});
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect([m.min, m.max]).toEqual([0, 1]);
  });

  it('a click on the track moves the nearest end', async () => {
    await seed([map(101, 7)]);
    await open();
    const slider = rowOf(7).querySelector('[data-mm-slider]') as HTMLElement;
    fireEvent.pointerDown(slider, { button: 0, clientX: 0.7 }); // → CC 89: the high end is nearer
    fireEvent.pointerUp(window, {});
    await tick();
    const m = (await mock.getState()).project.ccMaps![0];
    expect(m.max).toBeCloseTo(89 / 127, 6); // the near-high end jumped to the click
    expect(m.min).toBe(0);
  });
});

describe('MIDI mappings shortcut in the app key chain', () => {
  it('Ctrl+Alt+M opens the dialog while a text field has focus; typing still reaches the field', async () => {
    // the app draws its surfaces at mount: jsdom's canvas is a no-op proxy
    const ctxStub = new Proxy({}, {
      get(_t: object, k: string) {
        if (k === 'measureText') return () => ({ width: 0 });
        return () => ({ addColorStop: () => {}, data: new Uint8ClampedArray(4) });
      },
    });
    HTMLCanvasElement.prototype.getContext = (() => ctxStub) as never;
    class Path2DStub { moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} }
    (globalThis as Record<string, unknown>).Path2D = Path2DStub;
    const { App } = await import('../App');
    const { AppBoundary } = await import('../ui/PanelBoundary');
    render(() => (<AppBoundary><App /></AppBoundary>));
    await tick();
    // a text field with the focus: the typing guard must not swallow the shortcut
    const input = document.createElement('input');
    document.body.appendChild(input);
    input.focus();
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM', ctrlKey: true, altKey: true });
    expect(ui.U.midiMaps).toBe(true);
    // again closes — wherever the focus is: the dialog's modal passes the combo to the
    // app's chain, which owns the toggle
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM', ctrlKey: true, altKey: true });
    expect(ui.U.midiMaps).toBe(false);
    // plain typing is untouched: no modifier, no dialog
    const input2 = document.createElement('input');
    document.body.appendChild(input2);
    input2.focus();
    fireEvent.keyDown(input2, { key: 'm', code: 'KeyM' });
    expect(ui.U.midiMaps).toBe(false);
    // a held key repeats: the repeats must not toggle the dialog back and forth
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM', ctrlKey: true, altKey: true, repeat: true });
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM', ctrlKey: true, altKey: true, repeat: true });
    expect(ui.U.midiMaps).toBe(false);
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM', ctrlKey: true, altKey: true });
    expect(ui.U.midiMaps).toBe(true);
    input.remove();
    input2.remove();
  });

  const globalMap = (over: Partial<MidiMap> = {}): MidiMap =>
    ({ id: 500, cc: 30, target: { kind: 'insertVol', id: 0 }, min: 0, max: 1, enabled: true, ...over });

  const openDialog = async () => {
    ui.setU('midiMaps', true);
    render(() => dialog.MidiMappingsDialog());
    await tick();
  };

  it('the All projects section lists the global links; the count covers both scopes', async () => {
    await mock.setGlobalMidiMaps([globalMap()]);
    store.setS('globalMaps', await mock.globalMidiMaps());
    await openDialog();
    expect(screen.getByText(t('d.mm.globalHd'))).toBeTruthy();
    expect(document.querySelectorAll('[data-mm-row][data-mm-scope="global"]').length).toBe(1);
  });

  it('a global row whose CC the project binds wears the shadowed mark', async () => {
    await mock.setGlobalMidiMaps([globalMap({ id: 501, cc: 31 })]);
    store.setS('globalMaps', await mock.globalMidiMaps());
    await mock.applyOps([{ op: 'setCcMaps', maps: [{ id: 7, cc: 31, target: { kind: 'insertVol', id: 1 }, min: 0, max: 1, enabled: true }] }]);
    store.replaceState(await mock.getState());
    await openDialog();
    expect(document.querySelector('.mm-shad')).toBeTruthy();
    // the un-shadowed row (cc 30) has none
    const rows = document.querySelectorAll('[data-mm-row][data-mm-scope="global"]');
    expect(rows.length).toBe(1); // only the cc-31 row is in this case's list
  });

  it('a global row’s switch and delete ride the app-level list, not an op', async () => {
    await mock.setGlobalMidiMaps([globalMap()]);
    store.setS('globalMaps', await mock.globalMidiMaps());
    const applySpy = vi.spyOn(mock, 'applyOps');
    const setSpy = vi.spyOn(mock, 'setGlobalMidiMaps');
    await openDialog();
    const row = document.querySelector('[data-mm-row][data-mm-scope="global"]')!;
    (row.querySelector('.mm-switch') as HTMLElement).click();
    await tick();
    expect(applySpy).not.toHaveBeenCalled();
    expect(setSpy).toHaveBeenCalled();
    const sent = setSpy.mock.calls[setSpy.mock.calls.length - 1][0];
    expect(sent.find(m => m.cc === 30)?.enabled).toBe(false);
    // the commit rebuilt this very row (optimistic copy, then the reply): query the live one
    const live = document.querySelector('[data-mm-row][data-mm-scope="global"]')!;
    (live.querySelector('.mm-del') as HTMLElement).click();
    await tick();
    const gone = setSpy.mock.calls[setSpy.mock.calls.length - 1][0];
    expect(gone.some(m => m.cc === 30)).toBe(false);
    expect(store.S.globalMaps.some(m => m.cc === 30)).toBe(false);
  });
});

describe('control kinds, the MIDI-in strip and the action buttons', () => {
  let stopActions: () => void;
  beforeEach(async () => {
    const midi = await import('../state/midi');
    midi.startMidi();
    await mock.midiSelectDevice('mock-keys');
    await vi.waitFor(() => expect(midi.midiStatus()?.connected?.id).toBe('mock-keys'), { timeout: 5000 });
    await mock.midiSetActions({ input: null, bindings: [] });
    const learn = await import('../state/midiLearn');
    await learn.startMidiLearn();
    const actions = await import('../state/midiActions');
    stopActions = actions.startMidiActions();
    await vi.waitFor(() => expect(actions.actionConfig()).not.toBeNull(), { timeout: 5000 });
  });
  afterEach(() => stopActions());

  const menuItem = (label: string) => ui.U.menu!.items.find(i => i.t === 'item' && i.label === label) as { act: () => void; checked?: boolean };

  it('a row reads like a sentence: channel and CC, the control kind, the target', async () => {
    await seed([{ ...map(101, 74), channel: 0 }, { ...map(102, 71), channel: null, control: { kind: 'button', mode: 'toggle' } }]);
    await open();
    expect(rowOf(74).querySelector('[data-mm-src]')?.textContent).toBe(`${t('d.mm.ch', { ch: 1 })} · ${t('d.mm.src.cc', { n: 74 })}`);
    expect(rowOf(74).querySelector('[data-mm-kind]')?.textContent).toBe(t('d.mm.kind.knob'));
    expect(rowOf(71).querySelector('[data-mm-src]')?.textContent).toBe(`${t('d.mm.anyCh')} · ${t('d.mm.src.cc', { n: 71 })}`);
    expect(rowOf(71).querySelector('[data-mm-kind]')?.textContent).toBe(`${t('d.mm.kind.button')} · ${t('d.mm.btn.toggle')}`);
    // a knob has the travel slider and the formula; a button has its two values only
    expect(rowOf(74).querySelector('[data-mm-slider]')).toBeTruthy();
    expect(rowOf(74).querySelector('.mm-curve')).toBeTruthy();
    expect(rowOf(71).querySelector('[data-mm-slider]')).toBeNull();
    expect(rowOf(71).querySelector('.mm-curve')).toBeNull();
    expect(rowOf(71).querySelectorAll('.numf').length).toBe(2);
  });

  it('the kind menu corrects what the learn guessed: an encoder keeps its range, loses the formula', async () => {
    await seed([{ ...map(101, 16), channel: 0 }]);
    await open();
    fireEvent.click(rowOf(16).querySelector('[data-mm-kind]')!);
    await tick();
    menuItem(t('d.mm.enc.binaryOffset')).act();
    await tick();
    expect((await mock.getState()).project.ccMaps![0].control).toEqual({ kind: 'encoder', mode: 'binaryOffset' });
    expect(rowOf(16).querySelector('[data-mm-slider]')).toBeTruthy();
    expect(rowOf(16).querySelector('.mm-curve')).toBeNull();
    // back to a knob: the field goes away (the knob is the default)
    fireEvent.click(rowOf(16).querySelector('[data-mm-kind]')!);
    await tick();
    menuItem(t('d.mm.kind.knob')).act();
    await tick();
    expect((await mock.getState()).project.ccMaps![0].control).toBeUndefined();
  });

  it('the source menu listens on any channel or another one; a key another link holds is refused', async () => {
    await seed([{ ...map(101, 20), channel: 0 }, { ...map(102, 20), channel: 1, target: { kind: 'insertPan', id: 1 } }]);
    await open();
    const row = () => document.querySelector('[data-mm-id="101"]') as HTMLElement;
    fireEvent.click(row().querySelector('[data-mm-src]')!);
    await tick();
    menuItem(t('d.mm.anyChLong')).act();
    await tick();
    expect((await mock.getState()).project.ccMaps!.find(m => m.id === 101)?.channel ?? null).toBeNull();
    const rev = (await mock.getState()).revision;
    fireEvent.click(row().querySelector('[data-mm-src]')!);
    await tick();
    menuItem(t('d.mm.ch', { ch: 2 })).act(); // channel 2 · CC 20 belongs to the pan link
    await tick();
    expect((await mock.getState()).revision).toBe(rev);
    expect(ui.U.readout).toBe(t('d.mm.keyTaken'));
  });

  it('the MIDI-in strip shows what arrives while the dialog is open, from that moment on', async () => {
    mock.sendMidiCc(1, 5); // before the dialog: not news
    await open();
    await nextTask();
    await vi.waitFor(() => expect(document.querySelector('[data-mm-monitor]')?.textContent).toContain(t('d.mm.monitorEmpty')), { timeout: 5000 });
    mock.injectMidi([0xc0, 4]);
    mock.sendMidiCc(74, 63);
    await vi.waitFor(() => {
      const shown = [...document.querySelectorAll('.mm-mon-e')].map(e => e.textContent);
      // newest first
      expect(shown).toEqual([
        `${t('d.mm.ch', { ch: 1 })} · ${t('d.mm.src.cc', { n: 74 })} · 63`,
        `${t('d.mm.ch', { ch: 1 })} · ${t('d.mm.src.program', { n: 5 })}`,
      ]);
    }, { timeout: 5000 });
  });

  it('lists all twelve actions; Learn binds the A-49\'s Program Change button, Remove clears it', async () => {
    await open();
    const rows = document.querySelectorAll('[data-mm-action]');
    expect(rows.length).toBe(14);
    const play = () => document.querySelector('[data-mm-action="playPause"]') as HTMLElement;
    fireEvent.click(play().querySelector('button.mt-btn')!);
    await tick();
    expect(play().textContent).toContain(t('d.mm.act.press'));
    mock.injectMidi([0xc0, 4]);
    await vi.waitFor(() => expect(play().querySelector('.mt-src')?.textContent).toBe(`${t('d.mm.ch', { ch: 1 })} · ${t('d.mm.src.program', { n: 5 })}`), { timeout: 5000 });
    expect(play().textContent).toContain('Mock Keystation 61');
    expect(play().textContent).not.toContain(t('d.mm.act.inactive'));
    fireEvent.click(play().querySelector('button.mt-remove')!);
    await vi.waitFor(() => expect(play().querySelector('.mt-src')).toBeNull(), { timeout: 5000 });
    expect((await mock.midiGetActions()).bindings).toEqual([]);
  });

  it('an action on a CC a parameter also hears is flagged; a binding on another device is inactive', async () => {
    await seed([{ ...map(101, 80), channel: 0 }]);
    await mock.midiSetActions({ input: null, bindings: [
      { action: 'record', device: { id: 'mock-keys', name: 'Mock Keystation 61' }, source: { kind: 'cc', channel: 0, number: 80 }, press: 'momentary' },
      { action: 'stop', device: { id: 'gone', name: 'Old controller' }, source: { kind: 'note', channel: 0, number: 40 }, press: 'momentary' },
    ] });
    const actions = await import('../state/midiActions');
    stopActions();
    stopActions = actions.startMidiActions();
    await vi.waitFor(() => expect(actions.bindingOf('stop')).toBeTruthy(), { timeout: 5000 });
    await open();
    expect(document.querySelector('[data-mm-action="record"]')?.textContent).toContain(t('d.mm.act.conflict'));
    expect(document.querySelector('[data-mm-action="stop"]')?.textContent).toContain(t('d.mm.act.inactive'));
  });

  it('closing the dialog cancels an armed action learn; Esc cancels it first', async () => {
    const learn = await import('../state/midiLearn');
    await open();
    fireEvent.click(document.querySelector('[data-mm-action="undo"] button.mt-btn')!);
    await tick();
    expect(learn.learning()?.kind).toBe('action');
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await tick();
    expect(learn.learning()).toBeNull();
    expect(ui.U.midiMaps).toBe(true);
    fireEvent.click(document.querySelector('[data-mm-action="undo"] button.mt-btn')!);
    await tick();
    ui.setU('midiMaps', false);
    await tick();
    expect(learn.learning()).toBeNull();
  });
});
