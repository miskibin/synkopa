// The mock's port of crates/engine/src/chord_loops.rs: the same cases as chord_loops_tests.rs.
import { describe, expect, it } from 'vitest';
import type { ChordLoop, ChordQuality, ChordSegment, Section } from '../api/types';
import { findChordLoops, fitBars, nameChordLoops } from './chordLoops';
import { chordName } from './chords';

type C = [number, ChordQuality];
const AM: C = [9, 'min'], F: C = [5, 'maj'], Cc: C = [0, 'maj'], G: C = [7, 'maj'], E: C = [4, 'maj'], DM: C = [2, 'min'];
const bars = (n: number, from = 0): [number, number][] => Array.from({ length: n }, (_, i) => [(from + i) * 4, 4]);
function song(perBar: C[], at = 0): ChordSegment[] {
  const out: ChordSegment[] = [];
  perBar.forEach(([root, quality], i) => {
    const start = at + i * 4, last = out[out.length - 1];
    if (last && last.root === root && last.quality === quality) { last.end = start + 4; return; }
    out.push({ start, end: start + 4, root, quality, name: chordName(root, quality, false), confidence: 0.8 });
  });
  return out;
}
const names = (l: ChordLoop) => l.chords.map(c => c.name);
const cycle = (prog: C[], n: number) => Array.from({ length: n }, (_, i) => prog[i % prog.length]);

describe('findChordLoops', () => {
  it('finds a four-bar loop over the whole song', () => {
    const loops = findChordLoops(song(cycle([AM, F, Cc, G], 24)), bars(24), 0, false, false);
    expect(loops).toHaveLength(1);
    expect(names(loops[0])).toEqual(['Am', 'F', 'C', 'G']);
    expect(loops[0]).toMatchObject({ start: 0, len: 16, bars: 4, repeats: 6, spans: [[0, 96]] });
  });
  it('outvotes misheard bars', () => {
    const prog = cycle([AM, F, Cc, G], 32);
    prog[6] = E; prog[18] = E; prog[13] = DM;
    const l = findChordLoops(song(prog), bars(32), 0, false, false)[0];
    expect(names(l)).toEqual(['Am', 'F', 'C', 'G']);
    expect(l.repeats).toBe(8);
    expect(l.agreement).toBeGreaterThan(0.85);
    expect(l.agreement).toBeLessThan(1);
  });
  it('keeps an eight-bar progression whole', () => {
    const l = findChordLoops(song(cycle([AM, F, Cc, G, AM, F, Cc, E], 32)), bars(32), 0, false, false)[0];
    expect(l.bars).toBe(8);
  });
  it('splits verse and chorus, joins a returning verse and starts it where it first plays', () => {
    const v = [AM, F, Cc, G], ch = [F, G, Cc, AM];
    const prog = [...v, ...v, ...ch, ...ch, ...cycle(v, 24)];
    prog[30] = E;
    const loops = findChordLoops(song(prog), bars(prog.length), 0, false, false);
    expect(loops).toHaveLength(2);
    expect(names(loops[0])).toEqual(['Am', 'F', 'C', 'G']);
    expect(loops[0]).toMatchObject({ start: 0, spans: [[0, 32], [64, 160]], repeats: 8 });
    expect(names(loops[1])).toEqual(['F', 'G', 'C', 'Am']);
  });
  it('starts a cut clip on the song grid, an uncut one where it starts', () => {
    const prog = Array.from({ length: 24 }, (_, i) => [AM, F, Cc, G][(i + 1) % 4]);
    expect(findChordLoops(song(prog, 4), bars(24, 1), 1, true, false)[0].start).toBe(16);
    const l = findChordLoops(song(prog, 4), bars(24, 1), 1, false, false)[0];
    expect([l.start, names(l)]).toEqual([4, ['F', 'C', 'G', 'Am']]);
  });
  it('finds nothing in a through-composed part, a held chord or too few bars', () => {
    expect(findChordLoops(song([AM, F, Cc, G, E, DM, Cc, AM, F, G, E, AM]), bars(12), 0, false, false)).toEqual([]);
    expect(findChordLoops(song(cycle([AM], 16)), bars(16), 0, false, false)).toEqual([]);
    expect(findChordLoops(song([AM, F, Cc, G, AM, F]), bars(6), 0, false, false)).toEqual([]);
  });
  it('counts song bars from the signature map', () => {
    const segs = song([Cc, G, Cc, G], 12);
    const l = findChordLoops(segs, [[12, 4], [16, 4], [20, 4], [24, 4]], 4, true, false)[0];
    expect([names(l), l.start, l.repeats]).toEqual([['C', 'G'], 12, 2]);
  });
});

