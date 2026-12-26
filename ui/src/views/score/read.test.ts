import { describe, expect, it, vi } from 'vitest';
import { songScoreReader } from './read';

function deferred<T>() {
  let resolve!: (value: T) => void, reject!: (reason: unknown) => void;
  const promise = new Promise<T>((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}
const tick = async () => { await Promise.resolve(); await Promise.resolve(); };

describe('song score reads', () => {
  it('performs only the active reads and the newest of a burst of 100 edits', async () => {
    const first = deferred<number>(), second = deferred<number>(), newest = deferred<number>();
    const read = vi.fn<() => Promise<number>>().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise).mockReturnValueOnce(newest.promise);
    const ready = vi.fn(() => Promise.resolve());
    const request = songScoreReader(read, ready);
    let revision = 0;
    const ask = () => { const mine = ++revision; return request(() => mine === revision); };
    const a = ask();
    await tick();
    const b = ask();
    await tick();
    expect(read).toHaveBeenCalledTimes(2);
    const queued = Array.from({ length: 100 }, ask);
    // Superseded pending requests settle immediately; they do not form a growing queue.
    expect(await Promise.all(queued.slice(0, -1))).toEqual(Array(99).fill(undefined));
    expect(read).toHaveBeenCalledTimes(2);
    // The newest starts as soon as either obsolete read is over, not after both.
    second.resolve(0);
    expect(await b).toBeUndefined();
    await tick();
    expect(read).toHaveBeenCalledTimes(3);
    expect(ready).toHaveBeenCalledTimes(3);
    newest.resolve(100);
    expect(await queued[99]).toBe(100);
    // An obsolete read that ends last lands nothing.
    first.resolve(0);
    expect(await a).toBeUndefined();
    expect(read).toHaveBeenCalledTimes(3);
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
    const first = deferred<number>(), other = deferred<number>();
    const read = vi.fn<() => Promise<number>>().mockReturnValueOnce(first.promise).mockReturnValueOnce(other.promise).mockResolvedValueOnce(7);
    const request = songScoreReader(read, async () => {});
    const active = request(() => true);
    void request(() => true);
    await tick();
    const pending = request(() => true), rejected = expect(active).rejects.toThrow('unavailable');
    first.reject(new Error('unavailable'));
    await rejected;
    expect(await pending).toBe(7);
  });
});
