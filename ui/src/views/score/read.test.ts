import { describe, expect, it, vi } from 'vitest';
import { songScoreReader } from './read';

function deferred<T>() {
  let resolve!: (value: T) => void, reject!: (reason: unknown) => void;
  const promise = new Promise<T>((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}
const tick = async () => { await Promise.resolve(); await Promise.resolve(); };

describe('song score reads', () => {
  it('performs only the active read and the newest of a burst of 100 edits', async () => {
    const first = deferred<number>(), newest = deferred<number>();
    const read = vi.fn<() => Promise<number>>().mockReturnValueOnce(first.promise).mockReturnValueOnce(newest.promise);
    const ready = vi.fn(() => Promise.resolve());
    const request = songScoreReader(read, ready);
    let revision = 0;
    const initial = request(() => revision === 0);
    await tick();
    expect(read).toHaveBeenCalledTimes(1);
    const queued = Array.from({ length: 100 }, () => { const mine = ++revision; return request(() => mine === revision); });
    expect(read).toHaveBeenCalledTimes(1);
    // Superseded pending requests settle immediately; they do not form a growing queue.
    expect(await Promise.all(queued.slice(0, -1))).toEqual(Array(99).fill(undefined));
    first.resolve(0);
    expect(await initial).toBeUndefined();
    await tick();
    expect(read).toHaveBeenCalledTimes(2);
    expect(ready).toHaveBeenCalledTimes(2);
    newest.resolve(100);
    expect(await queued[99]).toBe(100);
  });

  it('does not send an obsolete read after waiting for edits', async () => {
    const edits = deferred<void>(), read = vi.fn(async () => 1);
    const request = songScoreReader(read, () => edits.promise);
    let current = true;
    const pending = request(() => current);
    await tick();
    current = false;
    edits.resolve();
    expect(await pending).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
  });

  it('does not block a new read after a backend error', async () => {
    const first = deferred<number>(), read = vi.fn<() => Promise<number>>().mockReturnValueOnce(first.promise).mockResolvedValueOnce(7);
    const request = songScoreReader(read, async () => {});
    const active = request(() => true);
    await tick();
    const pending = request(() => true), rejected = expect(active).rejects.toThrow('unavailable');
    first.reject(new Error('unavailable'));
    await rejected;
    expect(await pending).toBe(7);
  });
});
