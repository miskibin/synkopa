import type { Channel, Note } from '../../api/types';
import { keyOf, noteContains } from '../../lib/pattern';

export interface IndexedNote { n: Note; i: number }

/** Preserve project indices and paint order, including overlapping notes on the same key. */
export function rollNotes(notes: readonly Note[], channel: Channel) {
  const own: IndexedNote[] = [], lane: IndexedNote[] = [];
  const keys = new Map<number, IndexedNote[]>();
  let lo = Infinity, hi = -Infinity;
  notes.forEach((n, i) => {
    if (n.ch !== channel.id) return;
    const entry = { n, i }, key = keyOf(n, channel);
    own.push(entry);
    if (!n.slide) lane.push(entry);
    const row = keys.get(key);
    if (row) row.push(entry);
    else keys.set(key, [entry]);
    lo = Math.min(lo, key);
    hi = Math.max(hi, key);
  });
  const row = (key: number) => keys.get(key) ?? [];
  function hit(step: number, key: number, pps: number) {
    const candidates = row(key);
    for (let j = candidates.length - 1; j >= 0; j--) {
      const { n, i } = candidates[j];
      if (noteContains(n, step, pps)) return i;
    }
    return -1;
  }
  return { own, lane, row, hit, lo: own.length ? lo : channel.root, hi: own.length ? hi : channel.root };
}