describe('section names', () => {
  const loopAt = (spans: [number, number][]): ChordLoop => ({ start: 0, len: 4, bars: 1, chords: [], spans, repeats: 2, agreement: 1 });
  const section = (start: number, end: number, label: Section['label']): Section => ({ start, end, label, confidence: 1 });

  it('sums disjoint occurrences and numbers shared labels', () => {
    const loops = [loopAt([[0, 5], [20, 25]]), loopAt([[30, 40]])];
    nameChordLoops(loops, [section(0, 3, 'verse'), section(22, 25, 'verse'), section(30, 40, 'verse')]);
    expect(loops.map(loop => loop.name)).toEqual(['Verse', 'Verse 2']);
  });

  it('leaves ties and missing coverage unnamed', () => {
    const loops = [loopAt([[0, 10]])];
    nameChordLoops(loops, [section(0, 5, 'verse'), section(5, 10, 'chorus')]);
    expect(loops[0].name).toBeUndefined();
    nameChordLoops(loops, [section(0, 8, 'verse'), section(0, 8, 'chorus')]);
    expect(loops[0].name).toBeUndefined();
    nameChordLoops(loops, [section(0, 10, 'chorus')]);
    expect(loops[0].name).toBe('Chorus');
    nameChordLoops(loops, []);
    expect(loops[0].name).toBeUndefined();
  });
});

describe('songs as a chord model hears them', () => {
  const BB: C = [10, 'maj'], GM: C = [7, 'min'], A: C = [9, 'maj'];
  const LOOP: C[][] = [[DM, Cc], [BB, F], [GM], [A]];
  /** Per bar its chords in equal parts; bar i at offset + i * bar beats; a change in an `early` bar half a beat early. */
  function played(perBar: C[][], offset: number, bar: number, early: (i: number) => boolean): ChordSegment[] {
    const out: ChordSegment[] = [];
    perBar.forEach((chords, i) => {
      const start = offset + i * bar;
      chords.forEach(([root, quality], j) => {
        const at = start + (j * bar) / chords.length - (early(i) ? 0.5 : 0), end = start + ((j + 1) * bar) / chords.length;
        const last = out[out.length - 1];
        if (last && last.root === root && last.quality === quality) { last.end = end; return; }
        if (last) last.end = at;
        out.push({ start: at, end, root, quality, name: chordName(root, quality, true), confidence: 0.8 });
      });
    });
    return out;
  }
  const loop = (n: number) => Array.from({ length: n }, (_, i) => LOOP[i % 4]);

  it('reads a song off the project grid on its own bar lines, from the tonic', () => {
    const perBar = loop(40);
    perBar[22] = [DM];
    const bar = (4 * 100) / 98.5;
    const segs = played(perBar, 1.35, bar, i => i % 3 === 1);
    const fitted = fitBars(segs, bars(41));
    for (const [start] of fitted.slice(1)) {
      expect(Math.min(...Array.from({ length: 40 }, (_, k) => Math.abs(1.35 + k * bar - start)))).toBeLessThanOrEqual(0.5);
    }
    const l = findChordLoops(segs, fitted, 0, false, true, 2)[0];
    expect(names(l)).toEqual(['Dm', 'C', 'Bb', 'F', 'Gm', 'A']);
    expect(l.repeats).toBeGreaterThanOrEqual(8);
  });

  it('joins stretches of one loop heard differently and starts it on the tonic', () => {
    const perBar: C[][] = [...Array.from({ length: 12 }, (_, i) => LOOP[(i + 2) % 4]), [Cc], [G], [Cc], [G], [E], [E]];
    const back = loop(12);
    back[6] = [DM, DM];
    perBar.push(...back);
    const loops = findChordLoops(played(perBar, 0, 4, i => i % 5 === 3), bars(perBar.length), 0, false, true, 2);
    expect(names(loops[0])).toEqual(['Dm', 'C', 'Bb', 'F', 'Gm', 'A']);
    expect(loops[0].spans).toHaveLength(2);
    expect(loops[0].start).toBe(8);
  });

  it('counts a seventh heard now and then as the same chord', () => {
    const perBar = loop(24).map((b, i): C[] => (i % 12 === 2 ? [[7, 'm7']] : b));
    const loops = findChordLoops(played(perBar, 0, 4, () => false), bars(24), 0, false, true, 2);
    expect(loops).toHaveLength(1);
    expect(names(loops[0])).toEqual(['Dm', 'C', 'Bb', 'F', 'Gm', 'A']);
  });

  it('gives back a late change before picking the tonic bar, and counts the repetitions that fit', () => {
    const segs: ChordSegment[] = [];
    for (let r = 0; r < 8; r++) {
      for (const [a, b, [root, quality]] of [[0, 4.5, F], [4.5, 6, AM], [6, 8, G]] as [number, number, C][]) {
        segs.push({ start: r * 8 + a, end: r * 8 + b, root, quality, name: chordName(root, quality, false), confidence: 0.8 });
      }
    }
    const l = findChordLoops(segs, bars(16), 0, false, false, 9)[0];
    expect(names(l)).toEqual(['Am', 'G', 'F']);
    expect(l.start).toBe(4);
    const turned = findChordLoops(song([F, AM, G, F, AM, G]), bars(6), 0, false, false, 9)[0];
    expect(names(turned)).toEqual(['Am', 'G', 'F']);
    expect(turned).toMatchObject({ start: 4, repeats: 1 });
  });
});

