// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import type { Channel, Clip, Pattern, Project } from '../api/types';
import { compiledSig } from '../lib/signatures';
import { rulerBarStep } from '../ui/timeRuler';
import { barLinesDrawn, barLineStep, gridLookups, hasFades, hasOverlaps, patternPreview, refreshLookupPattern, trackClipsOf, type View } from './playlistDraw';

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

  it('keeps the notes of a wide score under the name bar and inside the clip', () => {
    // a full band: 17 instruments over 76 keys, in the Playlist's clips and the Browser's rows
    const chans = new Map(Array.from({ length: 17 }, (_, i) => [i + 1, { id: i + 1, name: `Part ${i + 1}`, color: '#6b9be2' } as Channel] as const));
    const notes = Array.from({ length: 76 }, (_, i) => [0, 1].map(k => ({ ch: (i % 17) + 1, step: i, len: 1, p: 24 + ((i + k) % 76), v: 0.8 }))).flat() as unknown as Pattern['notes'];
    for (const h of [3, 18, 33, 46, 90]) {
      const r = patternPreview({ id: 1, len: 19, notes }, chans, h);
      expect(r.length).toBe(notes.length * 4);
      const ys = Array.from({ length: notes.length }, (_, i) => r[i * 4 + 1]);
      expect(Math.min(...ys), `top at ${h}`).toBeGreaterThanOrEqual(0);
      expect(Math.max(...ys) + r[3], `bottom at ${h}`).toBeLessThanOrEqual(h);
      // the highest note is still above the lowest
      expect(new Set(ys).size).toBe(76);
    }
  });
});

describe('bar lines zoomed far out (#696)', () => {
  it('draws every bar at the usual zoom and thins out so lines stay 4 px apart', () => {
    expect(barLineStep(16)).toBe(1); // 4/4 at 4 px a beat: unchanged
    expect(barLineStep(4)).toBe(1);
    expect(barLineStep(3)).toBe(2);
    expect(barLineStep(0.4)).toBe(16);
    expect(barLineStep(0)).toBe(4096);
  });
});

describe('bar lines and ruler numbers zoomed far out: review fixes (#696)', () => {
  const map = compiledSig([{ beat: 0, num: 4, den: 4 }, { beat: 100, num: 3, den: 4 }]);
  it('a repaint of part of the grid draws exactly the lines a full paint draws there', () => {
    const full = barLinesDrawn(map, 0.5, 0, 400).filter(b => b < 80); // the span's end is not in it
    expect(barLinesDrawn(map, 0.5, 0, 80)).toEqual(full);
    // a span from the middle of a bar starts at that bar's line; inside it, the same lines
    const all = barLinesDrawn(map, 0.5, 0, 400), part = barLinesDrawn(map, 0.5, 90, 200);
    for (const b of part) expect(all).toContain(b);
    expect(part.filter(b => b >= 90)).toEqual(all.filter(b => b >= 90 && b < 200));
  });
  it('draws every bar line at 4 px a beat and above, in any meter', () => {
    const sixteenth = compiledSig([{ beat: 0, num: 1, den: 16 }]);
    expect(barLinesDrawn(sixteenth, 4, 0, 4)).toEqual([0, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 2.75, 3, 3.25, 3.5, 3.75]);
    expect(barLinesDrawn(map, 4, 0, 40).length).toBe(10);
    // below it the lines stay at least 4 px apart
    const far = barLinesDrawn(map, 0.1, 0, 1000);
    for (let i = 1; i < far.length; i++) expect((far[i] - far[i - 1]) * 0.1).toBeGreaterThanOrEqual(4 - 1e-9);
  });
  it('numbers bars 40 px apart or more however far out, and as before at 4 px a beat and above', () => {
    expect(rulerBarStep(16, 4)).toBe(4); // 4/4 at 4 px a beat: unchanged
    expect(rulerBarStep(1, 4)).toBe(32); // a 1/16 bar at 4 px a beat: unchanged
    for (const bw of [3, 1, 0.3, 0.06]) expect(rulerBarStep(4 * bw, bw) * 4 * bw).toBeGreaterThanOrEqual(40);
    expect(rulerBarStep(0.24, 0.06)).toBe(256);
  });
});

describe('whether the overlay has fades to show', () => {
  const clip = (o: Partial<Clip> = {}) => ({ id: 1, track: 1, start: 8, len: 4, kind: 'audio', fadeIn: 0, fadeOut: 0, ...o }) as unknown as Clip;
  const view = (o: Partial<View> = {}) => ({ offX: 0, offY: 0, W: 800, H: 144, bw: 20, spb: 0.5, tops: [0, 48, 96], sel: new Set(), editable: true, gripClip: null, ...o }) as unknown as View;
  const has = (c: Clip, v = view()) => hasFades(v, makeProject([c], []));

  it('a fade, or the grips of the clip being worked on', () => {
    expect(has(clip())).toBe(false);
    expect(has(clip({ fadeIn: 0.2 }))).toBe(true);
    expect(has(clip({ fadeOut: 0.2 }))).toBe(true);
    expect(has(clip(), view({ sel: new Set([1]) }))).toBe(true);
    expect(has(clip(), view({ gripClip: 1 }))).toBe(true);
    expect(has(clip(), view({ gripClip: 'all' }))).toBe(true);
    expect(has(clip(), view({ sel: new Set([1]), editable: false }))).toBe(false);
  });

  it('overlaps only where they are in view', () => {
    const c = clip(), p = makeProject([c], []), span = { covers: new Map(), spans: [{ track: 1, a: 8, b: 10 }] }, cover = { covers: new Map([[1, 1]]), spans: [] };
    expect(hasOverlaps(view(), p, { covers: new Map(), spans: [] })).toBe(false);
    for (const o of [span, cover]) {
      expect(hasOverlaps(view(), p, o)).toBe(true);
      expect(hasOverlaps(view({ offX: 400 }), p, o)).toBe(false);
      expect(hasOverlaps(view({ W: 100 }), p, o)).toBe(false);
      expect(hasOverlaps(view({ offY: 100 }), p, o)).toBe(false);
    }
  });

  it('not for a pattern, or a clip out of view', () => {
    expect(has(clip({ kind: 'pat', fadeIn: 0.2 } as Partial<Clip>))).toBe(false);
    expect(has(clip({ fadeIn: 0.2 }), view({ offX: 400 }))).toBe(false);
    expect(has(clip({ fadeIn: 0.2 }), view({ offY: 100 }))).toBe(false);
    expect(has(clip({ fadeIn: 0.2 }), view({ W: 100 }))).toBe(false);
  });
});
