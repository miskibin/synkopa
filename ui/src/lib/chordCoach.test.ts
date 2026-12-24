// Mirrors crates/engine/src/chord_coach.rs tests: the mock must name chords like the engine.
import { describe, expect, it } from 'vitest';
import type { ChordSegment } from '../api/types';
import { chordAt, chordsOfNotes, finishChords, nameChord, nextChord, uncovered, upcoming, type Sounding } from './chordCoach';

const pcs = (keys: number[]) => { const w = new Array(12).fill(0); for (const k of keys) w[k % 12] += 1; return w; };
const chord = (at: number, len: number, keys: number[]): Sounding[] => keys.map(key => ({ start: at, end: at + len, key, vel: 0.8 }));
const names = (s: ChordSegment[]) => s.map(c => [c.start, c.end, c.name]);

describe('chord coach (engine mirror)', () => {
  it('names triads, sevenths and inversions; the bass breaks ties', () => {
    expect(nameChord(pcs([60, 64, 67]), 0)).toEqual([0, 'maj']);
    expect(nameChord(pcs([64, 67, 72]), 4)).toEqual([0, 'maj']);
    expect(nameChord(pcs([55, 59, 62, 65]), 7)).toEqual([7, '7']);
    expect(nameChord(pcs([57, 60, 64, 67]), 9)).toEqual([9, 'm7']);
    expect(nameChord(pcs([60, 67]), 0)).toBeNull();
    expect(nameChord(pcs([60, 61, 62, 63, 64]), 0)).toBeNull();
  });

  it('follows the beats, holds through rests for a bar, folds at simple', () => {
    const n = [...chord(0, 0.5, [48, 64, 67]), ...chord(4, 4, [45, 60, 64]), ...chord(8, 4, [41, 60, 65, 69]), ...chord(12, 4, [43, 59, 62, 65])];
    expect(names(chordsOfNotes(n, 'full', false))).toEqual([[0, 4, 'C'], [4, 8, 'Am'], [8, 12, 'F'], [12, 16, 'G7']]);
    expect(chordsOfNotes(n, 'simple', false).at(-1)!.name).toBe('G');
    const gap = [...chord(0, 1, [48, 64, 67]), ...chord(12, 4, [45, 60, 64])];
    expect(names(chordsOfNotes(gap, 'full', false))).toEqual([[0, 5, 'C'], [12, 16, 'Am']]);
  });

  it('audio fills only the gaps, voicing moves smoothly, lookups find now and next', () => {
    const seg = (start: number, end: number, name: string): ChordSegment => ({ start, end, root: 0, quality: 'maj', name, confidence: 1 });
    expect(names(uncovered([seg(4, 8, 'N')], [seg(0, 6, 'A1'), seg(6, 12, 'A2')]))).toEqual([[0, 4, 'A1'], [8, 12, 'A2']]);
    const out = finishChords([[seg(0, 2, 'C'), 'notes'], [seg(2, 4, 'C'), 'notes'], [{ ...seg(4, 8, 'F'), root: 5 }, 'audio']]);
    expect(out.map(c => [c.start, c.end, c.from])).toEqual([[0, 4, 'notes'], [4, 8, 'audio']]);
    expect(chordAt(out, 0)).toBe(0);
    expect(chordAt(out, 5)).toBe(1);
    expect(chordAt(out, 9)).toBe(-1);
    expect(nextChord(out, 1)).toBe(1);
    expect(nextChord(out, 4.5)).toBe(-1);
  });
});

describe('chord coach routing (engine mirror)', () => {
  const ins = (id: number, extra: Record<string, unknown> = {}) => ({ id, vol: 1, muted: false, solo: false, sends: [], ...extra });
  it('follows only paths that carry sound', async () => {
    const { feeds } = await import('./chordCoach');
    const p = { inserts: [ins(0), ins(1, { sends: [{ to: 2, gain: 1 }], master: false }), ins(2)] } as never;
    const heard = (q: { inserts: { id: number; muted?: boolean }[] }) => new Set(q.inserts.filter(m => !m.muted).map(m => m.id));
    expect(feeds(p, heard(p), 1, 2)).toBe(true);
    expect(feeds(p, heard(p), 1, 0)).toBe(true);
    const zero = { inserts: [ins(0), ins(1, { sends: [{ to: 2, gain: 0 }], master: false }), ins(2)] } as never;
    expect(feeds(zero, heard(zero), 1, 2)).toBe(false);
    expect(feeds(zero, heard(zero), 1, 1)).toBe(true);
    const muted = { inserts: [ins(0), ins(1, { sends: [{ to: 2, gain: 1 }], master: false, muted: true }), ins(2)] } as never;
    expect(feeds(muted, heard(muted), 1, 0)).toBe(false);
    expect(feeds(muted, heard(muted), 1, 1)).toBe(true);
    const down = { inserts: [ins(0), ins(1, { vol: 0 })] } as never;
    expect(feeds(down, heard(down), 1, 0)).toBe(false);
  });
});

describe('chord coach countdown in a loop', () => {
  const seg = (name: string, start: number, end: number) => ({ name, start, end, from: 'notes' }) as never;
  const cs = [seg('C', 0, 8), seg('G', 8, 16), seg('Am', 16, 24)];
  it('counts down along the song without a loop', () => {
    expect(upcoming(cs, 12, null)).toEqual({ index: 2, inBeats: 4 });
  });
  it('names the chord the loop wraps to, not the one past its end', () => {
    expect(upcoming(cs, 12, { a: 0, b: 16 })).toEqual({ index: 0, inBeats: 4 });
    expect(upcoming(cs, 4, { a: 0, b: 16 })).toEqual({ index: 1, inBeats: 4 });
    // a loop starting mid-chord: G sounds at its start
    expect(upcoming(cs, 20, { a: 12, b: 24 })).toEqual({ index: 1, inBeats: 4 });
  });
  it('shows no change when one chord fills the whole loop', () => {
    expect(upcoming(cs, 3, { a: 0, b: 8 }).index).toBe(-1);
  });
  it('ignores a loop the playhead is outside of', () => {
    expect(upcoming(cs, 20, { a: 0, b: 16 })).toEqual({ index: -1, inBeats: 0 });
  });
});

it('uses harmony as a tie-break only within the chosen scale', async () => {
  const { snapNote, scaleMask } = await import('./pitch');
  const g = [55, 59, 62];
  expect(snapNote(61.91, 0, scaleMask(1), g)).toBe(62);
  expect(snapNote(60.91, 0, scaleMask(1), g)).toBe(62);
  expect(snapNote(60.79, 0, scaleMask(1), g)).toBe(60);
  expect(snapNote(60.91, 0, scaleMask(1), [61])).toBe(60);
});
