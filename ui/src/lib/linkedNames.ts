// Which Playlist track, Channel Rack channel and Mixer insert are one sound, so that renaming any of
// them renames the others. An Instrument track is (the engine keeps those in step by itself);
// so is a track and a channel that play nothing but each other, or that are alone on one insert. Like
// Auto-name & color (lib/smartTrack.ts), anything shared — a bus, a drum track of several
// channels, a channel heard on two tracks — is not one sound: its names stay the user's.
import type { Channel, Id, Insert, Project, Track } from '../api/types';

export type Named = { kind: 'track' | 'channel' | 'insert'; id: Id };
export interface LinkedNames { track?: Track; channel?: Channel; insert?: Insert }

/** The tracks (by index) whose pattern clips play channel `ch`. */
function lanesOf(p: Project, ch: Id): Set<number> {
  const pats = new Set(p.patterns.filter(pt => pt.notes.some(n => n.ch === ch)).map(pt => pt.id));
  return new Set(p.clips.filter(c => c.kind === 'pat' && pats.has(c.ref)).map(c => c.track));
}

/** Whether nothing but channel `ch` sounds on track `lane` (automation clips make no sound). */
function playsOnly(p: Project, lane: number, ch: Id): boolean {
  const pats = new Set<Id>();
  for (const c of p.clips) {
    if (c.track !== lane || c.kind === 'auto') continue;
    if (c.kind !== 'pat') return false;
    pats.add(c.ref);
  }
  return p.patterns.every(pt => !pats.has(pt.id) || pt.notes.every(n => n.ch === ch));
}

/** The one track channel `c` belongs to, if there is no doubt about it. */
function trackOf(p: Project, c: Channel): Track | undefined {
  const linked = p.tracks.find(t => t.instrumentChannel === c.id);
  if (linked) return linked;
  const lanes = lanesOf(p, c.id);
  if (lanes.size > 1) return;
  const [lane] = lanes;
  const free = (t: Track | undefined) => (t && t.instrumentChannel == null ? t : undefined);
  if (lane != null && playsOnly(p, lane, c.id)) return free(p.tracks[lane]);
  // routed together: alone with one track on an insert, and nothing else heard on that track
  if (!c.insert) return;
  const on = p.tracks.filter(t => t.insert === c.insert);
  if (on.length !== 1 || (p.channels ?? []).some(x => x.id !== c.id && x.insert === c.insert)) return;
  const at = p.tracks.indexOf(on[0]);
  return (lane == null || lane === at) && playsOnly(p, at, c.id) ? free(on[0]) : undefined;
}

/** The insert that carries only this track and / or channel. */
function insertOf(p: Project, t: Track | undefined, c: Channel | undefined): Insert | undefined {
  if (c?.func?.layer) return; // a Patcher's instruments share its bus
  const id = c?.insert ?? t?.insert;
  const m = id ? p.inserts.find(x => x.id === id) : undefined;
  if (!m || (t && c && t.instrumentChannel === c.id)) return m;
  const shared = p.tracks.some(x => x.insert === id && x.id !== t?.id)
    || (p.channels ?? []).some(x => x.insert === id && x.id !== c?.id)
    || p.clips.some(x => x.insert === id && p.tracks[x.track]?.id !== t?.id)
    || p.inserts.some(x => x.sends?.some(s => s.to === id && s.gain > 0));
  return shared ? undefined : m;
}

function groupOfTrack(p: Project, t: Track): LinkedNames {
  const mine = (p.channels ?? []).filter(c => trackOf(p, c)?.id === t.id);
  const channel = mine.find(c => c.id === t.instrumentChannel) ?? (mine.length === 1 ? mine[0] : undefined);
  return { track: t, channel, insert: insertOf(p, t, channel) };
}
function groupOfChannel(p: Project, c: Channel): LinkedNames {
  const t = trackOf(p, c), g = t && groupOfTrack(p, t);
  return g?.channel?.id === c.id ? g : { channel: c, insert: insertOf(p, undefined, c) };
}

/** `what` with everything that shares its name; only itself when it is shared or stands alone. */
export function linkedNames(p: Project, what: Named): LinkedNames {
  if (what.kind === 'track') {
    const t = p.tracks.find(x => x.id === what.id);
    return t ? groupOfTrack(p, t) : {};
  }
  if (what.kind === 'channel') {
    const c = p.channels?.find(x => x.id === what.id);
    return c ? groupOfChannel(p, c) : {};
  }
  const insert = p.inserts.find(x => x.id === what.id);
  if (!insert || insert.id === 0) return { insert };
  for (const c of p.channels ?? []) if (c.insert === insert.id) {
    const g = groupOfChannel(p, c);
    if (g.insert?.id === insert.id) return g;
  }
  for (const t of p.tracks) if (t.insert === insert.id) {
    const g = groupOfTrack(p, t);
    if (g.insert?.id === insert.id) return g;
  }
  return { insert };
}
