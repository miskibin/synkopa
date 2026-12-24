// A mixer strip dropped on a Playlist clip: which clips it routes (lib/mixer.ts `routeClipsTo`).
import { describe, expect, it } from 'vitest';
import type { Clip } from '../api/types';
import { newClip } from './clipOps';
import { routeClipsTo } from './mixer';

const clip = (id: number, kind: Clip['kind'], ref: number, insert?: number): Clip => ({ ...newClip(id, 0, id, 1, kind, ref), insert });
const clips = [clip(1, 'audio', 10), clip(2, 'audio', 10, 5), clip(3, 'audio', 11), clip(4, 'comp', 20), clip(5, 'comp', 20), clip(6, 'pat', 1), clip(7, 'auto', 1)];
const changed = (r: ReturnType<typeof routeClipsTo>) => r?.ops().flatMap(o => (o.op === 'putClips' ? o.clips.map(c => [c.id, c.insert]) : []));

describe('routeClipsTo', () => {
  it('takes every clip of the sample, changing only those that play elsewhere', () => {
    const r = routeClipsTo(clips, 1, [], 5);
    expect(r?.ids).toEqual([1, 2]);
    expect(changed(r)).toEqual([[1, 5]]);
  });
  it('a comp routes only itself, not its copies', () => {
    expect(changed(routeClipsTo(clips, 4, [], 5))).toEqual([[4, 5]]);
  });
  it('a target in the selection takes the selected recordings, never patterns or automation', () => {
    expect(changed(routeClipsTo(clips, 3, [3, 4, 6, 7], 8))).toEqual([[3, 8], [4, 8]]);
    expect(routeClipsTo(clips, 3, [1, 4], 8)?.ids).toEqual([3]);
  });
  it('nothing to change when it already plays there; null for a clip without an insert of its own', () => {
    expect(routeClipsTo([clip(1, 'audio', 10, 5)], 1, [], 5)).toMatchObject({ ids: [1], changed: 0 });
    expect(routeClipsTo(clips, 6, [], 5)).toBeNull();
    expect(routeClipsTo(clips, 7, [], 5)).toBeNull();
    expect(routeClipsTo(clips, 99, [], 5)).toBeNull();
  });
});
