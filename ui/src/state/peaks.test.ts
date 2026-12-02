import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Clip } from '../api/types';
import type { MockBackend } from '../api/mock';

// A waveform request that fails once (engine busy, file briefly locked) must not leave the clip
// without a waveform until the project is reopened; one that keeps failing must not hit the
// backend on every redraw either.
beforeAll(() => {
  const noop = () => {};
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout: (f: () => void, ms?: number) => setTimeout(f, ms) });
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
});

let mock: MockBackend;
let P: typeof import('./peaks');
const PK = new Float32Array([-0.5, 0.5, -0.25, 0.25]);
const flush = async () => { for (let i = 0; i < 5; i++) await Promise.resolve(); };
/** n MiB of peaks, tagged with the id at index 0. */
const peaksOf = (id: number, mib: number) => {
  const p = new Float32Array((mib * 1024 * 1024) / 4);
  p[0] = id;
  return p;
};

beforeEach(async () => {
  vi.resetModules();
  vi.useFakeTimers();
  vi.spyOn(console, 'warn').mockImplementation(() => {});
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  P = await import('./peaks');
});
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

describe('waveform peaks after a failed request', () => {
  it('a source that fails once is asked again after a short pause and then drawn', async () => {
    const spy = vi.spyOn(mock, 'sourcePeaks').mockRejectedValueOnce(new Error('busy')).mockResolvedValue(PK);
    expect(P.getPeaks(7)).toBeNull();
    await flush();
    expect(spy).toHaveBeenCalledTimes(1);
    // redraws during the pause do not ask again
    for (let i = 0; i < 50; i++) expect(P.getPeaks(7)).toBeNull();
    expect(spy).toHaveBeenCalledTimes(1);
    // the pause ending wakes the canvases, whose next redraw retries
    const v = P.peaksVersion();
    await vi.advanceTimersByTimeAsync(P.retryDelay(1));
    expect(P.peaksVersion()).toBeGreaterThan(v);
    expect(P.getPeaks(7)).toBeNull();
    await flush();
    expect(spy).toHaveBeenCalledTimes(2);
    expect(P.getPeaks(7)).toBe(PK);
  });

  it('a source that stays broken is asked a bounded number of times, and again once relinked', async () => {
    const spy = vi.spyOn(mock, 'sourcePeaks').mockRejectedValue(new Error('unreadable'));
    for (let t = 0; t < 400; t++) {
      P.getPeaks(9);
      await vi.advanceTimersByTimeAsync(500);
    }
    expect(spy).toHaveBeenCalledTimes(P.RETRY_ATTEMPTS);
    // relinking the source starts over
    spy.mockResolvedValue(PK);
    P.dropSourcePeaks(9);
    P.getPeaks(9);
    await flush();
    expect(P.getPeaks(9)).toBe(PK);
  });

  it('a tuned clip whose render fails once is rendered again, not shown as current', async () => {
    const clip = { id: 3, ref: 7, norm: false, rev: false, tune: { notes: [{ shift: 1 }] } } as unknown as Clip;
    vi.spyOn(mock, 'sourcePeaks').mockResolvedValue(new Float32Array(4));
    const spy = vi.spyOn(mock, 'clipPeaks').mockRejectedValueOnce(new Error('render failed')).mockResolvedValue(PK);
    P.getClipPeaks(clip);
    await vi.advanceTimersByTimeAsync(100);
    expect(spy).toHaveBeenCalledTimes(1);
    expect(P.clipPeaksPending(clip)).toBe(true);
    expect(P.getClipPeaks(clip)).not.toBe(PK);
    await vi.advanceTimersByTimeAsync(P.retryDelay(1) + 10);
    expect(spy).toHaveBeenCalledTimes(2);
    expect(P.getClipPeaks(clip)).toBe(PK);
    expect(P.clipPeaksPending(clip)).toBe(false);
  });

  it('a tuned clip whose render keeps failing gives up, falls back to the source and stops looking busy', async () => {
    const clip = { id: 4, ref: 8, norm: false, rev: false, tune: { notes: [{ shift: 2 }] } } as unknown as Clip;
    const src = new Float32Array([-1, 1]);
    vi.spyOn(mock, 'sourcePeaks').mockResolvedValue(src);
    const spy = vi.spyOn(mock, 'clipPeaks').mockRejectedValue(new Error('render failed'));
    P.getClipPeaks(clip);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(spy).toHaveBeenCalledTimes(P.RETRY_ATTEMPTS);
    expect(P.clipPeaksPending(clip)).toBe(false);
    expect(P.getClipPeaks(clip)).toBe(src);
    await vi.advanceTimersByTimeAsync(120_000);
    P.getClipPeaks(clip);
    expect(spy).toHaveBeenCalledTimes(P.RETRY_ATTEMPTS);
  });
});

