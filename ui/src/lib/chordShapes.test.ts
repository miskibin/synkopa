import { describe, expect, it } from 'vitest';
import type { ChordQuality } from '../api/types';
import { guitarShape, INTERVALS, pianoRange, shapeName, shapeText, TUNING } from './chordShapes';

const Q: ChordQuality[] = ['maj', 'min', '7', 'maj7', 'm7', 'sus2', 'sus4', 'dim'];
const text = (root: number, q: ChordQuality, capo = 0) => { const s = guitarShape(root, q, capo); return s ? shapeText(s) : null; };

describe('guitar shapes', () => {
  it('finds the open chords every guitarist learns first', () => {
    expect(text(0, 'maj')).toBe('x32010');
    expect(text(2, 'maj')).toBe('xx0232');
    expect(text(4, 'maj')).toBe('022100');
    expect(text(7, 'maj')).toBe('320003');
    expect(text(9, 'maj')).toBe('x02220');
    expect(text(9, 'min')).toBe('x02210');
    expect(text(4, 'min')).toBe('022000');
    expect(text(2, 'min')).toBe('xx0231');
    expect(text(4, '7')).toBe('020100');
    expect(text(9, '7')).toBe('x02020');
  });

  it('bars where no open shape fits', () => {
    const f = guitarShape(5, 'maj')!;
    expect(f.frets.every(x => x !== 0)).toBe(true);
    const fsm = guitarShape(6, 'min')!;
    expect(fsm.barre).toEqual({ fret: 2, from: 0 });
    expect(shapeText(fsm)).toBe('244222');
  });

  it('every chord has a playable shape with the root in the bass and all its tones', () => {
    for (let root = 0; root < 12; root++) {
      for (const q of Q) {
        for (const capo of [0, 3]) {
          const s = guitarShape(root, q, capo);
          expect(s, `${root} ${q} capo ${capo}`).not.toBeNull();
          const notes = s!.frets.map((f, i) => (f < 0 ? -1 : TUNING[i] + capo + f)).filter(n => n >= 0);
          expect(notes.length).toBeGreaterThanOrEqual(4);
          expect(Math.min(...notes) % 12).toBe(root);
          const pcs = new Set(notes.map(n => n % 12));
          const missing = INTERVALS[q].map(i => (root + i) % 12).filter(t => !pcs.has(t));
          expect(missing.length <= (INTERVALS[q].length === 4 ? 1 : 0)).toBe(true);
          const fretted = s!.frets.filter(f => f > 0);
          if (fretted.length) expect(Math.max(...fretted) - Math.min(...fretted)).toBeLessThan(4);
        }
      }
    }
  });

  it('a capo turns the shape: B with a capo on 2 is fingered as an A', () => {
    expect(text(11, 'maj', 2)).toBe(text(9, 'maj'));
    expect(shapeName(11, 'maj', 2, false)).toBe('A');
    expect(shapeName(10, 'min', 1, true)).toBe('Am');
  });
});

describe('piano range', () => {
  it('spans whole octaves around the keys', () => {
    expect(pianoRange([45, 60, 64, 67])).toEqual([36, 71]);
    expect(pianoRange([])).toEqual([48, 71]);
  });
});
