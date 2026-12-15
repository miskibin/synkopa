// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import type { Channel, Clip, Pattern, Project } from '../api/types';
import { gridLookups, patternPreview, refreshLookupPattern, trackClipsOf } from './playlistDraw';

function makeProject(clips: Clip[], patterns: Pattern[], trackCount = 3): Project {
  const tracks = Array.from({ length: trackCount }, (_, i) => ({
    id: i + 1,
    name: `Track ${i + 1}`,
    color: '#6b9be2',
    h: 48,
    muted: false,
    solo: false,
    arm: false,
  }));
  return {
    tracks,
    clips,
    patterns,
    channels: [],
    sources: [],
    automations: [],
    comps: [],
  } as unknown as Project;
}

describe('playlistDraw caches', () => {
  it('groups clips by track in z-order and invalidates on clipsDirty or new clips ref', () => {
    const c1 = { id: 1, track: 0, start: 0, len: 4, kind: 'pat', ref: 10 } as Clip;
    const c2 = { id: 2, track: 2, start: 4, len: 4, kind: 'pat', ref: 10 } as Clip;
    const c3 = { id: 3, track: 0, start: 2, len: 4, kind: 'pat', ref: 10 } as Clip;
    const p = makeProject([c1, c2, c3], []);
    const lookups = gridLookups(p);

    const first = trackClipsOf(lookups, p);
    expect(first[0].map(c => c.id)).toEqual([1, 3]);
    expect(first[1]).toEqual([]);
    expect(first[2].map(c => c.id)).toEqual([2]);
    // Second call with unchanged clips returns the cached index without rebuilding.
    expect(trackClipsOf(lookups, p)).toBe(first);

    // Mutating in place and flagging clipsDirty rebuilds the index.
    const c4 = { id: 4, track: 1, start: 8, len: 4, kind: 'pat', ref: 10 } as Clip;
    p.clips.push(c4);
    lookups.clipsDirty = true;
    const afterDirty = trackClipsOf(lookups, p);
    expect(afterDirty).not.toBe(first);
    expect(afterDirty[1].map(c => c.id)).toEqual([4]);

    // Replacing p.clips with a new array reference invalidates even if clipsDirty was false.
    const p2 = { ...p, clips: [c2, c1] } as Project;
    const afterRef = trackClipsOf(lookups, p2);
    expect(afterRef).not.toBe(afterDirty);
    expect(afterRef[0].map(c => c.id)).toEqual([1]);
    expect(afterRef[2].map(c => c.id)).toEqual([2]);
  });

  it('refreshes a single edited pattern without discarding unrelated pattern caches', () => {
    const p1 = { id: 1, name: 'P1', len: 4, notes: [] } as unknown as Pattern;
    const p2 = { id: 2, name: 'P2', len: 4, notes: [] } as unknown as Pattern;
    const p = makeProject([], [p1, p2]);
    const lookups = gridLookups(p);

    const cachedP1 = new Float32Array([0, 1, 2, 3]);
    const cachedP2 = new Float32Array([4, 5, 6, 7]);
    lookups.previews.set('1|0|4|46', cachedP1);
    lookups.previews.set('1|0|8|46', cachedP1);
    lookups.previews.set('2|0|4|46', cachedP2);
    lookups.patIcons.set(1, 'piano');
    lookups.patIcons.set(2, 'drums');

    const p1Edited = { id: 1, name: 'P1 edited', len: 8, notes: [] } as unknown as Pattern;
    refreshLookupPattern(lookups, p1Edited, 1);

    expect(lookups.pats.get(1)).toBe(p1Edited);
    expect(lookups.patIcons.has(1)).toBe(false);
    expect(lookups.previews.has('1|0|4|46')).toBe(false);
    expect(lookups.previews.has('1|0|8|46')).toBe(false);

    // Pattern 2 caches remain intact.
    expect(lookups.pats.get(2)).toBe(p2);
    expect(lookups.patIcons.get(2)).toBe('drums');
    expect(lookups.previews.get('2|0|4|46')).toBe(cachedP2);

    // Passing undefined deletes the removed pattern from lookups.
    refreshLookupPattern(lookups, undefined, 2);
    expect(lookups.pats.has(2)).toBe(false);
    expect(lookups.patIcons.has(2)).toBe(false);
    expect(lookups.previews.has('2|0|4|46')).toBe(false);
  });

  it('renders all 2,000 notes of a dense single-pattern preview without truncating the tail', () => {
    const ch = { id: 1, name: 'Lead', color: '#6b9be2' } as Channel;
    const chans = new Map([[1, ch]]);
    const notes = Array.from({ length: 2000 }, (_, i) => ({
      ch: 1,
      step: i * 0.25,
      len: 0.25,
      key: 60 + (i % 12),
      vel: 0.8,
    }));
    const rects = patternPreview({ id: 1, len: 500, notes }, chans, 46);
    expect(rects.length).toBe(2000 * 4);
  });
});
