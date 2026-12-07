// The channel and sample windows share one header (FL's channel strip): the LED, pan, volume,
// pitch where there is one, and the mixer box with only the insert's number, the same box as the
// Channel Rack's and the Playlist's. The sample window picks a clip's length from a menu.
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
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

describe('one window for a sample, from the Playlist or the Channel Rack', () => {
  const tabs = () => [...document.querySelectorAll('.smpwin .smptabs [role=tab]')].map(e => e.textContent?.trim());

  it('a clip has the Sample page; Play from notes makes a Channel Rack sampler of it and shows it here', async () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    // one page, so no tab row; and nothing that only adds an effect to the mixer
    expect(tabs()).toEqual([]);
    expect(document.querySelector('.smpwin')!.textContent).not.toContain('Pitch Correct');
    expect(document.querySelector('.smpwin .smpwavebox')).not.toBeNull();
    const before = store.S.project.channels!.length;
    fireEvent.click(document.querySelector<HTMLElement>('.smpwin [data-to-sampler]')!);
    await new Promise(r => setTimeout(r, 300)); settle();
    await syncEngine(mock, store, edit); settle();
    expect(store.S.project.channels!.length).toBe(before + 1);
    expect(ui.U.editor?.kind).toBe('channel');
    expect(tabs()).toEqual(['Sample', 'Shape', 'Slice', 'Functions']);
    expect(document.querySelector('.smpwin [data-to-sampler]')).toBeNull();
    // how a held key plays it: one line of three choices
    expect(document.querySelectorAll('.smpwin .smpplay [role=radio]').length).toBe(3);
    A.closeEditor(); settle();
  });

  it('a clip has the polarity button of a sampler; a sampler made of it keeps the setting', async () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    const btn = () => document.querySelector<HTMLElement>('.smpwin .wtools [data-polarity]')!;
    expect(btn().getAttribute('aria-pressed')).toBe('false');
    fireEvent.click(btn()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(audioClip().polarity).toBe(true);
    expect(btn().getAttribute('aria-pressed')).toBe('true');
    const made = await mock.clipSample(audioClip().id);
    expect(made.sampler.polarity).toBe(true);
    await syncEngine(mock, store, edit); settle();
    fireEvent.click(btn()); settle();
    await syncEngine(mock, store, edit);
    // off is the default: the field is gone, as the engine writes it
    expect(audioClip().polarity ?? false).toBe(false);
    A.closeEditor(); settle();
  });

  it('a clip has the LED of the channel strip: it mutes the clip', async () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    const led = () => document.querySelector<HTMLElement>('.smpwin .winhd [data-clip-led]')!;
    expect(led().classList.contains('on')).toBe(true);
    fireEvent.pointerDown(led(), { button: 0 }); settle();
    await syncEngine(mock, store, edit); settle();
    expect(audioClip().muted).toBe(true);
    expect(led().classList.contains('on')).toBe(false);
    fireEvent.pointerDown(led(), { button: 0 }); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().muted).toBe(false);
    A.closeEditor(); settle();
  });

  it('the Length menu starts with As recorded, like the one of a sampler', async () => {
    edit.commit([{ op: 'putClips', clips: [{ ...store.plain(audioClip()), stretch: 1, offset: 0, len: 3, warp: undefined }] }], 'test'); settle();
    await syncEngine(mock, store, edit);
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    expect(document.querySelector('.smpwin .smplen')!.textContent).toContain('As recorded');
    fireEvent.click(document.querySelector('.smpwin .smplen')!); settle();
    expect(menuItem('As recorded')).toBeDefined();
    fireEvent.click(menuItem('1 bar')!); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().len).toBeCloseTo(4, 6);
    fireEvent.click(document.querySelector('.smpwin .smplen')!); settle();
    fireEvent.click(menuItem('As recorded')!); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().len).toBeCloseTo(3, 6);
    expect(audioClip().stretch ?? 1).toBeCloseTo(1, 6);
    A.closeEditor(); settle();
  });
});