// ---- the byte budget (drawn-waveform working set), superseded requests, reload loops ----
// These run with real timers: the tests above own the fake-clock retry semantics.
describe('peaks cache bound', () => {
  beforeEach(async () => {
    vi.useRealTimers();
    vi.resetModules();
    const backend = await import('../api/backend');
    mock = (await backend.getBackend()) as MockBackend;
    P = await import('./peaks');
    P.reloadCooldown.ms = 0;
  });

  it('evicts the least recently used peaks over the byte budget', async () => {
    vi.spyOn(mock, 'sourcePeaks').mockImplementation(async (id: number) => peaksOf(id, 2));
    // 129 × 2 MiB = 258 MiB, over the 256 MiB budget: the first entries go
    for (let id = 0; id < 129; id++) P.getPeaks(id);
    await flush();
    expect(P.getPeaks(128)).toBeInstanceOf(Float32Array);
    expect(P.getPeaks(0)).toBeNull(); // evicted (and re-requested)
    await flush();
    expect(P.getPeaks(0)).toBeInstanceOf(Float32Array); // refetched
  });

  it('drawing a source keeps it in the cache', async () => {
    vi.spyOn(mock, 'sourcePeaks').mockImplementation(async (id: number) => peaksOf(id, 2));
    for (let id = 0; id < 127; id++) P.getPeaks(id); // 254 MiB: everything fits
    await flush();
    expect(P.getPeaks(0)).toBeInstanceOf(Float32Array); // a draw refreshes its recency
    P.getPeaks(127);
    P.getPeaks(128);
    await flush(); // two more × 2 MiB push the cache over: id 0 was just used, id 1 was not
    expect(P.getPeaks(0)).toBeInstanceOf(Float32Array);
    expect(P.getPeaks(1)).toBeNull();
    await flush();
  });

  it('a just-evicted waveform is not re-requested right away', async () => {
    const spy = vi.spyOn(mock, 'sourcePeaks').mockImplementation(async (id: number) => peaksOf(id, 2));
    P.reloadCooldown.ms = 5000;
    for (let id = 0; id < 129; id++) P.getPeaks(id);
    await flush();
    const calls = spy.mock.calls.length;
    expect(P.getPeaks(0)).toBeNull();
    expect(spy.mock.calls.length).toBe(calls); // no reload loop while the cooldown runs
    P.reloadCooldown.ms = 0;
    P.getPeaks(0);
    await flush();
    expect(P.getPeaks(0)).toBeInstanceOf(Float32Array); // after the cooldown it returns
  });

  it('a superseded request cannot clobber the newer answer', async () => {
    let reject1: (e: unknown) => void = () => {};
    vi.spyOn(mock, 'sourcePeaks')
      .mockImplementationOnce(() => new Promise((_, rej) => { reject1 = rej; }))
      .mockImplementation(async (id: number) => peaksOf(id, 2));
    P.getPeaks(5); // request 1 pending
    await flush();
    // fill the cache so request 1's 'loading' marker is evicted (placeholders take no room,
    // but they sit at the front of the recency order)
    for (let id = 1000; id < 1140; id++) P.getPeaks(id);
    await flush();
    P.getPeaks(5); // drawn again while its first request is still out: request 2
    await flush();
    expect(P.getPeaks(5)).toBeInstanceOf(Float32Array);
    reject1(new Error('the device went away'));
    await flush();
    expect(P.getPeaks(5)).toBeInstanceOf(Float32Array); // the old rejection must not win
  });

  it('rendered clip peaks share the budget and drop first', async () => {
    vi.spyOn(mock, 'sourcePeaks').mockResolvedValue(new Float32Array(4));
    vi.spyOn(mock, 'clipPeaks').mockImplementation(async () => peaksOf(1, 100)); // 100 MiB per render
    const clip = (id: number) =>
      ({ id, ref: 1000 + id, norm: false, rev: false, tune: { reference: null, pencil: [], notes: [{ shift: 1 }] } }) as unknown as Clip;
    for (const k of [1, 2, 3]) {
      P.getClipPeaks(clip(k));
      await flush();
      await new Promise(r => setTimeout(r, 120)); // the render requests are debounced ~90 ms
    }
    // 3 × 100 MiB = 300 MiB: the oldest render dropped, the newest stays
    expect(P.clipPeaksPending(clip(1))).toBe(true);
    expect(P.clipPeaksPending(clip(3))).toBe(false);
    expect(P.getClipPeaks(clip(3))).toBeInstanceOf(Float32Array);
  });
});

