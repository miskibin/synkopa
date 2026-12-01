import { describe, expect, it } from 'vitest';
import { editDistance, fold, typoOf } from './fuzzy';

describe('typo-tolerant search words', () => {
  it('counts insertions, deletions, substitutions and swaps, and stops past the limit', () => {
    expect(editDistance('kompresr', 'kompresor', 2)).toBe(1);
    expect(editDistance('revreb', 'reverb', 2)).toBe(1); // a swap is one edit
    expect(editDistance('delya', 'delay', 1)).toBe(1);
    expect(editDistance('limitr', 'limiter', 2)).toBe(1);
    expect(editDistance('abcdef', 'uvwxyz', 2)).toBe(3);
  });
  it('finds a typo of a whole word or of a word being typed', () => {
    expect(typoOf('kompresr', fold('Kompresor'))).toBe(true);
    expect(typoOf('compresr', fold('Compressor'))).toBe(true);
    expect(typoOf('komrp', fold('kompresor'))).toBe(true); // still typing, letters swapped
    expect(typoOf('dlay', fold('Delay echo'))).toBe(true);
    // a letter too many or too few in a half-typed word
    expect(typoOf('coomp', fold('Compressor'))).toBe(true);
    expect(typoOf('compresr', fold('Compressor'))).toBe(true);
    expect(typoOf('cmpre', fold('Compressor'))).toBe(true);
  });
  it('does not fuzz short words, and keeps unrelated words apart', () => {
    expect(typoOf('eq', 'eg')).toBe(false);
    expect(typoOf('gat', 'gate')).toBe(false);
    expect(typoOf('reverb', fold('Delay echo ping-pong'))).toBe(false);
    expect(typoOf('chorus', fold('Compressor'))).toBe(false);
  });
  it('folds diacritics and case', () => {
    expect(fold('Pogłos ŻÓŁW')).toBe('poglos zolw');
  });
});
