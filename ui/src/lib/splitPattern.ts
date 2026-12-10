// Non-overlapping FL-style "Split by channel" planner: splits a multi-channel pattern into one
// pattern per used channel, reuses completely empty default tracks below if available, and inserts
// fresh tracks below otherwise so existing clips on lower tracks are never overlapped. Destination
// tracks with default names also receive the channel's name, icon and semantic role colour.
import type { Channel, Clip, Id, Op, Pattern, Project, Track } from '../api/types';
import { channelIcon, type SourceOf } from '../ui/instIcons';
import { insertTrackOps, newTrack } from './clipOps';
import { isInRolePalette, nextRoleColor } from './color';
import { barOf, laneFieldsOf } from './pattern';
import { isDefaultTrackName } from './smartTrack';

export interface SplitPlan {
  ops: Op[];
  made: Pattern[];
  /** Track indices where new lanes were inserted (in order of insertion, for shifting UI state). */
  inserted: { at: number; newId: Id }[];
}

function freshPatternName(existing: ReadonlySet<string>, base: string): string {
  if (!existing.has(base)) return base;
  for (let k = 2; ; k++) {
    const cand = `${base} ${k}`;
    if (!existing.has(cand)) return cand;
  }
}

/** Whether lane `idx` is an untouched empty slot that Split by channel may reuse without shifting. */
function isReusableEmptyLane(p: Project, idx: number, ignorePatId: Id): boolean {
  const tr = p.tracks[idx];
  if (!tr) return false;
  if (!isDefaultTrackName(tr.name) || tr.insert !== 0 || tr.icon) return false;
  return !p.clips.some(c => c.track === idx && !(c.kind === 'pat' && c.ref === ignorePatId));
}

/** Applies a minimal subset of track/clip/automation ops to our local working copy during planning. */
function applyLocalInsert(p: Project, at: number, newId: Id): Op[] {
  const ops = insertTrackOps(p, at, newId);
  // Mirror the exact same state change on `p` so subsequent insertions see updated indices & ids.
  const ts = p.tracks, n = ts.length;
  const contents = [...ts.slice(0, at), newTrack(0, n), ...ts.slice(at)];
  for (let j = at; j < n; j++) {
    const src = contents[j];
    p.tracks[j] = { ...src, id: ts[j].id, name: j === at ? 'Track ' + (n + 1) : src.name };
  }
  p.tracks.push({ ...contents[n], id: newId });
  for (const c of p.clips) if (c.track >= at) c.track += 1;
  for (const au of p.automations ?? []) {
    const tgt = au.target;
    if (tgt.kind !== 'trackVol') continue;
    const old = ts.findIndex(tr => tr.id === tgt.id);
    if (old < at) continue;
    au.target = { kind: 'trackVol', id: old + 1 < n ? ts[old + 1].id : newId };
  }
  return ops;
}

export function planSplitByChannel(
  project: Project,
  pt: Pattern,
  allocId: () => Id,
): SplitPlan | null {
  const used = (project.channels ?? []).filter(c => pt.notes.some(n => n.ch === c.id));
  if (used.length < 2) return null;

  // Deep clone the parts we mutate locally during planning.
  const work: Project = JSON.parse(JSON.stringify(project)) as Project;
  const srcs = new Map(work.sources.map(s => [s.id, s]));
  const srcOf: SourceOf = id => srcs.get(id);

  const patNames = new Set(work.patterns.map(p => p.name));
  const usedColors = work.tracks.map(t => t.color);
  const ops: Op[] = [];
  const made: Pattern[] = [];
  const chanMeta: { ch: Channel; role: string; color: string }[] = [];

  for (const c of used) {
    const role = channelIcon(c, srcOf);
    const color = isInRolePalette(role, c.color) ? c.color : nextRoleColor(role, usedColors);
    usedColors.push(color);
    const name = freshPatternName(patNames, `${pt.name} – ${c.name}`);
    patNames.add(name);
    const np: Pattern = {
      id: allocId(),
      name,
      color,
      len: pt.len,
      minLen: pt.minLen ?? barOf(pt),
      bar: barOf(pt),
      swing: pt.swing,
      notes: pt.notes.filter(n => n.ch === c.id).map(n => ({ ...n })),
      ...laneFieldsOf(pt, c.id),
    };
    made.push(np);
    chanMeta.push({ ch: c, role, color });
    ops.push({ op: 'putPattern', pattern: np });
  }

  const inserted: { at: number; newId: Id }[] = [];
  const sourceTracks = [...new Set(work.clips.filter(c => c.kind === 'pat' && c.ref === pt.id).map(c => c.track))]
    .sort((a, b) => b - a); // descending so inserting below a lower track never shifts higher source tracks

  const styledTracks = new Map<Id, Track>();

  for (const t0 of sourceTracks) {
    // Ensure lanes t0 + 1 .. t0 + made.length - 1 are free without overlapping existing clips.
    for (let k = 1; k < made.length; k++) {
      const slot = t0 + k;
      if (slot >= work.tracks.length) {
        const nt = newTrack(allocId(), work.tracks.length);
        work.tracks.push(nt);
        ops.push({ op: 'putTrack', track: nt });
      } else if (!isReusableEmptyLane(work, slot, pt.id)) {
        const newId = allocId();
        ops.push(...applyLocalInsert(work, slot, newId));
        inserted.push({ at: slot, newId });
      }
    }

    // Auto-name, colour and icon destination tracks that still have default names.
    for (let k = 0; k < made.length; k++) {
      const idx = t0 + k;
      const tr = work.tracks[idx];
      if (!tr) continue;
      const { ch, role, color } = chanMeta[k];
      if (isDefaultTrackName(tr.name)) {
        const updated: Track = { ...tr, name: ch.name, color, icon: tr.icon ?? role };
        work.tracks[idx] = updated;
        styledTracks.set(updated.id, updated);
      }
    }
  }

  for (const tr of styledTracks.values()) {
    ops.push({ op: 'putTrack', track: tr });
  }

  // Replace all original clips of `pt` (now at their post-shift track indices) with the split clips.
  const oldClips = work.clips.filter(c => c.kind === 'pat' && c.ref === pt.id);
  const newClips: Clip[] = [];
  for (const c of oldClips) {
    for (let k = 0; k < made.length; k++) {
      newClips.push({ ...c, id: allocId(), track: c.track + k, ref: made[k].id });
    }
  }
  if (oldClips.length) {
    ops.push({ op: 'removeClips', ids: oldClips.map(c => c.id) }, { op: 'putClips', clips: newClips });
  }
  ops.push({ op: 'removePattern', id: pt.id });

  return { ops, made, inserted };
}
