/** Reads allowed at once. With one, the last edit of a burst waits for a whole obsolete read
 *  before its own can start; a second reader halves that wait and still bounds the work. */
const READERS = 2;

/** Song-score reads expand the whole arrangement, clone the project and return
 *  potentially megabytes of notation. A few active reads and one pending request
 *  are enough: an edit that supersedes a queued read should not make the backend
 *  do that work at all. Mutations still have their own queue; `ready` waits for
 *  edits already sent, but the expensive read does not hold up that queue. */
export function songScoreReader<T>(read: () => Promise<T>, ready: () => Promise<unknown>) {
  type Request = { current: () => boolean; resolve: (value: T | undefined) => void; reject: (reason: unknown) => void };
  let active = 0, pending: Request | undefined;
  const run = async (request: Request): Promise<void> => {
    active++;
    try {
      if (!request.current()) return request.resolve(undefined);
      await ready();
      // The project or the view can have changed while waiting for edits.
      if (!request.current()) return request.resolve(undefined);
      const score = await read();
      request.resolve(request.current() ? score : undefined);
    } catch (e) {
      request.reject(e);
    } finally {
      // A failure is not allowed to poison the pending request.
      active--;
      const next = pending;
      pending = undefined;
      if (next) void run(next);
    }
  };
  return (current: () => boolean): Promise<T | undefined> => new Promise((resolve, reject) => {
    const request = { current, resolve, reject };
    if (active >= READERS) {
      pending?.resolve(undefined);
      pending = request;
    } else void run(request);
  });
}
