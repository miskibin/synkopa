import { describe, expect, it } from 'vitest';
import type { Channel, Note } from '../api/types';
import { scaleMask } from './pattern';
import { degreesBetween, foldRows, shiftDegrees, snapToScale, stepDegrees, stepNotes, type ScaleKey } from './scaleLock';

// E natural minor: E F# G A B C D. Scale ids follow lib/pattern SCALES (1 = major, 2 = minor).
const EMIN: ScaleKey = { root: 4, mask: scaleMask(2) };
const CMAJ: ScaleKey = { root: 0, mask: scaleMask(1) };
const chan = { id: 1, root: 60 } as Channel;
const note = (p: number, step = 0): Note => ({ ch: 1, step, len: 1, p });

describe('snapToScale', () => {
  it('keeps a key of the scale', () => {
    expect(snapToScale(64, EMIN)).toBe(64);
    expect(snapToScale(60, EMIN, -1)).toBe(60);
  });
  it('goes to the nearest degree, a tie by direction', () => {
    expect(snapToScale(61, CMAJ, -1)).toBe(60); // C# between C and D
    expect(snapToScale(61, CMAJ, 1)).toBe(62);
    expect(snapToScale(65, EMIN, -1)).toBe(64); // F between E and F#
    expect(snapToScale(70, EMIN, -1)).toBe(69); // A# between A and B
  });
  it('leaves every key alone with a chromatic mask', () => {
    expect(snapToScale(61, { root: 0, mask: 0xfff })).toBe(61);
  });
  it('stays inside the MIDI range', () => {
    expect(snapToScale(127, { root: 0, mask: 1 }, 1)).toBe(120);
    expect(snapToScale(0, { root: 1, mask: 1 }, -1)).toBe(1);
  });
});

describe('stepDegrees / degreesBetween', () => {
  it('walks the scale both ways', () => {
    expect(stepDegrees(64, 1, EMIN)).toBe(66);
    expect(stepDegrees(64, 2, EMIN)).toBe(67);
    expect(stepDegrees(64, -1, EMIN)).toBe(62);
    expect(stepDegrees(64, 7, EMIN)).toBe(76);
  });
  it('lands an off-scale key on the scale with its first step', () => {
    expect(stepDegrees(65, 1, EMIN)).toBe(66);
    expect(stepDegrees(65, -1, EMIN)).toBe(64);
  });
  it('stops at the end of the range', () => {
    expect(stepDegrees(127, 3, CMAJ)).toBe(127);
    expect(stepDegrees(1, -5, CMAJ)).toBe(0);
  });
  it('counts degrees between two keys', () => {
    expect(degreesBetween(64, 67, EMIN)).toBe(2);
    expect(degreesBetween(67, 64, EMIN)).toBe(-2);
    expect(degreesBetween(64, 76, EMIN)).toBe(7);
    expect(degreesBetween(64, 64, EMIN)).toBe(0);
  });
  it('counts from a key off the scale the way stepDegrees walks', () => {
    expect(degreesBetween(61, 60, CMAJ)).toBe(-1);
    expect(degreesBetween(61, 59, CMAJ)).toBe(-2);
    expect(degreesBetween(61, 62, CMAJ)).toBe(1);
    for (const [a, b] of [[61, 55], [61, 69], [66, 64], [64, 71]]) expect(stepDegrees(a, degreesBetween(a, b, CMAJ), CMAJ)).toBe(b);
  });
  it('shiftDegrees stops a group as a whole at the range end', () => {
    expect(shiftDegrees([60, 127], 1, CMAJ)).toEqual([60, 127]);
    expect(shiftDegrees([60, 124], 2, CMAJ)).toEqual([64, 127]); // E8 → G9 is the last two degrees
    expect(shiftDegrees([60, 125], 2, CMAJ)).toEqual([62, 127]); // F8 has one degree left: the group moves one
  });
});

describe('stepNotes', () => {
  it('moves a chord a degree and keeps it diatonic', () => {
    // E minor triad E G B up a degree: F# A C
    const out = stepNotes([note(64), note(67), note(71)], [0, 1, 2], 1, EMIN, chan);
    expect(out.map(n => n.p)).toEqual([66, 69, 72]);
  });
  it('blocks the whole chord at the end of the range', () => {
    const notes = [note(60), note(127)];
    expect(stepNotes(notes, [0, 1], 1, CMAJ, chan)).toBe(notes);
  });
  it('brings an off-scale note onto the key and leaves other notes alone', () => {
    const notes = [note(65), note(40)];
    const out = stepNotes(notes, [0], 1, EMIN, chan);
    expect(out[0].p).toBe(66);
    expect(out[1]).toBe(notes[1]);
  });
});

describe('foldRows', () => {
  it('lists the degrees top to bottom and maps keys to rows', () => {
    const r = foldRows(CMAJ);
    expect(r.keys.length).toBe(75); // 7 per octave over 0..127 (10 full octaves + G9 up to 127: C D E F G)
    expect(r.keys[0]).toBe(127);
    expect(r.keys.every((k, i) => i === 0 || k < r.keys[i - 1])).toBe(true);
    expect(r.row[61]).toBe(-1);
    expect(r.keys[r.row[60]]).toBe(60);
  });
  it('keeps the rows that already hold notes, and they change the signature', () => {
    const plain = foldRows(EMIN), kept = foldRows(EMIN, [65, 64]);
    expect(kept.row[65]).toBeGreaterThanOrEqual(0);
    expect(kept.keys.length).toBe(plain.keys.length + 1);
    expect(kept.sig).not.toBe(plain.sig);
    expect(foldRows(EMIN, [64]).sig).toBe(plain.sig); // an in-scale note adds no row
  });
});
