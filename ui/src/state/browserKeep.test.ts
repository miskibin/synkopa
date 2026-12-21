// @vitest-environment jsdom
// The browser demo keeps the visitor's project in the browser between visits (state/browserKeep.ts).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createStore, sync } from '../lib/reactive';

const [S, setS] = createStore({ revision: 1, path: null as string | null });
const backend: { browserKeep?: () => Promise<boolean>; browserRestore?: () => Promise<unknown> } = {};
const accepted: unknown[] = [];
let loads = 0;

vi.mock('../api/backend', () => ({ be: () => backend }));
vi.mock('./store', () => ({ S }));
vi.mock('./edit', () => ({ acceptReply: (s: unknown) => accepted.push(s) }));
vi.mock('./actions', () => ({ afterProjectLoad: () => { loads++; } }));

const { keepChanges, restoreKept } = await import('./browserKeep');

beforeEach(() => { accepted.length = 0; loads = 0; delete backend.browserKeep; delete backend.browserRestore; });

describe('restoreKept', () => {
  it('does nothing outside the browser demo', async () => {
    expect(await restoreKept()).toBe(false);
  });
  it('opens the kept project as a loaded project', async () => {
    backend.browserRestore = async () => ({ state: { revision: 7 }, warnings: [] });
    expect(await restoreKept()).toBe(true);
    expect(accepted).toEqual([{ revision: 7 }]);
    expect(loads).toBe(1);
  });
  it('a browser with nothing kept, or a copy that fails to open, keeps the start project', async () => {
    backend.browserRestore = async () => null;
    expect(await restoreKept()).toBe(false);
    backend.browserRestore = async () => { throw new Error('bad copy'); };
    vi.spyOn(console, 'warn').mockImplementationOnce(() => {});
    expect(await restoreKept()).toBe(false);
    expect(accepted).toEqual([]);
  });
});

describe('keepChanges', () => {
  let stop = () => {};
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => { stop(); vi.useRealTimers(); });

  it('keeps a run of edits once, after a quiet moment; nothing before the first change', async () => {
    const keep = vi.fn(async () => true);
    backend.browserKeep = keep;
    stop = keepChanges(1000);
    await vi.advanceTimersByTimeAsync(5000);
    expect(keep).not.toHaveBeenCalled();
    for (let r = 2; r <= 5; r++) { setS('revision', r); sync(); await vi.advanceTimersByTimeAsync(400); }
    expect(keep).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(keep).toHaveBeenCalledTimes(1);
    // a project opened (a new path) is kept as well
    setS('path', '/tmp/a.synkopa'); sync();
    await vi.advanceTimersByTimeAsync(1000);
    expect(keep).toHaveBeenCalledTimes(2);
  });

  it('a page being hidden keeps the pending change at once', async () => {
    const keep = vi.fn(async () => true);
    backend.browserKeep = keep;
    stop = keepChanges(60_000);
    setS('revision', 10); sync();
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(0);
    expect(keep).toHaveBeenCalledTimes(1);
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'visible' });
  });

  it('an edit while a copy is being written writes another one after it', async () => {
    let finish: (v: boolean) => void = () => {};
    const keep = vi.fn(() => new Promise<boolean>(res => { finish = res; }));
    backend.browserKeep = keep;
    stop = keepChanges(100);
    setS('revision', 20); sync();
    await vi.advanceTimersByTimeAsync(100);
    expect(keep).toHaveBeenCalledTimes(1);
    setS('revision', 21); sync();
    await vi.advanceTimersByTimeAsync(100);
    expect(keep).toHaveBeenCalledTimes(1); // still writing the first
    finish(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(keep).toHaveBeenCalledTimes(2);
  });
});
