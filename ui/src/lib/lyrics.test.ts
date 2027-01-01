import { describe, expect, it } from 'vitest';
import type { Channel, Note } from '../api/types';
import { latinSyllables, layLyrics, lyricLine, syllablesOf } from './lyrics';

const CH = { id: 1, kind: 'choir', root: 60 } as unknown as Channel;
const n = (step: number, p: number, lyric?: string): Note => ({ ch: 1, step, len: 4, p, ...(lyric ? { lyric } : {}) });

describe('syllables', () => {
  it('parts Latin words as they are printed under notes', () => {
    for (const w of ['A-ve', 've-rum', 'cor-pus', 'na-tum', 'Ma-ri-a', 'vir-gi-ne', 'pas-sum', 'im-mo-la-tum', 'ho-mi-ne', 'cu-jus', 'per-fo-ra-tum',
      'flu-xit', 'san-gui-ne', 'prae-gu-sta-tum', 'ex-a-mi-ne', 'cæ-li', 'a-gnus', 'De-i', 'De-us', 'glo-ri-a', 'ex-cel-sis', 'al-le-lu-ia', 'Ie-sus', 'Chri-ste',
      'e-le-i-son', 'lau-da-mus', 'pa-trem', 'qui', 'quo-ni-am', 'sanc-tus', 'mi-se-re-re', 'eu-ge'])
      expect(latinSyllables(w.replaceAll('-', '')).join(''), w).toBe(w);
  });
  it('reads spaces, hyphens, holds, rests and breaths', () => {
    expect(syllablesOf('A-ve _ verum, - br', false)).toEqual(['A-', 've', '_', 'verum,', '-', 'br']);
    expect(syllablesOf('Ave _ ve-rum, - br', true)).toEqual(['A-', 've', '_', 've-', 'rum,', '-', 'br']);
    expect(syllablesOf('  ', true)).toEqual([]);
  });
});

describe('laying syllables on notes', () => {
  const N = [n(0, 60), n(0, 67), n(4, 62), n(8, 64), n(12, 65, 'old')];
  it('gives each chord one, on its highest note', () => {
    const r = layLyrics(N, [0, 1, 2, 3, 4], CH, ['A-', 've', '_']);
    expect(r.notes.map(x => x.lyric)).toEqual([undefined, 'A-', 've', undefined, undefined]);
    expect(r.left).toBe(0);
    expect(r.notes[0]).toBe(N[0]);
  });
  it('goes on from one note over those after it, and counts what is left over', () => {
    expect(layLyrics(N, [2], CH, ['A-', 've']).notes.map(x => x.lyric)).toEqual([undefined, undefined, 'A-', 've', 'old']);
    expect(layLyrics(N, [3], CH, ['a', 'b', 'c', 'd']).left).toBe(2);
    expect(layLyrics([...N, { ...n(9, 60), ch: 2 }], [3], CH, ['a', 'b']).notes[5].lyric).toBeUndefined();
  });
  it('skips muted and slide notes when continuing, keeping their own words intact', () => {
    const notes = [n(0, 60), { ...n(1, 62, 'old'), muted: true }, { ...n(2, 63), slide: true }, n(3, 64)];
    const r = layLyrics(notes, [0], CH, ['A-', 've', 'more']);
    expect(r.notes.map(x => x.lyric)).toEqual(['A-', 'old', undefined, 've']);
    expect(r.left).toBe(1);
  });
  it('shows a line that reads back as the same syllables', () => {
    const all = ['A-', 've', '_', '-', 've-', '_', 'rum'];
    const notes = layLyrics(all.map((_, i) => n(i * 4, 60)), all.map((_, i) => i), CH, all).notes;
    const line = lyricLine(notes, notes.map((_, i) => i))!;
    expect(syllablesOf(line, false)).toEqual(all);
    expect(lyricLine(N, [0, 1])).toBeNull();
    expect(lyricLine([n(0, 60, 'sun'), n(4, 60)], [0, 1])).toBe('sun');
  });
});
