// Smart track naming and colour synchronisation (issue #559): reuses `ui/instIcons` to infer
// each track's instrument role, assigns a harmonious shade from that role's semantic colour
// family, and syncs unambiguous linked clips, Channel Rack channels and Mixer inserts in one
// undoable batch while preserving manual overrides and shared sources.
import type { Channel, Id, Insert, Op, Pattern, Project, Source, Track } from '../api/types';
import { INST_ICONS, channelIcon, patternIcon, sampleIcon, trackIcon, type SourceOf } from '../ui/instIcons';
import { isInRolePalette, nextRoleColor } from './color';
import { isDefaultInsertName } from './mixer';

const DEFAULT_TRACK_RE = /^\s*(?:Track|Ścieżka|Spur|Дорожка)\s+\d+\s*$/i;
const GENERIC_TAKE_RE = /^\s*Take\s+\d+\s*$/i;

/** A name the app gave a track ("Track 7", or blank): safe to replace with an inferred name. */
export const isDefaultTrackName = (name: string): boolean => !name.trim() || DEFAULT_TRACK_RE.test(name);

export interface SmartTrackPlan {
  ops: Op[];
  tracks: number;
  inserts: number;
  channels: number;
  sources: number;
  patterns: number;
}

function mostCommon(counts: ReadonlyMap<string, number>): string | null {
  let best: string | null = null, bn = 0;
  for (const [k, n] of counts) if (n > bn) { best = k; bn = n; }
  return best;
}

/**
 * Plans one undoable batch of ops that infers role/name/icon/colour for `targetIndices` (default:
 * every track in `project`) and synchronises unambiguous linked Mixer inserts, Channel Rack
 * channels and exclusive clip Patterns/Sources.
 */
