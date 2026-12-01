// The channel settings pages: Functions (every channel), the sampler's loop and its Envelope page
// per target. Each control writes the channel through a project op the engine validates the same
// way (lib/pattern.ts mirrors model.rs).
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type { Channel } from '../api/types';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

const ctx: unknown = new Proxy({}, {
  get(_t, k) {
    if (k === 'measureText') return function measure() { return { width: 0 }; };
    return function any() { return { addColorStop() {}, data: new Uint8ClampedArray(4) }; };
  },
  set: () => true,
});
beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = (() => ctx) as never;
  (globalThis as Record<string, unknown>).Path2D = class { moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} };
  (globalThis as Record<string, unknown>).ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
});

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let pat: typeof import('../state/pattern');
let A: typeof import('../state/actions');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  pat = await import('../state/pattern');
  A = await import('../state/actions');
  if (!store.S.catalog) {
    store.setS('catalog', await mock.fxCatalog());
    await syncEngine(mock, store, edit);
    pat.addSynth(null);
  }
  await syncEngine(mock, store, edit);
  ui.setU({ mixView: false, editor: null, menu: null, rackWin: null, plugs: [] });
  const { App } = await import('../App');
  document.body.innerHTML = '';
  render(() => <App />);
  settle();
}, 60_000);

const sampler = () => store.S.project.channels!.find(c => c.kind === 'sample') as Extract<Channel, { kind: 'sample' }>;
const synth = () => store.S.project.channels!.find(c => c.kind === 'synth')!;
const byText = (root: ParentNode, sel: string, text: string) => [...root.querySelectorAll<HTMLElement>(sel)].find(e => e.textContent?.trim().startsWith(text))!;
const sync = async () => { settle(); await syncEngine(mock, store, edit); settle(); };

describe('Functions', () => {
  it('a synth channel: mono, an arpeggio and a key range reach the engine', async () => {
    const cw = await import('./ChannelWindow');
    cw.toggleChannelWindow(synth().id, true); settle();
    const win = document.querySelector('.chanwin')!;
    fireEvent.click(byText(win, '.smptabs [role=tab]', 'Functions')); settle();
    fireEvent.click(byText(win, '.fnpage [role=radio]', 'Mono')); await sync();
    expect(synth().func?.mono).toBe(true);
    fireEvent.click(byText(win, '.fnpage [role=radio]', 'Up-down')); await sync();
    expect(synth().func?.arp.mode).toBe(3);
    const [lo] = win.querySelectorAll<HTMLSelectElement>('.fnpage select');
    fireEvent.change(lo, { target: { value: '48' } }); await sync();
    expect(synth().func?.keyLo).toBe(48);
    expect(synth().func?.keyHi).toBe(127);
    // the tab's light says something changes how the notes play
    expect(byText(win, '.smptabs [role=tab]', 'Functions').querySelector('.envdot.lit')).not.toBeNull();
    // an invalid range is refused like the engine refuses it
    await expect(mock.applyOps([{ op: 'putChannel', channel: { ...JSON.parse(JSON.stringify(synth())), func: { ...JSON.parse(JSON.stringify(synth().func)), keyLo: 90, keyHi: 10 } } }])).rejects.toThrow(/key range/);
    cw.closeChannelWindow(); settle();
  });
});

describe('the sampler', () => {
  it('Ping-pong loops the whole selected part; Once plays it once again', async () => {
    A.openSampleEditor({ kind: 'channel', id: sampler().id }); settle();
    const win = document.querySelector('.smpwin')!;
    fireEvent.click(byText(win, '.smprow [role=radio]', 'Ping-pong')); await sync();
    expect(sampler().sampler.loopMode).toBe(2);
    expect(sampler().sampler.loopStart).toBe(sampler().sampler.start);
    expect(sampler().sampler.loopEnd).toBe(sampler().sampler.end);
    expect(win.querySelector('[data-loop-handle="loopMove"]')).not.toBeNull();
    fireEvent.click(byText(win, '.smprow [role=radio]', 'Once')); await sync();
    expect(sampler().sampler.loopMode).toBe(0);
    expect(win.querySelector('[data-loop-handle]')).toBeNull();
    A.closeEditor(); settle();
  });

  it('the Envelope page: the filter type and a pitch envelope', async () => {
    A.openSampleEditor({ kind: 'channel', id: sampler().id }); settle();
    const win = document.querySelector('.smpwin')!;
    fireEvent.click(byText(win, '.smptabs [role=tab]', 'Envelope')); settle();
    fireEvent.click(byText(win, '.modtargets [role=tab]', 'Filter')); settle();
    fireEvent.click(byText(win, '.modfilter [role=radio]', 'Low pass')); await sync();
    expect(sampler().sampler.filterType).toBe(1);
    fireEvent.click(byText(win, '.modtargets [role=tab]', 'Pitch')); settle();
    fireEvent.click(byText(win, '.modenv .smptog', 'Envelope')); await sync();
    expect(sampler().sampler.pitchEnv?.on).toBe(true);
    fireEvent.click(byText(win, '.modlfo .smptog', 'LFO')); await sync();
    expect(sampler().sampler.pitchLfo?.on).toBe(true);
    A.closeEditor(); settle();
  });
});
