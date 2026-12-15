import type { Id } from '../../api/types';

type HeldNote = { ch: Id; key: number; vel: number };
type NoteEvent = HeldNote & { on: boolean };

/** A single pointer's held note. Pair releases with the original channel and dispatch in
 * order: a quick pointerup must not overtake its still-pending note-on across desktop IPC. */
export function pointerAudition(send: (event: NoteEvent) => Promise<void>, onError: (error: unknown) => void) {
  let held: HeldNote | null = null;
  let queue = Promise.resolve();
  const enqueue = (note: HeldNote, on: boolean) => {
    queue = queue.then(() => send({ ...note, vel: on ? note.vel : 0, on }))
      .catch(error => { if (on) onError(error); });
  };
  return (next: HeldNote | null) => {
    if (held) enqueue(held, false);
    held = next;
    if (next) enqueue(next, true);
  };
}
