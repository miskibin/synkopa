import type { Id } from '../../api/types';

type HeldNote = { ch: Id; key: number; vel: number };
type NoteEvent = HeldNote & { on: boolean };

/** A single pointer's held note. Pair the original channel and pitch, and serialize sent
 * events across IPC. While an event is in flight only the latest desired note matters:
 * a fast glissando must not replay all the keys it crossed after the mouse is released. */
export function pointerAudition(send: (event: NoteEvent) => Promise<void>, onError: (error: unknown) => void) {
  let wanted: HeldNote | null = null;
  let sent: HeldNote | null = null;
  let running = false;
  const emit = async (note: HeldNote, on: boolean) => {
    try { await send({ ...note, vel: on ? note.vel : 0, on }); }
    catch (error) { if (on) onError(error); }
  };
  return async (next: HeldNote | null) => {
    wanted = next;
    if (running) return;
    running = true;
    try {
      while (sent !== wanted) {
        if (sent) {
          const note = sent;
          sent = null;
          await emit(note, false);
        } else if (wanted) {
          sent = wanted;
          await emit(sent, true);
        }
      }
    } finally { running = false; }
  };
}
