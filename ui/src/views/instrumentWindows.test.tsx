import { fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let pattern: typeof import('../state/pattern');
let automation: typeof import('../state/automation');

beforeEach(async () => {
  mock = await (await import('../api/backend')).getBackend() as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  pattern = await import('../state/pattern');
  automation = await import('../state/automation');
  await mock.projectOpen();
  await syncEngine(mock, store, edit);
  store.setS('catalog', await mock.fxCatalog());
  ui.setU({ channelWins: [], playing: false, plugsHidden: false });
}, 30000);

afterEach(async () => {
  automation.setBeatSourceForTests(null);
  (await import('../state/locate')).clearLocate();
  ui.setU({ channelWins: [], playing: false });
});

async function pair(add: () => void) {
  const { ChannelWindow, showChannelWindow } = await import('./ChannelWindow');
  render(() => <ChannelWindow />);
  const open = async () => {
    add();
    const id = ui.U.selCh!;
    await syncEngine(mock, store, edit);
    showChannelWindow(id);
    settle();
    const el = document.querySelector<HTMLElement>(`[data-channel-window="${id}"]`)!;
    return { id, el };
  };
  return [await open(), await open()];
}

it('records the same knob in two synth windows on separate targets within one wheel burst', async () => {
  const [a, b] = await pair(() => pattern.addSynth(null));
  store.setS('transport', { rec: true, recAutomation: true, recAutoLatch: false });
  ui.setU('playing', true);
  let beat = 2;
  automation.setBeatSourceForTests(() => beat);
  const dial = (el: HTMLElement) => el.querySelector<HTMLElement>('.syn-macro .dial')!;
  fireEvent.wheel(dial(a.el), { deltaY: -100 });
  beat = 3;
  fireEvent.wheel(dial(b.el), { deltaY: -100 });
  await vi.waitFor(() => expect(edit.inGesture()).toBe(false), { timeout: 3000 });
  await edit.settled();
  const recorded = (await mock.getState()).project.automations ?? [];
  const points = (id: number) => recorded.find(({ target: t }) => t.kind === 'synth' && t.chanId === id && t.param === 'macro1')?.points;
  expect(points(a.id)?.some(p => p.t === 2)).toBe(true);
  expect(points(b.id)?.some(p => p.t === 3)).toBe(true);
});

it('undoing a rapid static wheel edit affects only the second channel', async () => {
  const [a, b] = await pair(() => pattern.addSynth(null));
  const values = async () => (await mock.getState()).project.channels!.flatMap(c =>
    c.kind === 'synth' && (c.id === a.id || c.id === b.id) ? [c.synth.params.macro1] : []);
  const before = await values();
  for (const w of [a, b]) fireEvent.wheel(w.el.querySelector('.syn-macro .dial')!, { deltaY: -100 });
  edit.endWheelGestures();
  await edit.settled();
  const changed = await values();
  expect(changed[0]).not.toBe(before[0]);
  expect(changed[1]).not.toBe(before[1]);
  await (await import('../state/actions')).undo();
  expect(await values()).toEqual([changed[0], before[1]]);
});

it('keeps Synth tabs and preset browsers independent and locates only the requested channel', async () => {
  const [a, b] = await pair(() => pattern.addSynth(null));
  for (const pane of ['.amp', '.lfo-quick']) {
    fireEvent.click(a.el.querySelector(pane + ' .syn-mini-tabs button:last-child')!);
    settle();
    expect(a.el.querySelector(pane + ' .syn-mini-tabs button:last-child.on')).toBeTruthy();
    expect(b.el.querySelector(pane + ' .syn-mini-tabs button:first-child.on')).toBeTruthy();
  }
  fireEvent.click(a.el.querySelector('.syn-tabs button:nth-child(2)')!);
  settle();
  expect(a.el.querySelector('.syn-tabs .on')?.textContent).toBe('MOD');
  expect(b.el.querySelector('.syn-tabs .on')?.textContent).toBe('OSC');
  for (const w of [a, b]) fireEvent.click(w.el.querySelector('.syn-preset .name')!);
  settle();
  expect(a.el.querySelector('.synb')).toBeTruthy();
  expect(b.el.querySelector('.synb')).toBeTruthy();
  const target = { kind: 'synth' as const, chanId: a.id, param: 'fx_reverb' };
  (await import('../state/locateSurface')).openLocateSurface(target);
  (await import('../state/locate')).pulseLocate(target);
  settle();
  expect(a.el.querySelector('.syn-tabs .on')?.textContent).toBe('FX');
  expect(a.el.querySelector('.loc-pulse')).toBeTruthy();
  expect(b.el.querySelector('.synb')).toBeTruthy();
});

it('keeps Hybrid views and preset search focus local to the clicked window', async () => {
  const [a, b] = await pair(() => pattern.addHybrid(null));
  fireEvent.click(b.el.querySelector('.hyb-views button:last-child')!);
  settle();
  expect(b.el.querySelector('.hyb-edit')).toBeTruthy();
  expect(a.el.querySelector('.hyb-play')).toBeTruthy();
  fireEvent.click(b.el.querySelector('.hyb-top .name')!);
  settle();
  await vi.waitFor(() => expect(document.activeElement).toBe(b.el.querySelector('.hyb-browse input')));
});

it('returns only the located Keys window to its face', async () => {
  const [a, b] = await pair(() => pattern.addKeys());
  for (const w of [a, b]) fireEvent.click(w.el.querySelector('.kbrowsebtn')!);
  settle();
  expect(a.el.querySelector('.klib')).toBeTruthy();
  expect(b.el.querySelector('.klib')).toBeTruthy();
  await vi.waitFor(() => expect(b.el.querySelector('.kchip:nth-child(2)')).toBeTruthy());
  fireEvent.click(b.el.querySelector('.kchip:nth-child(2)')!);
  settle();
  expect(a.el.querySelector('.kchip:first-child.on')).toBeTruthy();
  expect(b.el.querySelector('.kchip:nth-child(2).on')).toBeTruthy();
  const target = { kind: 'keys' as const, chanId: a.id, param: 'release' as const };
  (await import('../state/locateSurface')).openLocateSurface(target);
  (await import('../state/locate')).pulseLocate(target);
  settle();
  expect(a.el.querySelector('.kface .loc-pulse')).toBeTruthy();
  expect(b.el.querySelector('.klib')).toBeTruthy();
});