describe('the Quick buttons of a clip', () => {
  const quick = (text: string) => [...document.querySelectorAll('.smpwin .smpquick .shq')].find(e => e.textContent === text) as HTMLElement;
  const put = async (patch: Record<string, unknown>) => {
    edit.commit([{ op: 'putClips', clips: [{ ...store.plain(audioClip()), ...patch }] }], 'test'); settle();
    await syncEngine(mock, store, edit);
  };

  it('No clicks is a toggle: a second click takes the fades off again', async () => {
    await put({ fadeIn: 0, fadeOut: 0 });
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    fireEvent.click(quick('No clicks')); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().fadeIn).toBeGreaterThan(0);
    expect(audioClip().fadeOut).toBeGreaterThan(0);
    expect(quick('No clicks').getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(quick('No clicks')); settle();
    await syncEngine(mock, store, edit);
    expect(audioClip().fadeIn).toBe(0);
    expect(audioClip().fadeOut).toBe(0);
    expect(quick('No clicks').getAttribute('aria-pressed')).toBe('false');
    A.closeEditor(); settle();
  });

  it('Fit names the nearest whole length; a second click gives the clip its own length back', async () => {
    await put({ stretch: 1, offset: 0, len: 3.5, warp: undefined });
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    const fit = () => document.querySelector<HTMLElement>('.smpwin [data-quick="b.q.bar"]')!;
    expect(fit().textContent).toBe('Fit to 1 bar');
    expect(fit().getAttribute('aria-disabled')).toBeNull();
    fireEvent.click(fit()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(audioClip().len).toBeCloseTo(4, 6);
    expect(fit().getAttribute('aria-pressed')).toBe('true');
    // fitted, it still names the length it was fitted to
    expect(fit().textContent).toBe('Fit to 1 bar');
    fireEvent.click(fit()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(audioClip().len).toBeCloseTo(3.5, 6);
    expect(audioClip().stretch ?? 1).toBeCloseTo(1, 6);
    A.closeEditor(); settle();
  });

  it('Fit is offered for any length: bars for a long clip, a fraction of a beat for a short hit', async () => {
    const fit = () => document.querySelector<HTMLElement>('.smpwin [data-quick="b.q.bar"]')!;
    await put({ stretch: 1, offset: 0, len: 15, warp: undefined });
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    expect(fit().textContent).toBe('Fit to 4 bars');
    expect(fit().getAttribute('aria-disabled')).toBeNull();
    A.closeEditor(); settle();
    await put({ stretch: 1, offset: 0, len: 0.2, warp: undefined });
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    expect(fit().textContent).toBe('Fit to 1/4 beat');
    expect(fit().getAttribute('aria-disabled')).toBeNull();
    fireEvent.click(fit()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(audioClip().len).toBeCloseTo(0.25, 6);
    A.closeEditor(); settle();
  });
});

describe('the key of the sample on the keyboard', () => {
  it('a quiet dot marks it on the nearest key; a click on its name makes that key the root', async () => {
    await mock.importAudio({ paths: ['C:/Music/Loops/Guitar loop 120bpm Gmin.wav'], track: 1, beat: 0 });
    await syncEngine(mock, store, edit);
    const src = store.S.project.sources.find(s => s.name.startsWith('Guitar loop'))!;
    const clip = () => store.S.project.clips.find(c => c.kind === 'audio' && c.ref === src.id)!;
    A.openSampleEditor({ kind: 'clip', id: clip().id }); settle();
    await new Promise(r => setTimeout(r, 400)); settle();
    const chip = () => document.querySelector<HTMLElement>('.smpwin [data-sample-key]')!;
    expect(chip().textContent).toContain('G minor');
    // the root is C4 (MIDI 60): the nearest G is the one below it
    const dot = document.querySelector<HTMLElement>('.smpwin .pkeys .hint')!;
    expect(dot).not.toBeNull();
    expect(dot.title).toContain('G minor');
    fireEvent.click(chip()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(clip().root).toBe(55);
    // the root is the key now: nothing left to suggest
    expect(document.querySelector('.smpwin .pkeys .hint')).toBeNull();
    expect(chip().hasAttribute('disabled')).toBe(true);
    A.closeEditor(); settle();
  });
});

describe('the Fades and Envelope knobs', () => {
  const labels = (row: string) => [...document.querySelectorAll('.smpwin [data-' + row + '-row] .knob .lab')].map(e => e.textContent?.toLowerCase());

  it('both windows have Fade in and Fade out; a sampler adds the note envelope, shown once its switch is on', async () => {
    A.openSampleEditor({ kind: 'clip', id: audioClip().id }); settle();
    expect(labels('fades')).toEqual(['fade in', 'fade out']);
    // a clip has no notes: no envelope
    expect(document.querySelector('.smpwin [data-envelope-row]')).toBeNull();
    A.closeEditor(); settle();

    const made = await pat.samplerFromClip(audioClip().id);
    await syncEngine(mock, store, edit); settle();
    A.openSampleEditor({ kind: 'channel', id: made! }); settle();
    expect(labels('fades')).toEqual(['fade in', 'fade out']);
    // off, the envelope is only its switch: no dimmed knobs, and no Keep its pitch until a Length is picked
    const sw = () => document.querySelector<HTMLElement>('.smpwin [data-envelope-switch]')!;
    const ch = () => store.S.project.channels!.find(c => c.id === made) as Extract<import('../api/types').Channel, { kind: 'sample' }>;
    expect(sw().getAttribute('aria-pressed')).toBe('false');
    expect(document.querySelector('.smpwin [data-envelope-row]')).toBeNull();
    expect(document.querySelector('.smpwin .smpfit .smpchk')).toBeNull();
    fireEvent.click(sw()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(ch().sampler.env).toBe(true);
    expect(sw().getAttribute('aria-pressed')).toBe('true');
    expect(labels('envelope')).toEqual(['delay', 'attack', 'hold', 'decay', 'sustain', 'release']);
    A.closeEditor(); settle();
  });
});

describe('a comp clip in the sample window', () => {
  /** A two-take comp of the vocal on its own clip: take A plays the first half, take B the second. */
  async function makeComp() {
    const src = audioClip().ref, n = store.S.project.nextId;
    const comp = { id: n, name: 'Lead comp', xfade: 0.01,
      takes: [{ id: n + 1, name: 'Take A', ref: src, start: 0, len: 4, offset: 0 }, { id: n + 2, name: 'Take B', ref: src, start: 0, len: 4, offset: 0 }],
      regions: [{ take: n + 1, from: 0, to: 2 }, { take: n + 2, from: 2, to: 4 }] };
    const clip = { id: n + 3, track: 0, start: 64, len: 4, offset: 0, kind: 'comp' as const, ref: n, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false };
    edit.commit([{ op: 'putComp', comp }, { op: 'putClips', clips: [clip] }], 'test');
    await syncEngine(mock, store, edit); settle();
    return { compId: n, takeB: n + 2, clipId: n + 3 };
  }
  const compClip = (id: number) => store.S.project.clips.find(c => c.id === id)!;

  it('shows the take it was opened on, with the clip’s level, pan and mixer box in the header', async () => {
    const { clipId, takeB } = await makeComp();
    A.openEditor(clipId, takeB); settle();
    expect(document.querySelector('.smpwin .winhd .title')!.textContent).toBe('Lead comp');
    expect(headLabels('.smpwin')).toEqual(['pan', 'vol']);
    expect(document.querySelector('.smpwin .winhd .cins')).not.toBeNull();
    const pick = document.querySelector<HTMLSelectElement>('.smpwin [data-comp-takes] select')!;
    expect([...pick.options].map(o => o.textContent)).toEqual(['Take A', 'Take B']);
    expect(pick.value).toBe(String(takeB));
    // nothing a comp does not play: no pitch, length, reverse or keyboard
    expect(document.querySelector('.smpwin .smplen, .smpwin .wtools, .smpwin .pkhead')).toBeNull();
    // a fade knob edits the clip
    expect(document.querySelectorAll('.smpwin [data-fades-row] .knob').length).toBe(2);
    // a click on the waveform plays the take's own part of its recording, not the whole file
    const spy = vi.spyOn(mock, 'previewSource');
    fireEvent.pointerDown(document.querySelector('.smpwin .smpwave')!, { button: 0 }); settle();
    const spb = 60 / store.S.project.bpm;
    expect(spy).toHaveBeenCalledWith(audioClip().ref, [0, 4 * spb]);
    spy.mockRestore();
    A.closeEditor(); settle();
  });

  it('Whole take makes the take shown play over the whole clip', async () => {
    const { clipId, compId, takeB } = await makeComp();
    A.openEditor(clipId, takeB); settle();
    const btn = () => document.querySelector<HTMLButtonElement>('.smpwin [data-whole-take]')!;
    expect(btn().disabled).toBe(false);
    fireEvent.click(btn()); settle();
    await syncEngine(mock, store, edit); settle();
    expect(store.S.project.comps!.find(c => c.id === compId)!.regions.map(r => r.take)).toEqual([takeB]);
    expect(btn().disabled).toBe(true);
    A.closeEditor(); settle();
  });

  it('routes the clip to a mixer insert like an audio clip', async () => {
    const { clipId } = await makeComp();
    A.openEditor(clipId); settle();
    const ins = store.S.project.inserts.find(m => m.id !== 0)!;
    edit.commit([{ op: 'putClips', clips: [{ ...store.plain(compClip(clipId)), insert: ins.id }] }], 'test');
    await syncEngine(mock, store, edit); settle();
    expect(document.querySelector('.smpwin .winhd .cins')!.textContent).toBe(String(store.S.project.inserts.indexOf(ins)));
    A.closeEditor(); settle();
  });

  it('Flatten turns the window into the audio clip’s full editor', async () => {
    const { clipId } = await makeComp();
    A.openEditor(clipId); settle();
    fireEvent.click(document.querySelector<HTMLElement>('.smpwin [data-flatten]')!);
    await new Promise(r => setTimeout(r, 50));
    await syncEngine(mock, store, edit); settle();
    expect(compClip(clipId).kind).toBe('audio');
    expect(ui.U.editor?.id).toBe(clipId);
    expect(document.querySelector('.smpwin [data-to-sampler]')).not.toBeNull();
    A.closeEditor(); settle();
  });
});
