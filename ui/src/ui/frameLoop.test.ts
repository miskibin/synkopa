// @vitest-environment jsdom
// The shared frame loop: every frame while something moves, a slow timer (no frames) while nothing does.
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { wakeFrames } from '../lib/wake';

let id = 0, loop: typeof import('./frameLoop'), stops: (() => void)[] = [];
const raf = new Map<number, FrameRequestCallback>();
/** One display frame, 16 ms later. Returns whether the page had asked for it. */
const frame = () => { vi.advanceTimersByTime(16); const cbs = [...raf.values()]; raf.clear(); cbs.forEach(c => c(0)); return cbs.length > 0; };
const settle = () => { let n = 0; while (frame()) if (++n > 200) throw new Error('never rests'); };

beforeAll(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] });
  vi.stubGlobal('requestAnimationFrame', (c: FrameRequestCallback) => { raf.set(++id, c); return id; });
  vi.stubGlobal('cancelAnimationFrame', (n: number) => { raf.delete(n); });
  loop = await import('./frameLoop');
});
afterEach(() => { stops.forEach(s => s()); stops = []; settle(); });
afterAll(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

describe('the frame loop', () => {
  it('rests when nothing moves, and still runs the tasks now and then', () => {
    const task = vi.fn(); stops.push(loop.addFrameTask(task));
    settle(); task.mockClear();
    vi.advanceTimersByTime(1000);
    expect(raf.size).toBe(0);
    expect(task.mock.calls.length).toBeGreaterThanOrEqual(9);
    expect(task.mock.calls.length).toBeLessThanOrEqual(11);
  });
  it.each(['pointerdown', 'pointermove', 'wheel', 'keydown', 'scroll'])('%s asks for a frame at once', type => {
    const task = vi.fn(); stops.push(loop.addFrameTask(task));
    settle(); task.mockClear();
    window.dispatchEvent(new Event(type));
    expect(raf.size).toBe(1);
    frame(); expect(task).toHaveBeenCalledTimes(1);
  });
  it('one loop only, however often it is woken', () => {
    const task = vi.fn(); stops.push(loop.addFrameTask(task));
    settle(); for (let i = 0; i < 5; i++) wakeFrames();
    expect(raf.size).toBe(1);
    frame(); wakeFrames(); expect(raf.size).toBe(1);
  });
  it('a task that keeps moving gets every frame, then the loop rests', () => {
    let left = 100; const task = vi.fn(() => { if (left-- > 0) wakeFrames(); });
    stops.push(loop.addFrameTask(task));
    for (let i = 0; i < 100; i++) expect(frame()).toBe(true);
    settle(); expect(raf.size).toBe(0);
  });
  it('a change found by the slow timer brings the frames back', () => {
    let moved = false; stops.push(loop.addFrameTask(() => { if (moved) { moved = false; wakeFrames(); } }));
    settle(); moved = true;
    vi.advanceTimersByTime(loop.IDLE_MS);
    expect(raf.size).toBe(1);
  });
});

describe('a write to a store', () => {
  it('wakes the loop without any input', async () => {
    const { createStore } = await import('../lib/reactive');
    const [, set] = createStore({ n: 0 });
    stops.push(loop.addFrameTask(() => { }));
    settle(); expect(raf.size).toBe(0);
    set('n', 1);
    expect(raf.size).toBe(1);
  });
});

describe('releaseCanvases', () => {
  it('drops the pixels, and the next fit makes them again', () => {
    const cv = document.createElement('canvas');
    loop.fitCanvas(cv, 100, 50);
    expect([cv.width, cv.height]).toEqual([100, 50]);
    loop.releaseCanvases(cv, undefined, null);
    expect([cv.width, cv.height]).toEqual([0, 0]);
    expect(loop.fitCanvas(cv, 100, 50)).toBe(true);
    expect([cv.width, cv.height]).toEqual([100, 50]);
  });

  it('a released layer draws again for the same key', () => {
    const g = { setTransform: vi.fn(), clearRect: vi.fn() } as unknown as CanvasRenderingContext2D;
    const get = vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(g as never);
    const layer = new loop.Layer(), draw = vi.fn();
    layer.get(10, 10, 'k', draw); layer.get(10, 10, 'k', draw);
    expect(draw).toHaveBeenCalledTimes(1);
    loop.releaseCanvases(layer);
    expect(layer.cv!.width).toBe(0);
    expect((layer.get(10, 10, 'k', draw) as HTMLCanvasElement).width).toBe(10);
    expect(draw).toHaveBeenCalledTimes(2);
    get.mockRestore();
  });
});