export function planSmartTracks(project: Project, targetIndices?: readonly number[]): SmartTrackPlan {
  const indices = targetIndices
    ? [...new Set(targetIndices)].filter(i => i >= 0 && i < project.tracks.length)
    : project.tracks.map((_, i) => i);

  const srcs = new Map<Id, Source>(project.sources.map(s => [s.id, s]));
  const srcOf: SourceOf = id => srcs.get(id);
  const chans = new Map<Id, Channel>((project.channels ?? []).map(c => [c.id, c]));
  const pats = new Map<Id, Pattern>(project.patterns.map(p => [p.id, p]));
  const comps = new Map(project.comps?.map(c => [c.id, c]) ?? []);
  const inserts = new Map<Id, Insert>(project.inserts.map(m => [m.id, m]));

  // Track-level ownership sets to detect shared patterns, sources, channels and mixer inserts.
  const patTracks = new Map<Id, Set<number>>();
  const srcTracks = new Map<Id, Set<number>>();
  const chanTracks = new Map<Id, Set<number>>();
  const insertTracks = new Map<Id, Set<number>>();
  const insertChans = new Map<Id, Set<Id>>();
  const insertClipTracks = new Map<Id, Set<number>>();
  const insertIncomingSends = new Set<Id>();

  for (const m of project.inserts) {
    for (const send of m.sends ?? []) {
      if (send.to !== 0 && send.to !== m.id && send.gain > 0) insertIncomingSends.add(send.to);
    }
  }

  project.tracks.forEach((tr, ti) => {
    if (tr.insert !== 0) {
      if (!insertTracks.has(tr.insert)) insertTracks.set(tr.insert, new Set());
      insertTracks.get(tr.insert)!.add(ti);
    }
  });
  for (const ch of project.channels ?? []) {
    if (ch.insert != null && ch.insert !== 0) {
      if (!insertChans.has(ch.insert)) insertChans.set(ch.insert, new Set());
      insertChans.get(ch.insert)!.add(ch.id);
    }
  }
  for (const clip of project.clips) {
    if (clip.insert != null && clip.insert !== 0) {
      if (!insertClipTracks.has(clip.insert)) insertClipTracks.set(clip.insert, new Set());
      insertClipTracks.get(clip.insert)!.add(clip.track);
    }
    if (clip.kind === 'pat') {
      if (!patTracks.has(clip.ref)) patTracks.set(clip.ref, new Set());
      patTracks.get(clip.ref)!.add(clip.track);
      const pt = pats.get(clip.ref);
      if (pt) {
        for (const n of pt.notes) {
          if (!chanTracks.has(n.ch)) chanTracks.set(n.ch, new Set());
          chanTracks.get(n.ch)!.add(clip.track);
        }
      }
    } else if (clip.kind === 'audio') {
      if (!srcTracks.has(clip.ref)) srcTracks.set(clip.ref, new Set());
      srcTracks.get(clip.ref)!.add(clip.track);
    } else if (clip.kind === 'comp') {
      const cp = comps.get(clip.ref);
      if (cp) {
        for (const tk of cp.takes) {
          if (!srcTracks.has(tk.ref)) srcTracks.set(tk.ref, new Set());
          srcTracks.get(tk.ref)!.add(clip.track);
        }
      }
    }
  }

  const usedColors = project.tracks.map(t => t.color);
  const takenTrackNames = new Set(project.tracks.map(t => t.name.toLowerCase()));

  const trackUpdates = new Map<number, Track>();
  const insertUpdates = new Map<Id, Insert>();
  const channelUpdates = new Map<Id, Channel>();
  const patternUpdates = new Map<Id, Pattern>();
  const sourceUpdates = new Map<Id, Source>();

  const uniqueName = (base: string): string => {
    if (!takenTrackNames.has(base.toLowerCase())) {
      takenTrackNames.add(base.toLowerCase());
      return base;
    }
    for (let k = 2; ; k++) {
      const cand = `${base} ${k}`;
      if (!takenTrackNames.has(cand.toLowerCase())) {
        takenTrackNames.add(cand.toLowerCase());
        return cand;
      }
    }
  };

  for (const ti of indices) {
    const tr = project.tracks[ti];
    const clips = project.clips.filter(c => c.track === ti);

    // Gather channels, patterns and audio sources present on this track.
    const lanePatIds = new Set<Id>();
    const laneSrcIds = new Set<Id>();
    const laneChanIds = new Set<Id>();
    const clipRoleCounts = new Map<string, number>();

    for (const c of clips) {
      let role: string | null = null;
      if (c.kind === 'pat') {
        lanePatIds.add(c.ref);
        const pt = pats.get(c.ref);
        if (pt) {
          for (const n of pt.notes) laneChanIds.add(n.ch);
          role = patternIcon(pt, chans, srcOf);
        }
      } else if (c.kind === 'audio') {
        laneSrcIds.add(c.ref);
        const s = srcs.get(c.ref);
        if (s) role = sampleIcon(s);
      } else if (c.kind === 'comp') {
        const cp = comps.get(c.ref);
        if (cp) {
          for (const tk of cp.takes) {
            laneSrcIds.add(tk.ref);
            const s = srcs.get(tk.ref);
            const sr = s ? sampleIcon(s) : null;
            if (sr) clipRoleCounts.set(sr, (clipRoleCounts.get(sr) ?? 0) + 1);
          }
        }
      }
      if (role) clipRoleCounts.set(role, (clipRoleCounts.get(role) ?? 0) + 1);
    }

    // Also inspect an exclusive channel routed to this track's insert if the track has no clips yet.
    const soleChanOnTrack: Channel | undefined = laneChanIds.size === 1
      ? chans.get([...laneChanIds][0])
      : undefined;

    const inferredRole = trackIcon(tr)
      ?? mostCommon(clipRoleCounts)
      ?? (soleChanOnTrack ? channelIcon(soleChanOnTrack, srcOf) : null);

    if (!inferredRole) continue;

    // 1. Track name (preserve manual overrides)
    let nextName = tr.name;
    if (isDefaultTrackName(tr.name)) {
      let candidate: string | null = null;
      if (soleChanOnTrack && laneSrcIds.size === 0) {
        candidate = soleChanOnTrack.name;
      } else if (laneSrcIds.size === 1 && lanePatIds.size === 0) {
        const s = srcs.get([...laneSrcIds][0]);
        if (s && s.name.trim() && !GENERIC_TAKE_RE.test(s.name)) candidate = s.name.trim();
      }
      if (!candidate) candidate = INST_ICONS[inferredRole]?.label ?? null;
      if (candidate) nextName = uniqueName(candidate);
    }

    // 2. Track colour (preserve manual pick if already inside the inferred role's family)
    const nextColor = isInRolePalette(inferredRole, tr.color)
      ? tr.color
      : nextRoleColor(inferredRole, usedColors);
    if (nextColor !== tr.color) usedColors.push(nextColor);

    // 3. Track icon (set if unset; preserve explicit user choice)
    const nextIcon = tr.icon ?? inferredRole;

    if (nextName !== tr.name || nextColor !== tr.color || nextIcon !== tr.icon) {
      trackUpdates.set(ti, { ...tr, name: nextName, color: nextColor, icon: nextIcon });
    }

    // 4. Exclusive patterns on this track
    for (const pid of lanePatIds) {
      const owners = patTracks.get(pid);
      if (owners && owners.size === 1 && owners.has(ti)) {
        const pt = patternUpdates.get(pid) ?? pats.get(pid);
        if (pt && pt.color.toLowerCase() !== nextColor.toLowerCase()) {
          patternUpdates.set(pid, { ...pt, color: nextColor });
        }
      }
    }

    // 5. Exclusive audio sources on this track
    for (const sid of laneSrcIds) {
      const owners = srcTracks.get(sid);
      if (owners && owners.size === 1 && owners.has(ti)) {
        const s = sourceUpdates.get(sid) ?? srcs.get(sid);
        if (s && s.color.toLowerCase() !== nextColor.toLowerCase()) {
          sourceUpdates.set(sid, { ...s, color: nextColor });
        }
      }
    }

    // 6. Unambiguous single Channel Rack channel used exclusively on this track
    let exclusiveChanId: Id | null = null;
    if (soleChanOnTrack) {
      const chOwners = chanTracks.get(soleChanOnTrack.id);
      if (chOwners && chOwners.size === 1 && chOwners.has(ti)) {
        exclusiveChanId = soleChanOnTrack.id;
        const ch = channelUpdates.get(soleChanOnTrack.id) ?? soleChanOnTrack;
        if (ch.color.toLowerCase() !== nextColor.toLowerCase()) {
          channelUpdates.set(ch.id, { ...ch, color: nextColor });
        }
      }
    }

    // Helper: sync a non-Master insert if it belongs unambiguously to this track / exclusive channel.
    const maybeSyncInsert = (insId: Id, labelName: string) => {
      if (insId === 0) return;
      const m = insertUpdates.get(insId) ?? inserts.get(insId);
      if (!m) return;
      if (insertIncomingSends.has(insId)) return;
      const trUsers = insertTracks.get(insId);
      if (trUsers && [...trUsers].some(other => other !== ti)) return;
      const clipUsers = insertClipTracks.get(insId);
      if (clipUsers && [...clipUsers].some(other => other !== ti)) return;
      const chUsers = insertChans.get(insId);
      if (chUsers) {
        const allowed = exclusiveChanId != null ? new Set([exclusiveChanId]) : new Set<Id>();
        if ([...chUsers].some(cid => !allowed.has(cid))) return;
      }
      const nextInsName = isDefaultInsertName(m.name) ? labelName : m.name;
      const nextInsColor = nextColor;
      if (nextInsName !== m.name || nextInsColor.toLowerCase() !== m.color.toLowerCase()) {
        insertUpdates.set(insId, { ...m, name: nextInsName, color: nextInsColor });
      }
    };

    // 7. Linked Mixer insert on the track itself
    if (tr.insert !== 0) maybeSyncInsert(tr.insert, nextName);

    // 8. Linked Mixer insert on the exclusive channel (if routed to its own insert)
    if (exclusiveChanId != null) {
      const ch = chans.get(exclusiveChanId);
      if (ch?.insert != null && ch.insert !== 0 && ch.insert !== tr.insert) {
        maybeSyncInsert(ch.insert, ch.name);
      }
    }
  }

  const ops: Op[] = [
    ...[...trackUpdates.values()].map(track => ({ op: 'putTrack', track }) as Op),
    ...[...insertUpdates.values()].map(insert => ({ op: 'putInsert', insert }) as Op),
    ...[...channelUpdates.values()].map(channel => ({ op: 'putChannel', channel }) as Op),
    ...[...patternUpdates.values()].map(pattern => ({ op: 'putPattern', pattern }) as Op),
    ...[...sourceUpdates.values()].map(source => ({ op: 'putSource', source }) as Op),
  ];

  return {
    ops,
    tracks: trackUpdates.size,
    inserts: insertUpdates.size,
    channels: channelUpdates.size,
    sources: sourceUpdates.size,
    patterns: patternUpdates.size,
  };
}
