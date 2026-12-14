import { describe, expect, it } from 'vitest';
import type { Clip } from '../api/types';
import { laneOverlaps, OverlapCache } from './overlaps';

let nextId = 1;
const clip = (track: number, start: number, len: number, id = nextId++): Clip =>
  ({ id, kind: 'pat', ref: 1, track, start, len, offset: 0, muted: false, fadeIn: 0, fadeOut: 0, gain: 1 } as unknown as Clip);

describe('overlapping clips on a track', () => {
  it('finds nothing in an ordinary arrangement, touching ends included', () => {
    const o = laneOverlaps([clip(0, 0, 4), clip(0, 4, 4), clip(1, 0, 8), clip(0, 8, 4)]);
    expect(o.covers.size).toBe(0);
    expect(o.spans).toEqual([]);
  });
  it('counts an exact duplicate on the clip drawn on top', () => {
    const a = clip(0, 4, 4), b = clip(0, 4, 4), c = clip(0, 4, 4);
    const o = laneOverlaps([a, b, c]);
    expect([...o.covers]).toEqual([[c.id, 2]]); // c hides a and b
    expect(o.spans).toEqual([{ track: 0, a: 4, b: 8 }]);
  });
  it('counts a short clip hidden under a longer one drawn later', () => {
    const short = clip(2, 5, 1), long = clip(2, 4, 8);
    expect([...laneOverlaps([short, long]).covers]).toEqual([[long.id, 1]]);
  });
  it('does not count a clip drawn on top of a longer one (it is visible)', () => {
    const long = clip(0, 0, 8), short = clip(0, 2, 2);
    const o = laneOverlaps([long, short]);
    expect(o.covers.size).toBe(0);
    expect(o.spans).toEqual([{ track: 0, a: 2, b: 4 }]);
  });
  it('marks a partial overlap (a crossfade) as a span without hiding anything', () => {
    const o = laneOverlaps([clip(0, 0, 4), clip(0, 3, 4)]);
    expect(o.covers.size).toBe(0);
    expect(o.spans).toEqual([{ track: 0, a: 3, b: 4 }]);
  });
  it('merges a run of overlaps and keeps tracks apart', () => {
    const o = laneOverlaps([clip(0, 0, 4), clip(0, 2, 4), clip(0, 3, 4), clip(1, 0, 2), clip(1, 1, 2)]);
    expect(o.spans).toEqual([{ track: 0, a: 2, b: 6 }, { track: 1, a: 1, b: 2 }]);
  });
  it('keeps a long cover across expired clips and chooses the topmost near-equal start', () => {
    const short = clip(0, 8, 1), bed = clip(0, 0, 16), top = clip(0, 8 + 5e-7, 1);
    const late = clip(0, 8 + 2e-6, 2);
    const o = laneOverlaps([clip(0, 1, 1), clip(0, 4, 1), short, clip(0, 12, 1), bed, top, late]);
    expect(o.covers).toEqual(new Map([[bed.id, 3], [top.id, 1]]));
  });
  it('ignores clips of no length', () => {
    expect(laneOverlaps([clip(0, 0, 0), clip(0, 0, 4)]).spans).toEqual([]);
  });
  // timing is measured in ui/perf, not here: a wall-clock bound flakes on a busy machine
  it('handles a big arrangement (20 000 clips, one long clip under a lane)', () => {
    const cs: Clip[] = [clip(0, 0, 4000)];
    for (let t = 0; t < 40; t++) for (let k = 0; k < 500; k++) cs.push(clip(t, k * 4, 4));
    const o = laneOverlaps(cs);
    expect(o.covers.get(cs[1].id)).toBeUndefined();
    expect(o.spans.length).toBe(1);
  });
});

describe('Playlist overlap invalidation', () => {
  it('updates both tracks, including multiple moves and a removal before paint', () => {
    const cache = new OverlapCache();
    const clips = [clip(0, 0, 4), clip(0, 0, 4), clip(1, 1, 3), clip(2, 4, 2), clip(2, 5, 3)];
    const check = () => {
      const expected = laneOverlaps(clips), actual = cache.read(clips);
      expect(actual.covers).toEqual(expected.covers);
      expect([...actual.spans].sort((a, b) => a.track - b.track)).toEqual(expected.spans.sort((a, b) => a.track - b.track));
    };
    check();
    const first = cache.read(clips);
    cache.change(clips[0], { ...clips[0], gain: 0.2 });
    expect(cache.read(clips)).toBe(first);
    const move = (track: number) => {
      const next = { ...clips[1], track };
      cache.change(clips[1], next);
      clips[1] = next;
    };
    move(1);
    check();
    expect(cache.read(clips).spans.find(s => s.track === 2)).toBe(first.spans.find(s => s.track === 2));
    move(2);
    move(0);
    cache.change(clips.pop());
    check();
    const copy = { ...clips[3], id: 10000 };
    cache.change(undefined, copy);
    clips.push(copy);
    check();
    cache.clear();
    clips.reverse();
    check();
  });
});
