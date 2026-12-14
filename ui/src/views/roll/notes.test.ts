import { expect, it } from 'vitest';
import type { Channel, Note } from '../../api/types';
import { noteAt } from '../../lib/pattern';
import { noteEndNear } from './edge';
import { rollNotes } from './notes';

const channel = { id: 7, root: 60 } as Channel;
const notes: Note[] = [
  { ch: 7, step: 0, len: 2 },
  { ch: 8, step: 0, len: 4, p: 60 },
  { ch: 7, step: 1, len: 1, p: 60, muted: true },
  { ch: 7, step: 0, len: 1, p: 68, slide: true },
  { ch: 7, step: 3, len: 1, p: 60, trig: true },
];

it('matches full hit testing across zoom levels, overlaps, muted notes, slides and empty keys', () => {
  const roll = rollNotes(notes, channel);
  expect(roll.own.map(x => x.i)).toEqual([0, 2, 3, 4]);
  expect(roll.lane.map(x => x.i)).toEqual([0, 2, 4]);
  expect(roll).toMatchObject({ lo: 60, hi: 68 });
  for (const pps of [2, 16, 48]) for (const key of [60, 61, 68]) {
    for (const step of [-0.002, -0.001, 0, 1, 1.94, 2, 3, 3.4, 4]) {
      expect(roll.hit(step, key, pps)).toBe(noteAt(notes, channel.id, channel, step, key, pps));
    }
  }
  expect(noteEndNear(roll.row(60), 32, s => s * 16, 16)).toBe(2);
});

it('rebuilds rows when a channel root changes or notes disappear', () => {
  const changed = rollNotes(notes, { ...channel, root: 48 });
  expect(changed.hit(0, 60, 16)).toBe(-1);
  expect(changed.hit(0, 48, 16)).toBe(0);
  const empty = rollNotes([], channel);
  expect(empty).toMatchObject({ lo: 60, hi: 60 });
  expect(empty.hit(0, 60, 16)).toBe(-1);
});