// Detail finer than the 100/s overview: the Playlist, the Browser's thumbnails, the sampler and
// its slice view draw a short or zoomed-in sound from the samples, through one reader.
describe('waveform detail tiles', () => {
  const F = Math.fround;
  /** `n` overview columns, column i peaking at ±(i+1)/n. */
  const overview = (n: number) => Float32Array.from({ length: n * 2 }, (_, j) => (j & 1 ? 1 : -1) * ((j >> 1) + 1) / n);
  /** The tile a fake engine answers: column g of level L tagged with g (so a reader's pick shows). */
  const tileOf = (level: number, tile: number, cols = P.TILE) =>
    Float32Array.from({ length: cols * 2 }, (_, j) => (j & 1 ? 1 : -1) * (tile * P.TILE + (j >> 1)) / 1e6);

  it('picks the coarsest level that gives each device pixel its own column', () => {
    expect(P.detailLevel(1)).toBe(0);       // the overview is fine enough
    expect(P.detailLevel(37)).toBe(0);
    expect(P.detailLevel(0.5)).toBe(1);
    expect(P.detailLevel(0.3)).toBe(2);     // 2 columns would leave a pixel without one
    expect(P.detailLevel(0.25)).toBe(2);
    expect(P.detailLevel(1 / 3000)).toBe(P.MAX_LEVEL); // bounded: finer than a sample is no sharper
    expect(P.detailLevel(0)).toBe(0);
    expect(P.detailLevel(NaN)).toBe(0);
  });

  it('zoomed out reads the overview and asks for nothing', () => {
    const spy = vi.spyOn(mock, 'sourceWaveTile');
    const pk = overview(8), w = P.waveRange(3, false, false, pk, 2);
    expect(w(0, 2)).toEqual([F(-2 / 8), F(2 / 8)]);
    expect(w(6.5, 6.7)).toEqual([F(-7 / 8), F(7 / 8)]); // a pixel inside one column is that column
    expect(spy).not.toHaveBeenCalled();
  });

  it('zoomed in draws the overview until the tile arrives, then the detail, from one request', async () => {
    const spy = vi.spyOn(mock, 'sourceWaveTile').mockImplementation(async (_id, _n, _r, level, tile) => tileOf(level, tile));
    const pk = overview(100);
    const v0 = P.peaksVersion();
    // 1/16 overview column per pixel: level 4, 16 detail columns per overview column
    let w = P.waveRange(5, false, true, pk, 1 / 16);
    expect(w(10, 10 + 1 / 16)).toEqual([F(-11 / 100), F(11 / 100)]); // overview meanwhile
    for (let x = 0; x < 400; x++) w(x / 16, (x + 1) / 16);    // a whole redraw: still one request
    await flush();
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenCalledWith(5, false, true, 4, 0);
    expect(P.peaksVersion()).toBeGreaterThan(v0);
    w = P.waveRange(5, false, true, pk, 1 / 16);
    expect(w(10, 10 + 1 / 16)).toEqual([F(-160 / 1e6), F(160 / 1e6)]); // detail column 160
    // a pixel across a tile edge reads both tiles (the second is asked for)
    w(1023 / 16, 1025 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(2);
    expect(spy).toHaveBeenLastCalledWith(5, false, true, 4, 1);
    w = P.waveRange(5, false, true, pk, 1 / 16);
    expect(w(1023 / 16, 1025 / 16)).toEqual([F(-1024 / 1e6), F(1024 / 1e6)]);
    // nothing past the end of the sound is asked for
    expect(w(100, 101)).toEqual([0, 0]);
    await flush();
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('keys tiles by source, variant and level; dropping a source or loading a project forgets them', async () => {
    const spy = vi.spyOn(mock, 'sourceWaveTile').mockImplementation(async (_id, _n, _r, level, tile) => tileOf(level, tile));
    const pk = overview(100);
    const draw = (id: number, norm: boolean, cpp: number) => { const w = P.waveRange(id, norm, false, pk, cpp); w(0, cpp); };
    draw(1, false, 1 / 16); draw(1, true, 1 / 16); draw(1, false, 1 / 4); draw(2, false, 1 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(4);
    draw(1, false, 1 / 16); draw(1, true, 1 / 16); draw(1, false, 1 / 4); draw(2, false, 1 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(4); // all cached
    expect(P.tileBytesHeld()).toBe(4 * P.TILE * 8);
    P.dropSourcePeaks(1);
    draw(2, false, 1 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(4); // the other source's tile stays
    expect(P.tileBytesHeld()).toBe(P.TILE * 8);
    draw(1, false, 1 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(5); // the relinked source is asked again
    P.clearPeaks();
    expect(P.tileBytesHeld()).toBe(0);
    draw(2, false, 1 / 16);
    await flush();
    expect(spy).toHaveBeenCalledTimes(6);
  });

  it('a reply asked for before a relink never lands over the new request', async () => {
    const gates: (() => void)[] = [];
    let call = 0;
    const spy = vi.spyOn(mock, 'sourceWaveTile').mockImplementation(async (_id, _n, _r, level, tile) => {
      const n = call++;
      await new Promise<void>(r => gates.push(r));
      const t = tileOf(level, tile);
      return n === 0 ? t.map(() => 0.5) : t; // the first request reads the old file
    });
    const pk = overview(100);
    const draw = () => { const w = P.waveRange(7, false, false, pk, 1 / 16); return w(10, 10 + 1 / 16); };
    draw();
    expect(spy).toHaveBeenCalledTimes(1);
    P.dropSourcePeaks(7); // relinked while the first request is in flight
    draw();
    expect(spy).toHaveBeenCalledTimes(2);
    gates[0](); await flush(); // the old answer arrives first: ignored
    gates[1](); await flush();
    expect(draw()).toEqual([F(-160 / 1e6), F(160 / 1e6)]); // the new file's detail
  });

  it('bounds the requests in flight; the rest are asked as answers come back', async () => {
    let release!: () => void;
    const gate = new Promise<void>(r => { release = r; });
    const spy = vi.spyOn(mock, 'sourceWaveTile').mockImplementation(async (_id, _n, _r, level, tile) => { await gate; return tileOf(level, tile); });
    const pk = overview(10_000); // 100 s
    const w = P.waveRange(4, false, false, pk, 1 / 16);
    for (let t = 0; t < 40; t++) w(t * 64, t * 64 + 1 / 16); // 40 tiles on screen
    expect(spy).toHaveBeenCalledTimes(P.MAX_TILE_REQUESTS);
    release();
    await flush();
    const w2 = P.waveRange(4, false, false, pk, 1 / 16);
    for (let t = 0; t < 40; t++) w2(t * 64, t * 64 + 1 / 16);
    expect(spy).toHaveBeenCalledTimes(2 * P.MAX_TILE_REQUESTS);
  });

  it('a failed tile keeps the overview and is asked again only after a pause', async () => {
    const spy = vi.spyOn(mock, 'sourceWaveTile').mockRejectedValueOnce(new Error('busy')).mockImplementation(async (_id, _n, _r, level, tile) => tileOf(level, tile));
    const pk = overview(100);
    const read = () => P.waveRange(6, false, false, pk, 1 / 16)(10, 10 + 1 / 16);
    read();
    await flush();
    for (let i = 0; i < 20; i++) expect(read()).toEqual([F(-11 / 100), F(11 / 100)]);
    expect(spy).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(P.retryDelay(1));
    read();
    await flush();
    expect(spy).toHaveBeenCalledTimes(2);
    expect(read()).toEqual([F(-160 / 1e6), F(160 / 1e6)]);
  });

  it('a pitch-edited clip draws its rendered overview, never the source detail', async () => {
    const spy = vi.spyOn(mock, 'sourceWaveTile');
    vi.spyOn(mock, 'clipPeaks').mockResolvedValue(overview(100));
    vi.spyOn(mock, 'sourcePeaks').mockResolvedValue(overview(100));
    const c = { id: 40, ref: 8, kind: 'audio', norm: false, rev: false, tune: { notes: [{ start: 0, end: 1, pitch: 60, shift: 1, gain: 0 }] } } as unknown as Clip;
    P.clipWave(c, 1 / 16);
    await vi.advanceTimersByTimeAsync(200);
    const w = P.clipWave(c, 1 / 16)!;
    expect(w(10, 10 + 1 / 16)).toEqual([F(-11 / 100), F(11 / 100)]);
    await flush();
    expect(spy).not.toHaveBeenCalled();
  });
});
