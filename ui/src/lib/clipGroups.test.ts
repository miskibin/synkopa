import { describe, expect, it } from 'vitest';
import type { Clip } from '../api/types';
import { anyGrouped, groupOps, groupSize, regroupCopies, ungroupedCopy, ungroupOps, withGroups } from './clipGroups';
import { newClip } from './clipOps';

const c = (id: number, group?: number): Clip => ({ ...newClip(id, 0, id, 1, 'pat', 1), ...(group != null ? { group } : {}) });
const clips = [c(1, 10), c(2, 10), c(3), c(4, 11), c(5, 11), c(6, 11)];

describe('clip groups', () => {
  it('a selection takes the rest of its groups', () => {
    expect(withGroups([1], clips)).toEqual([1, 2]);
    expect(withGroups([3], clips)).toEqual([3]);
    expect(withGroups([5, 3], clips).sort()).toEqual([3, 4, 5, 6]);
    expect(withGroups([], clips)).toEqual([]);
    expect(groupSize(clips, 4)).toBe(3);
    expect(groupSize(clips, 3)).toBe(0);
  });
  it('leaves an ungrouped selection as it is (one pass, same array)', () => {
    const ids = [3];
    expect(withGroups(ids, clips)).toBe(ids);
  });
  it('groups two or more clips into one new group, merging the groups they were in', () => {
    const op = groupOps(clips, [1, 3], () => 99)!;
    expect(op.op).toBe('putClips');
    const put = (op as { clips: Clip[] }).clips;
    expect(put.map(x => [x.id, x.group])).toEqual([[1, 99], [2, 99], [3, 99]]);
    expect(groupOps(clips, [3], () => 99)).toBeNull();
  });
  it('ungroups every group a selected clip is in', () => {
    const op = ungroupOps(clips, [5])!;
    const put = (op as { clips: Clip[] }).clips;
    expect(put.map(x => x.id)).toEqual([4, 5, 6]);
    expect(put.every(x => x.group === undefined)).toBe(true);
    expect(ungroupOps(clips, [3])).toBeNull();
    expect(anyGrouped(clips, [3])).toBe(false);
    expect(anyGrouped(clips, [3, 2])).toBe(true);
  });
  it('copies of a group form a new group; a lone copy of a member is not grouped', () => {
    let next = 500;
    const copies = regroupCopies([c(20, 10), c(21, 10), c(22, 11), c(23)], () => next++);
    expect(copies.map(x => x.group)).toEqual([500, 500, undefined, undefined]);
    const plain = [c(30)];
    expect(regroupCopies(plain, () => 1)).toBe(plain);
  });
  it('a clip drawn from a grouped template is not grouped', () => {
    expect(ungroupedCopy(c(1, 10)).group).toBeUndefined();
    const lone = c(3);
    expect(ungroupedCopy(lone)).toBe(lone);
  });
});
