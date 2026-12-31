import { describe, expect, it } from 'vitest';
import { chosenName, naturalAt, spellOf } from './spell';

describe('names of notes', () => {
  it('go to the line of fifths and back, for every key', () => {
    for (let d = 0; d <= 74; d++) for (const alter of [-1, 0, 1]) {
      const midi = naturalAt(d) + alter;
      if (midi >= 0 && midi <= 127) expect(chosenName(midi, spellOf(d, alter))).toEqual({ d, alter });
    }
    expect([spellOf(35, 0), spellOf(35, 1), spellOf(36, -1), spellOf(35, 2)]).toEqual([0, 7, -5, undefined]);
  });
  it('mean nothing on another key', () => {
    expect(chosenName(62, -5)).toBeNull();
    expect(chosenName(60, undefined)).toBeNull();
    expect(chosenName(60, 24)).toBeNull();
  });
});
