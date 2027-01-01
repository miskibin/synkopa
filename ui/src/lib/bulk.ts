// What the bulk commands of the Playlist's tracks, the mixer and the Channel Rack work out before they
// edit: which items nothing uses ("Select unused"), and how several tracks become one group.
import type { Channel, Id, Project, Track } from '../api/types';
import { insertsInUse } from './mixer';
import { groupLanes, groupSpan, isSub } from './trackGroups';

/** Tracks with no clip and no instrument of their own. A group's first track counts with its sub-tracks. One track always stays. */
export function unusedTracks(p: Project): Id[] {
  const busy = new Set(p.clips.map(c => c.track));
  const controlled = new Set<Id>();
  for (const { target } of [...p.automations ?? [], ...p.ccMaps ?? []]) if (target.kind === 'trackVol') controlled.add(target.id);
  const empty = (i: number) => !busy.has(i) && !controlled.has(p.tracks[i].id) && p.tracks[i].instrumentChannel == null && !p.tracks[i].arm;
  const out = p.tracks.filter((_, i) => (isSub(p.tracks, i) ? empty(i) : groupLanes(p.tracks, i).every(empty))).map(t => t.id);
  return out.length === p.tracks.length ? out.slice(1) : out;
}

/** Inserts nothing plays into, listens to or moves, and that hold no effect (their names and faders do not matter). */
export function unusedInserts(p: Project): Id[] {
  const used = insertsInUse(p);
  return p.inserts.filter(m => m.id !== 0 && !used.has(m.id) && !m.fx.length).map(m => m.id);
}

/** Channels with no notes, instrument track, controller, automation or Patcher connection. */
export function unusedChannels(p: Project, chans: readonly Channel[]): Id[] {
  const played = new Set(p.patterns.flatMap(pt => pt.notes.map(n => n.ch)));
  for (const t of p.tracks) if (t.instrumentChannel != null) played.add(t.instrumentChannel);
  for (const { target } of [...p.automations ?? [], ...p.ccMaps ?? []]) {
    if ('chanId' in target) played.add(target.chanId);
    else if (target.kind === 'chanVol' || target.kind === 'chanPan') played.add(target.id);
  }
  // a Patcher channel sounds through the channels inside it
  return chans.filter(c => !played.has(c.id) && !c.func?.layer).map(c => c.id);
}

/**
 * Tracks `sel` as one group, led by the topmost: a selected group comes whole, a selected sub-track
 * leaves its group, and the new group stands where the first of them was (below the group it left).
 * `null` when there are fewer than two tracks to join.
 */
export function planGroupTracks(ts: readonly Track[], sel: readonly number[]): { order: number[]; grouped: boolean[] } | null {
  const set = new Set(sel.flatMap(i => (isSub(ts, i) ? [i] : groupLanes(ts, i))));
  if (set.size < 2) return null;
  const joined = [...set].sort((a, b) => a - b), first = joined[0];
  const gap = isSub(ts, first) ? groupSpan(ts, first)[1] + 1 : first;
  const rest = ts.map((_, k) => k).filter(k => !set.has(k));
  const order = [...rest.filter(k => k < gap), ...joined, ...rest.filter(k => k >= gap)];
  return { order, grouped: order.map(k => (set.has(k) ? k !== first : isSub(ts, k))) };
}
