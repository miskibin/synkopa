import { describe, expect, it } from 'vitest';
import { heldAfter, heldLabel } from './midi';

describe('held MIDI keys', () => {
  it('tracks keys down and up, ascending, without duplicates', () => {
    let h: readonly number[] = [];
    h = heldAfter(h, 67, true); h = heldAfter(h, 60, true); h = heldAfter(h, 64, true); h = heldAfter(h, 60, true);
    expect(h).toEqual([60, 64, 67]);
    h = heldAfter(h, 64, false);
    expect(h).toEqual([60, 67]);
    expect(heldAfter(h, 50, false)).toEqual([60, 67]); // a note-off for a key not held changes nothing
  });
  it('names one key, a known chord, or the lowest key and how many more', () => {
    expect(heldLabel([])).toBeNull();
    expect(heldLabel([48])).toEqual({ text: 'C3', chord: false });
    expect(heldLabel([61])).toEqual({ text: 'C#4', chord: false });
    const c = heldLabel([60, 64, 67])!;
    expect(c.chord).toBe(true);
    expect(c.text.startsWith('C')).toBe(true);
    expect(heldLabel([60, 61, 62])).toEqual({ text: 'C4+2', chord: false });
  });
});
