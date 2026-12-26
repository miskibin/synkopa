// Non-overlapping FL-style "Split by channel" planner: splits a multi-channel pattern into one
// pattern per used channel, reuses completely empty default tracks below if available, and inserts
// fresh tracks below otherwise so existing clips on lower tracks are never overlapped. Destination
// tracks with default names also receive the channel's name, icon and semantic role colour.
import { VOL_UNITY, type Clip, type Id, type Op, type Pattern, type Project, type Track } from '../api/types';
import { channelIcon, type SourceOf } from '../ui/instIcons';
import { insertTrackOps, newTrack } from './clipOps';
import { isInRolePalette, nextRoleColor } from './color';
import { barOf, freshPatternName, laneFieldsOf, splitMinLen } from './pattern';
import { isDefaultTrackName } from './smartTrack';

export interface SplitPlan {
  ops: Op[];
  made: Pattern[];
  /** Track indices where new lanes were inserted (in order of insertion, for shifting UI state). */
  inserted: { at: number; newId: Id }[];
}

/** Whether lane `idx` is an untouched empty slot that Split by channel may reuse without shifting. */
function isReusableEmptyLane(p: Project, idx: number): boolean {
  const tr = p.tracks[idx];
  if (!tr || tr.muted || tr.solo || tr.arm || tr.consolidated || Math.abs(tr.vol - VOL_UNITY) > 1e-6) return false;
  if (!isDefaultTrackName(tr.name) || tr.insert !== 0 || tr.icon) return false;
  return !p.clips.some(c => c.track === idx)
    && !p.automations?.some(a => a.target.kind === 'trackVol' && a.target.id === tr.id);
}

/** Applies a minimal subset of track/clip/automation ops to our local working copy during planning. */
function applyLocalInsert(p: Project, at: number, newId: Id): Op[] {
  const ops = insertTrackOps(p, at, newId);
  // A consolidated track above the insertion can also be updated. Track IDs keep their slots.
  const tracks = new Map(p.tracks.map(t => [t.id, t]));
  for (const op of ops) {
    if (op.op === 'putTrack') tracks.set(op.track.id, op.track);
    if (op.op === 'putClips') {
      const moved = new Map(op.clips.map(c => [c.id, c]));
      p.clips = p.clips.map(c => moved.get(c.id) ?? c);
    }
    if (op.op === 'putAutomation' && p.automations) {
      const i = p.automations.findIndex(a => a.id === op.automation.id);
      if (i >= 0) p.automations[i] = op.automation;
    }
  }
  p.tracks = [...tracks.values()];
  return ops;
}

export function planSplitByChannel(
  project: Project,
  pt: Pattern,
  allocId: () => Id,
): SplitPlan | null {
  const byChannel = new Map<Id, Pattern['notes']>();
  for (const n of pt.notes) {
    const row = byChannel.get(n.ch);
    if (row) row.push({ ...n });
    else byChannel.set(n.ch, [{ ...n }]);
  }
  const used = (project.channels ?? []).filter(c => byChannel.has(c.id));
  if (used.length < 2) return null;

  const work = { ...project, tracks: project.tracks.slice(), automations: project.automations?.slice() };
  const srcs = new Map(work.sources.map(s => [s.id, s]));
  const srcOf: SourceOf = id => srcs.get(id);

  const patNames = new Set(work.patterns.map(p => p.name));
  const usedColors = work.tracks.map(t => t.color);
  const ops: Op[] = [];
  const minLen = splitMinLen(pt);
  const parts = used.map(c => {
    const role = channelIcon(c, srcOf);
    const color = isInRolePalette(role, c.color) ? c.color : nextRoleColor(role, usedColors);
    usedColors.push(color);
    const name = freshPatternName(patNames, `${pt.name} – ${c.name}`);
    patNames.add(name);
    const pattern: Pattern = {
      id: allocId(),
      name,
      color,
      len: pt.len,
      minLen,
      bar: barOf(pt),
      swing: pt.swing,
      notes: byChannel.get(c.id)!,
      ...laneFieldsOf(pt, c.id),
    };
    ops.push({ op: 'putPattern', pattern });
    return { pattern, channelName: c.name, role };
  });
  const made = parts.map(part => part.pattern);

  const inserted: { at: number; newId: Id }[] = [];
  const sourceTracks = [...new Set(work.clips.filter(c => c.kind === 'pat' && c.ref === pt.id).map(c => c.track))]
    .sort((a, b) => b - a); // descending so inserting below a lower track never shifts higher source tracks

  for (const t0 of sourceTracks) {
    const { insert, vol, muted, solo } = work.tracks[t0];
    for (const [k, { pattern, channelName, role }] of parts.entries()) {
      const idx = t0 + k;
      if (k > 0 && !isReusableEmptyLane(work, idx)) {
        const newId = allocId();
        if (idx === work.tracks.length) work.tracks.push(newTrack(newId, idx));
        else ops.push(...applyLocalInsert(work, idx, newId));
        inserted.push({ at: idx, newId });
      }
      const tr = work.tracks[idx];
      if (k === 0 && !isDefaultTrackName(tr.name)) continue;
      const updated: Track = {
        ...tr, name: channelName, color: pattern.color, icon: tr.icon ?? role,
        insert, vol, muted, solo,
      };
      work.tracks[idx] = updated;
      ops.push({ op: 'putTrack', track: updated });
    }
  }

  // Replace all original clips of `pt` (now at their post-shift track indices) with the split clips.
  const oldClips = work.clips.filter(c => c.kind === 'pat' && c.ref === pt.id);
  if (oldClips.length) {
    const replacements = new Map<Id, Clip[]>();
    for (const c of oldClips) {
      replacements.set(c.id, made.map((pattern, k) => ({ ...c, id: allocId(), track: c.track + k, ref: pattern.id })));
    }
    ops.push({ op: 'removeClips', ids: [...replacements.keys()] }, { op: 'putClips', clips: [...replacements.values()].flat() });
    // Unfreeze unmutes clips by ID. A muted original now stands for all its parts.
    for (const track of work.tracks) {
      const rec = track.consolidated;
      if (!rec?.clips.some(id => replacements.has(id))) continue;
      const clips = rec.clips.flatMap(id => replacements.get(id)?.map(c => c.id) ?? [id]);
      ops.push({ op: 'putTrack', track: { ...track, consolidated: { ...rec, clips } } });
    }
  }
  ops.push({ op: 'removePattern', id: pt.id });

  return { ops, made, inserted };
}
