// @vitest-environment jsdom
// The EQ band bank beside the graph: the OUT strip and one strip per band, an off band's greyed
// strip and a cut's gain-less fader, clicking a strip selects the band, dragging a fader commits
// the gain and wakes an off band, a wheel notch steps half a decibel, the shape button opens the
// band menu whose chips re-shape the band, and an EQ with no bands still shows the OUT strip.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../api/mock';
import type { EqBand, Fx } from '../../api/types';
import { BTYPE_LABEL } from '../../lib/eq';
import { t as tr } from '../../lib/i18n';
import { newFx } from '../../lib/presets';
import { nextTask, settle } from '../../test/settle';
import { resetDblCheck } from '../../ui/drag';

let mock: MockBackend;
let store: typeof import('../../state/store');
let edit: typeof import('../../state/edit');
let ui: typeof import('../../state/ui');

const FXID = 502;
const band = (on: boolean, type: EqBand['type'], f: number, g = 0): EqBand =>
  ({ on, type, f, g, q: type === 'peak' ? 1 : 0.71, slope: 12, place: 'stereo' });
const BANDS = [band(false, 'lowcut', 30), band(true, 'peak', 1000), band(false, 'lowshelf', 90)];
const fx = () => store.S.project.inserts[1]!.fx.find(f => f.id === FXID)!;

/** Waits until a macrotask passed and the edit queue answered everything (bounded). */
const tick = async () => {
  await vi.waitFor(async () => { await nextTask(); await edit.settled(); settle(); }, { timeout: 5000, interval: 25 });
};
const engineFx = async () =>
  ((await mock.getState()).project.inserts.find(m => m.id === 1)!.fx.find(f => f.id === FXID))!;

let EqStrips: typeof import('./eqStrips').EqStrips;
const open = async (bands: EqBand[] = BANDS) => {
  cleanup();
  const f = newFx(store.S.catalog!, FXID, 'eq', store.S.project.bpm);
  await mock.applyOps([{ op: 'putFx', insertId: 1, fx: { ...f, bands } as Fx }]);
  store.replaceState(await mock.getState());
  settle();
  render(() => <EqStrips fx={fx()} />);
  settle();
};

const strip = (i: number) => document.querySelector(`[data-band="${i}"]`) as HTMLElement;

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
  ({ EqStrips } = await import('./eqStrips'));
});

describe('EqStrips', () => {
  it('the bank shows the OUT strip and one strip per band, with the FREQ / BW row labels', async () => {
    await open();
    expect(document.querySelectorAll('.eqstrip').length).toBe(4);
    expect(document.querySelector('.eqout .outlab')!.textContent).toBe('OUT');
    expect([...document.querySelectorAll('[data-band]')].map(e => e.getAttribute('data-band'))).toEqual(['0', '1', '2']);
    expect([...document.querySelectorAll('.eqrowlab span')].map(e => e.textContent)).toEqual(['FREQ', 'BW']);
  });

  it('a switched-off band sits greyed in its strip; a cut\u2019s fader has no gain to set', async () => {
    await open();
    expect(strip(0).classList.contains('off')).toBe(true);
    expect(strip(1).classList.contains('off')).toBe(false);
    const faderOf = (i: number) => strip(i).querySelector('.eqfader') as HTMLElement;
    expect(faderOf(0).classList.contains('dis')).toBe(true);
    expect(faderOf(0).title).toContain(tr('c.eq.noGain', { type: BTYPE_LABEL.lowcut }));
    expect(faderOf(1).classList.contains('dis')).toBe(false);
    expect(faderOf(1).title).toContain('Gain ·');
  });

  it('clicking a strip selects that band', async () => {
    await open();
    fireEvent.pointerDown(strip(2), { button: 0 });
    settle();
    expect(ui.U.eqSel[FXID]).toBe(2);
  });

  it('dragging a gain fader commits the new gain and wakes an off band', async () => {
    await open();
    const fader = strip(2).querySelector('.eqfader') as HTMLElement;
    // jsdom has no layout: the fader slot measures 0, so the drag travels over a 40 px scale
    // (60 dB over 40 px): 15 px up = +22.5 dB
    fireEvent.pointerDown(fader, { button: 0, clientY: 100 });
    fireEvent.pointerMove(window, { clientY: 85 });
    fireEvent.pointerUp(window, {});
    await tick();
    const b = (await engineFx()).bands![2];
    expect(b.g).toBeCloseTo(22.5, 1);
    expect(b.on).toBe(true);
  });

  it('a wheel notch on the gain fader steps half a decibel', async () => {
    await open();
    fireEvent.wheel(strip(1).querySelector('.eqfader') as HTMLElement, { deltaY: -100 });
    edit.endWheelGestures(); // Flush the buffered wheel edit before checking engine state.
    await tick();
    expect((await engineFx()).bands![1].g).toBeCloseTo(0.5, 6);

  });

  it('the shape button opens the band\u2019s menu; picking a chip re-shapes the band', async () => {
    await open();
    fireEvent.pointerDown(strip(0).querySelector('.eqshape') as HTMLElement, { button: 0 });
    fireEvent.pointerUp(window, {});
    settle();
    const shape = ui.U.menu!.items.find(i => i.t === 'chips' && i.label === tr('c.eq.shape')) as { options: string[]; pick: (k: number) => void };
    expect(shape.options).toEqual(['Bell', 'Lo shelf', 'Hi shelf', 'Lo cut']);
    // the menu titles the band by number and frequency
    expect((ui.U.menu!.items[0] as { label: string }).label).toBe('Band 1 · 30 Hz');
    shape.pick(2); // Hi shelf
    await tick();
    const b = (await engineFx()).bands![0];
    expect(b.type).toBe('highshelf');
    expect(b.on).toBe(true);
  });

  it('an EQ with no bands renders just the OUT strip', async () => {
    await open([]);
    expect(document.querySelectorAll('.eqstrip').length).toBe(1);
    expect(document.querySelector('.eqout')).toBeTruthy();
    expect(document.querySelector('[data-band]')).toBeNull();
  });
});
