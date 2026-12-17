import { describe, expect, it } from 'vitest';
import { heldAfter, heldClears, heldLabel } from './midi';

describe('held MIDI keys', () => {
  it('tracks keys down and up, ascending, once per press', () => {
    let h: readonly number[] = [];
    h = heldAfter(h, 67, true); h = heldAfter(h, 60, true); h = heldAfter(h, 64, true);
    expect(h).toEqual([60, 64, 67]);
    h = heldAfter(h, 64, false);
    expect(h).toEqual([60, 67]);
    // overlapping notes of one pitch: the key stays held until the last one is released
    h = heldAfter(h, 60, true);
    expect(heldLabel(h)).toEqual(heldLabel([60, 67]));
    h = heldAfter(h, 60, false);
    expect(h).toEqual([60, 67]);
    h = heldAfter(h, 60, false);
    expect(h).toEqual([67]);
    expect(heldAfter(h, 50, false)).toEqual([67]); // a note-off for a key not held changes nothing
  });
  it('names one key, a known chord, or the lowest key and how many more', () => {
    expect(heldLabel([])).toBeNull();
    expect(heldLabel([48])).toEqual({ text: 'C3', chord: false });
    expect(heldLabel([61])).toEqual({ text: 'C#4', chord: false });
    expect(heldLabel([60, 64, 67])).toEqual({ text: 'C', chord: true });
    expect(heldLabel([60, 64, 67, 71])).toEqual({ text: 'Cmaj7', chord: true });
    expect(heldLabel([57, 60, 64])).toEqual({ text: 'Am', chord: true });
    expect(heldLabel([60, 63, 67, 74])).toEqual({ text: 'Cmadd9', chord: true });
    expect(heldLabel([63, 67, 72, 74])).toEqual({ text: 'Cmadd9', chord: true });
    expect(heldLabel([64, 67, 72])).toEqual({ text: 'C', chord: true });
    expect(heldLabel([60, 63, 67, 71])).toEqual({ text: 'CmMaj7', chord: true });
    expect(heldLabel([60, 65, 67, 70])).toEqual({ text: 'C7sus4', chord: true });
    expect(heldLabel([60, 61, 62])).toEqual({ text: 'C4+2', chord: false });
    expect(heldLabel([74, 60, 61])).toEqual({ text: 'C4+2', chord: false });
  });
  it('drops what was held when the keyboard goes away or another one takes its place', () => {
    const on = (id: string) => ({ connected: { id, name: id } }) as never;
    expect(heldClears('a', on('a'))).toBe(false); // a status tick of the same device keeps the keys
    expect(heldClears('a', { connected: null } as never)).toBe(true); // unplugged mid-chord
    expect(heldClears('a', null)).toBe(true);
    expect(heldClears('a', on('b'))).toBe(true); // switched straight to another device
  });
});
