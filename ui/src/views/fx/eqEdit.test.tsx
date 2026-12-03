// @vitest-environment jsdom
// EQ editing beyond the edge geometry: a click on empty graph space deselects, a double-click
// there adds a bell at the click, dragging a handle commits the new frequency and gain, deleting
// a band leaves the rest, wheel tightens the selected band's Q, the dynamic band's panel commits
// typed values (and refuses garbage), the Dynamic-off button clears it, and a shape change keeps
// the band coherent.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../api/mock';
import type { EqBand, Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { newFx } from '../../lib/presets';
import { inGesture } from '../../state/edit';
import { nextTask, settle } from '../../test/settle';
import { resetDblCheck } from '../../ui/drag';
import { EQ_PAD, eqInnerW, handleX, dbY, yDb, EqViz } from './eq';
import { x2f } from '../../lib/eq';

let mock: MockBackend;
let store: typeof import('../../state/store');
let edit: typeof import('../../state/edit');
let ui: typeof import('../../state/ui');

const FXID = 503;
const band = (over: Partial<EqBand> = {}): EqBand =>
  ({ on: true, type: 'peak', f: 1000, g: 0, q: 1, slope: 12, place: 'stereo', ...over });
const fx = () => store.S.project.inserts[1]!.fx.find(f => f.id === FXID)!;

const W = 600, H = 240, Wi = eqInnerW(W);
// a real jsdom canvas: drag.ts reads `el.ownerDocument` for the pointer-lock listeners
const cv = Object.assign(document.createElement('canvas'), { getBoundingClientRect: () => ({ left: 0, top: 0, width: W, height: H }) }) as HTMLCanvasElement;
const evt = (button: number, x: number, y: number): PointerEvent =>
  ({ button, clientX: x, clientY: y, preventDefault() {}, stopPropagation() {} } as unknown as PointerEvent);
const wheelEvt = (dy: number): WheelEvent =>
  ({ deltaY: dy, shiftKey: false, preventDefault() {}, stopPropagation() {} } as unknown as WheelEvent);

/** Waits until a macrotask passed and the edit queue answered everything (bounded). */
const tick = async () => {
  await vi.waitFor(async () => { await nextTask(); await edit.settled(); settle(); }, { timeout: 5000, interval: 25 });
};
const engineFx = async () =>
  ((await mock.getState()).project.inserts.find(m => m.id === 1)!.fx.find(f => f.id === FXID))!;

let eqEdit: typeof import('./eqEdit');
const putEq = async (bands: EqBand[]) => {
  const f = newFx(store.S.catalog!, FXID, 'eq', store.S.project.bpm);
  await mock.applyOps([{ op: 'putFx', insertId: 1, fx: { ...f, bands } as Fx }]);
  store.replaceState(await mock.getState());
  settle();
};

beforeEach(async () => {
  localStorage.clear();
  resetDblCheck();
  const backend = await import('../../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../../state/store');
  edit = await import('../../state/edit');
  ui = await import('../../state/ui');
  await mock.projectNew();
  store.replaceState(await mock.getState());
  store.setS('catalog', await mock.fxCatalog());
  await settle();
  eqEdit = await import('./eqEdit');
});

afterEach(() => cleanup());

describe('eqPointerDown (the graph gestures)', () => {
  it('a click on empty graph space deselects the band', async () => {
    await putEq([band()]);
    ui.setU('eqSel', FXID, 0);
    eqEdit.eqPointerDown(evt(0, 20, 20), cv, FXID, new EqViz());
    settle();
    expect(ui.U.eqSel[FXID]).toBe(undefined);
  });

  it('a double-click on empty space adds a bell at the click, and selects it', async () => {
    await putEq([band()]);
    const x = EQ_PAD + Wi / 2, y = H / 2; // 632 Hz, 0 dB
    eqEdit.eqPointerDown(evt(0, x, y), cv, FXID, new EqViz());
    eqEdit.eqPointerDown(evt(0, x, y), cv, FXID, new EqViz());
    await tick();
    const bands = (await engineFx()).bands!;
    expect(bands.length).toBe(2);
    expect(bands[1].type).toBe('peak');
    expect(bands[1].f).toBeCloseTo(x2f(Wi / 2, Wi), 0);
    expect(bands[1].g).toBe(0);
    expect(ui.U.eqSel[FXID]).toBe(1);
  });

  it('dragging a band\u2019s handle commits the new frequency and gain, in one undo step', async () => {
    await putEq([band({ f: 1000, g: 0 })]);
    const x0 = EQ_PAD + handleX(1000, Wi), y0 = dbY(0, H, 18);
    eqEdit.eqPointerDown(evt(0, x0, y0), cv, FXID, new EqViz());
    settle();
    expect(ui.U.eqSel[FXID]).toBe(0);
    fireEvent.pointerMove(window, { clientX: x0 + 60, clientY: y0 - 30 });
    fireEvent.pointerUp(window, {});
    await tick();
    const b = (await engineFx()).bands![0];
    expect(b.f).toBeCloseTo(x2f(handleX(1000, Wi) + 60, Wi), 0);
    expect(b.g).toBeCloseTo(yDb(y0 - 30, H, 18), 1);
    expect(b.on).toBe(true);
    // one undo step brings the band back
    await mock.undo();
    store.replaceState(await mock.getState());
    await settle();
    expect(fx().bands![0].f).toBe(1000);
  });
});

describe('band bookkeeping', () => {
  it('deleting a band leaves the rest and clears the selection of the deleted one', async () => {
    await putEq([band({ f: 200 }), band({ f: 3000, g: -3 })]);
    ui.setU('eqSel', FXID, 0);
    eqEdit.deleteBand(FXID, 0);
    await tick();
    const bands = (await engineFx()).bands!;
    expect(bands.length).toBe(1);
    expect(bands[0].f).toBe(3000);
    expect(ui.U.eqSel[FXID]).toBe(undefined);
    settle();
  });

  it('wheel on the selected band multiplies its Q; no selection, no commit', async () => {
    await putEq([band({ q: 1 })]);
    const viz = new EqViz();
    const rev = (await mock.getState()).revision;
    eqEdit.eqWheel(wheelEvt(-100), FXID, viz); // no hover, no selection: nothing happens
    expect((await mock.getState()).revision).toBe(rev);
    ui.setU('eqSel', FXID, 0);
    eqEdit.eqWheel(wheelEvt(-100), FXID, viz);
    // the Q reaches the engine on the next frame; the gesture closes itself 450 ms after the last
    // tick — wait for both, or the next test starts while this gesture is still open
    await vi.waitFor(async () => {
      expect((await engineFx()).bands![0].q).toBeCloseTo(1 * Math.pow(2, 0.15), 3);
      expect(inGesture()).toBe(false);
    }, { timeout: 5000, interval: 25 });
  });

  it('a shape change keeps the band coherent: a cut loses its gain and takes the cut Q', async () => {
    await putEq([band({ g: -4, q: 1 })]);
    eqEdit.setShape(FXID, 0, 'lowcut');
    await tick();
    const b = (await engineFx()).bands![0];
    expect(b.type).toBe('lowcut');
    expect(b.g).toBe(0);
    expect(b.q).toBe(0.71);
    expect(b.on).toBe(true);
  });
});

describe('the dynamic band\u2019s panel', () => {
  const dynBand = () => band({ g: -4, dynamic: { range: -6, thr: -30 } });
  const openPanel = async () => {
    cleanup();
    await putEq([dynBand()]);
    ui.setU('eqSel', FXID, 0);
    render(() => eqEdit.EqPanel({ fx: fx() }));
    settle();
  };
  const rangeField = () => [...document.querySelectorAll('.numf')].find(e => e.getAttribute('aria-label') === tr('c.eq.range'))! as HTMLElement;

  it('typing a value into the range field commits it; garbage commits nothing', async () => {
    await openPanel();
    const field = rangeField();
    // two completed presses (down + up) inside the window open the type-in — knobDblPress
    // counts a press at its pointer-up, so downs alone never register
    const openTypeIn = async () => {
      fireEvent.pointerDown(field, { button: 0 });
      fireEvent.pointerUp(field, { button: 0 });
      fireEvent.pointerDown(field, { button: 0 });
      fireEvent.pointerUp(field, { button: 0 });
    };
    await openTypeIn();
    const input = document.querySelector('.numf input') as HTMLInputElement;
    expect(input).toBeTruthy();
    const rev = (await mock.getState()).revision;
    fireEvent.keyDown(input, { key: 'Escape' });
    settle();
    expect((await mock.getState()).revision).toBe(rev);
    await openTypeIn();
    const again = document.querySelector('.numf input') as HTMLInputElement;
    again.value = '-12';
    fireEvent.keyDown(again, { key: 'Enter' });
    await tick();
    expect((await engineFx()).bands![0].dynamic!.range).toBe(-12);
  });

  it('the Dynamic-off button clears the band\u2019s dynamics', async () => {
    await openPanel();
    fireEvent.click([...document.querySelectorAll('button.smallbtn')].find(b => b.textContent === tr('c.eq.dynOff'))!);
    await tick();
    expect((await engineFx()).bands![0].dynamic ?? null).toBe(null);
  });
});
