// The channel and sample windows share one header (FL's channel strip): the LED, pan, volume,
// pitch where there is one, and the mixer box with only the insert's number, the same box as the
// Channel Rack's and the Playlist's. The sample window picks a clip's length from a menu.
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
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
let A: typeof import('../state/actions');
let ui: typeof import('../state/ui');
let pat: typeof import('../state/pattern');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  A = await import('../state/actions');
  ui = await import('../state/ui');
  pat = await import('../state/pattern');
  if (!store.S.catalog) {
    store.setS('catalog', await mock.fxCatalog());
    await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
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

const audioClip = () => store.S.project.clips.find(c => c.kind === 'audio')!;
const synth = () => store.S.project.channels!.find(c => c.kind === 'synth')!;
const headLabels = (sel: string) => [...document.querySelectorAll(sel + ' .winhd .knob.hd .lab')].map(e => e.textContent?.toLowerCase());
/** The menu row whose label is `text` (its seconds follow it). */
const menuItem = (text: string) => [...document.querySelectorAll('.menu [role^=menuitem]')].find(e => { const l = (e.textContent ?? '').replace('✓', '').trim(); return l.startsWith(text) && /^\s*\d/.test(l.slice(text.length)); }) as HTMLElement | undefined;

describe('window headers', () => {
  it('a Playlist clip: pan, volume, pitch and a numbered mixer box in the header, not in the body', () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    expect(headLabels('.smpwin')).toEqual(['pan', 'vol', 'pitch']);
    const box = document.querySelector('.smpwin .winhd .cins')!;
    expect(box.textContent).toMatch(/^(—|M|\d+)$/);
    // the body has no level knobs of its own: they are in the header
    expect([...document.querySelectorAll('.smpwin .knob:not(.hd) .lab')].map(e => e.textContent).join(' ')).not.toMatch(/Vol|Pan/i);
    A.closeEditor(); settle();
  });

  it('a channel window: the LED mutes the channel from the header', async () => {
    const cw = await import('./ChannelWindow');
    cw.toggleChannelWindow(synth().id, true); settle();
    expect(headLabels('.chanwin')).toEqual(['pan', 'vol']);
    const led = document.querySelector('.chanwin .winhd .rkled') as HTMLElement;
    expect(synth().mute).toBe(false);
    fireEvent.pointerDown(led, { button: 0 }); settle();
    await syncEngine(mock, store, edit);
    expect(synth().mute).toBe(true);
    fireEvent.pointerDown(document.querySelector('.chanwin .winhd .rkled')!, { button: 0 }); settle();
    await syncEngine(mock, store, edit);
    expect(synth().mute).toBe(false);
    cw.closeChannelWindow(); settle();
  });
});

describe('the Length menu', () => {
  it('lists beats and bars with their seconds, and fits the clip to the one picked', async () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    fireEvent.click(document.querySelector('.smpwin .smplen')!); settle();
    const items = [...document.querySelectorAll('.menu .mi, .menu button')].map(e => e.textContent ?? '');
    expect(items.some(s => s.includes('1 beat'))).toBe(true);
    expect(items.some(s => s.includes('8 bars'))).toBe(true);
    expect(items.some(s => /\d+\.\d\d s/.test(s))).toBe(true);
    const LEN: [string, number][] = [['8 bars', 32], ['4 bars', 16], ['2 bars', 8], ['1 bar', 4], ['2 beats', 2], ['1 beat', 1]];
    // the longest length the clip can be stretched to (a ¼×–4× stretch)
    const [label, beats] = LEN.find(([l]) => menuItem(l) && menuItem(l)!.getAttribute('aria-disabled') !== 'true')!;
    fireEvent.click(menuItem(label)!); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().len).toBeCloseTo(beats, 6);
    expect(document.querySelector('.smpwin .smplen')!.textContent).toContain(label);
    A.closeEditor(); settle();
  });
});
