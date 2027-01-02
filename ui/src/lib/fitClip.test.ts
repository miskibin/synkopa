import { describe, expect, it } from 'vitest';
import { samplerDefault, TOTAL_BEATS, type Clip, type Source } from '../api/types';
import { fitClip, nearestFit, parseBeats, partBounds, samplerPartClip } from './clipOps';

const clip = (p: Partial<Clip> = {}): Clip => ({ id: 1, track: 0, start: 4, len: 3, offset: 0, kind: 'audio', ref: 9, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false, ...p });

it('preserves the source offset and duration across a tempo change', () => {
  const song = { bpm: 120, tempoPoints: [{ beat: 12, bpm: 60 }] };
  expect(partBounds(clip({ offset: 2, len: 4 }), 20, song, false)).toEqual({ start: 20, offset: 1, len: 2 });
  expect(partBounds(clip({ start: 20, offset: 1, len: 2 }), 4, song, false)).toEqual({ start: 4, offset: 2, len: 4 });
  expect(partBounds(clip({ start: 0, offset: 2, len: 4 }), 20, song, true)).toEqual({ start: 20, offset: 1, len: 2 });
});

describe('fitClip', () => {
  it('stretches the clip to the length, keeping its start', () => {
    const a = fitClip(clip(), 8, 0)!, b = fitClip(clip(), 2, 0)!;
    expect(a).toMatchObject({ start: 4, len: 8, offset: 0 });
    expect(a.stretch).toBeCloseTo(8 / 3, 8);
    expect(b.len).toBe(2);
    expect(b.stretch).toBeCloseTo(2 / 3, 8);
  });
  it('keeps the same audio: offset and stretch scale together', () => {
    // a region 2 beats into an already 2× stretched clip, 4 beats long → 8 beats
    const f = fitClip(clip({ stretch: 2, offset: 2, len: 4 }), 8, 0)!;
    expect(f).toMatchObject({ stretch: 4, offset: 4, len: 8 });
    // the region in unstretched beats is the same
    expect(f.offset / f.stretch!).toBeCloseTo(2 / 2);
    expect(f.len / f.stretch!).toBeCloseTo(4 / 2);
  });
  it('keeps pitch, resample and the other settings', () => {
    expect(fitClip(clip({ pitch: 3, resample: true, gain: -2 }), 4, 0)).toMatchObject({ pitch: 3, resample: true, gain: -2 });
  });
  it('refuses lengths outside the stretch range or past the song end', () => {
    expect(fitClip(clip({ len: 1 }), 8, 0)).toBeNull(); // ×8
    expect(fitClip(clip({ len: 32 }), 4, 0)).toBeNull(); // ×⅛
    expect(fitClip(clip({ start: TOTAL_BEATS - 8, len: 4 }), 16, 0)).toBeNull(); // ×16 would reach past the cap
    expect(fitClip(clip({ kind: 'pat' }), 4, 0)).toBeNull();
  });
});

describe('parseBeats (a typed length)', () => {
  it('takes whole and decimal counts, with a point or a comma', () => {
    expect(['3', ' 7 ', '2.5', '2,5', '.5', '7.', '128'].map(x => parseBeats(x))).toEqual([3, 7, 2.5, 2.5, 0.5, 7, 128]);
  });
  it('refuses what is not a positive length', () => {
    for (const x of ['', ' ', '0', '0.0', '-3', '+3', 'NaN', 'Infinity', 'four', '3 beats', '1e3', '0x10', '1.2.3', '1,000,000', '0.001', '9'.repeat(400), String(TOTAL_BEATS + 1)])
      expect(parseBeats(x), JSON.stringify(x)).toBeNull();
    expect(parseBeats('129', 128)).toBeNull();
  });
  it('gives a clip exactly that length, and back', () => {
    const c = clip({ len: 4, offset: 2 });
    for (const beats of [3, 7, 2.5]) {
      const f = fitClip(c, parseBeats(String(beats))!, 0)!;
      expect(f).toMatchObject({ start: 4, len: beats });
      expect(f.offset / f.stretch!).toBeCloseTo(2, 8);
      expect(fitClip(f, 4, 0)).toMatchObject({ len: 4, offset: 2, stretch: 1 });
    }
  });
});

describe('nearestFit', () => {
  it('names the whole length nearest by ratio: fractions of a beat, beats, then whole bars', () => {
    expect(nearestFit(0.2)).toBe(0.25);
    expect(nearestFit(0.4)).toBe(0.5);
    expect(nearestFit(1.2)).toBe(1);
    expect(nearestFit(3.5)).toBe(4);
    expect(nearestFit(4)).toBe(4);
    expect(nearestFit(15)).toBe(16);
    expect(nearestFit(22)).toBe(24); // 5.5 bars: 6 bars is nearer by ratio than 5
    expect(nearestFit(26)).toBe(28);
    expect(nearestFit(1000)).toBe(128); // not past the longest length there is
    expect(nearestFit(1000, 40)).toBe(40);
    // the cap holds for the fractions of a beat too: 0.5 would run past the room there is
    expect(nearestFit(0.4)).toBe(0.5);
    expect(nearestFit(0.4, 0.4)).toBe(0.25);
    expect(nearestFit(3.5, 3)).toBe(2);
  });
});

describe('samplerPartClip', () => {
  const src = { id: 9, name: 'loop', path: 'loop.wav', dur: 8, sr: 48000, ch: 2, color: '#fff' } as Source; // 16 beats at 120
  const part = (s: Partial<ReturnType<typeof samplerDefault>>, clips: Clip[] = []) => samplerPartClip({ ...samplerDefault(), start: 0.25, end: 0.5, ...s }, src, clips, 120);
  it('plays the selected region of the file', () => {
    expect(part({ fadeInMs: 20, norm: true, polarity: true })).toMatchObject({ kind: 'audio', ref: 9, offset: 4, len: 4, fadeIn: 0.02, norm: true, rev: false, polarity: true });
    // reversed: the same audio, counted from the end of the file
    expect(part({ reverse: true })).toMatchObject({ offset: 8, len: 4, rev: true });
  });
  it('takes the sound the clips of the source share, and still plays the same audio', () => {
    expect(part({}, [clip({ rev: true, gain: -3 })])).toMatchObject({ offset: 8, len: 4, rev: true, gain: -3 });
  });
  it('keeps the length it is fitted to, if a clip can be that long', () => {
    expect(part({ length: 7, keepPitch: true })).toMatchObject({ len: 7, offset: 7, stretch: 1.75, resample: false });
    expect(part({ length: 2 })).toMatchObject({ len: 2, offset: 2, stretch: 0.5, resample: true });
    expect(part({ length: 64 })).toBeNull();
    expect(part({ semi: 12, fadeInMs: 20 })).toMatchObject({ len: 2, offset: 2, stretch: 0.5, fadeIn: 0.01, resample: true });
    expect(part({ length: 8, semi: 12 })).toMatchObject({ len: 4, stretch: 1, resample: true });
    expect(part({ length: 8, keepPitch: true, semi: 3, fine: 50, fadeOutMs: 20 })).toMatchObject({ len: 8, pitch: 3.5, fadeOut: 0.04 });
  });
});
