// Playlist clip groups (FL Studio's "Group selected", Shift+G; "Ungroup", Alt+G). Clips sharing
// `Clip.group` are selected together: a click on one selects the group, so moving, copying,
// duplicating and deleting take the whole group (a chopped vocal and its automation clips).
// Ctrl+click picks one clip on its own. The engine dissolves a group left with one clip
// (`ops::normalize_groups`); copies get a new group of their own.
import type { Clip, Id, Op } from '../api/types';

/** `ids` with every other clip of their groups, in the project's paint order after `ids`. Unchanged
 *  (the same array) when none of them is grouped, so the common case costs one pass. */
export function withGroups(ids: readonly Id[], clips: readonly Clip[]): Id[] {
  if (!ids.length) return ids as Id[];
  const want = new Set(ids), groups = new Set<Id>();
  for (const c of clips) if (c.group != null && want.has(c.id)) groups.add(c.group);
  if (!groups.size) return ids as Id[];
  const out = [...ids];
  for (const c of clips) if (c.group != null && groups.has(c.group) && !want.has(c.id)) { out.push(c.id); want.add(c.id); }
  return out;
}

/** How many clips share clip `id`'s group (0 when it is not grouped). */
export function groupSize(clips: readonly Clip[], id: Id): number {
  const g = clips.find(c => c.id === id)?.group;
  return g == null ? 0 : clips.reduce((n, c) => n + (c.group === g ? 1 : 0), 0);
}

/** Copies of grouped clips (duplicate, paste, a Shift+drag copy) form groups of their own: each group
 *  among `copies` gets a fresh id, so the copy moves apart from the original. A copy whose group has no
 *  other clip among the copies is not grouped. */
export function regroupCopies(copies: Clip[], alloc: () => Id): Clip[] {
  if (!copies.some(c => c.group != null)) return copies;
  const n = new Map<Id, number>();
  for (const c of copies) if (c.group != null) n.set(c.group, (n.get(c.group) ?? 0) + 1);
  const fresh = new Map<Id, Id>();
  return copies.map(c => {
    if (c.group == null) return c;
    if (n.get(c.group)! < 2) { const { group: _g, ...rest } = c; return rest; }
    let g = fresh.get(c.group);
    if (g == null) { g = alloc(); fresh.set(c.group, g); }
    return { ...c, group: g };
  });
}

/** A clip made from `c` as a template (drawn, painted): one clip, not a member of `c`'s group. */
export function ungroupedCopy<T extends Clip>(c: T): T {
  if (c.group == null) return c;
  const { group: _g, ...rest } = c;
  return rest as T;
}

/** Group the clips `ids` (Shift+G): they become one new group; groups they belonged to merge into it.
 *  `null` with fewer than two clips. */
export function groupOps(clips: readonly Clip[], ids: readonly Id[], alloc: () => Id): Op | null {
  const want = new Set(withGroups(ids, clips));
  const members = clips.filter(c => want.has(c.id));
  if (members.length < 2) return null;
  const g = alloc();
  return { op: 'putClips', clips: members.map(c => ({ ...c, group: g })) };
}

/** Ungroup (Alt+G): every group any of `ids` belongs to is dissolved, all its clips. `null` when none is grouped. */
export function ungroupOps(clips: readonly Clip[], ids: readonly Id[]): Op | null {
  const want = new Set(ids), groups = new Set<Id>();
  for (const c of clips) if (c.group != null && want.has(c.id)) groups.add(c.group);
  if (!groups.size) return null;
  return { op: 'putClips', clips: clips.filter(c => c.group != null && groups.has(c.group)).map(c => ungroupedCopy({ ...c })) };
}

/** True when any of `ids` is grouped (the clip menu shows Ungroup). */
export const anyGrouped = (clips: readonly Clip[], ids: readonly Id[]) => {
  const want = new Set(ids);
  return clips.some(c => c.group != null && want.has(c.id));
};
