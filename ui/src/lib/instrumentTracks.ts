import type { Id, Op, Project, Track } from '../api/types';

const linkOps = new Set<Op['op']>(['putTrack', 'putChannel', 'putInsert', 'removeInsert', 'removeChannel', 'removeSource']);

/** The linked lanes as they are now: taken before a batch, for `releaseEndedLinks` after it. */
export const linkedLanes = (p: Project) => p.tracks.filter(t => t.instrumentChannel != null)
  .map(({ instrumentChannel, insert, solo, muted }) => ({ channel: instrumentChannel!, insert, solo, muted }));

/** Mirrors ops.rs release_ended_links: a link that ended in the batch takes its mirrored solo off
 *  the channel and the strip, and its mute off the strip. The lane keeps its own, and a muted
 *  instrument stays muted. Copy on write, as below. */
export function releaseEndedLinks(before: ReturnType<typeof linkedLanes>, p: Project) {
  for (const t of before) {
    if (!t.solo && !t.muted) continue;
    const linked = (is: (x: Track) => boolean) => p.tracks.some(x => x.instrumentChannel != null && is(x));
    if (t.solo && !linked(x => x.instrumentChannel === t.channel) && p.channels?.some(c => c.id === t.channel && c.solo)) {
      p.channels = p.channels.map(c => (c.id === t.channel ? { ...c, solo: false } : c));
    }
    const m = p.inserts.find(x => x.id === t.insert && x.id !== 0);
    if (m && ((t.solo && m.solo) || (t.muted && m.muted)) && !linked(x => x.insert === t.insert)) {
      p.inserts = p.inserts.map(x => (x === m ? { ...m, solo: m.solo && !t.solo, muted: m.muted && !t.muted } : x));
    }
  }
}

/** Mirrors ops.rs sync_instrument_tracks. Resolve only the final routing (a lane move
 * temporarily duplicates the link). Copy on write so the optimistic store sees the edit. */
export function syncInstrumentTracks(p: Project, ops: readonly Op[]) {
  if (!ops.some(op => linkOps.has(op.op)) || !p.tracks.some(t => t.instrumentChannel != null || t.instrumentPattern != null)) return;
  const linked = new Set<Id>();
  const tracks = p.tracks, channels = p.channels ?? [], inserts = p.inserts;
  for (const [i, t] of tracks.entries()) {
    const id = t.instrumentChannel;
    if (t.instrumentPattern != null && (id == null ||
      (ops.some(o => o.op === 'putTrack' && o.track.id === t.id) && !p.patterns.some(pt => pt.id === t.instrumentPattern)))) {
      if (p.tracks === tracks) p.tracks = tracks.slice();
      const next = { ...t };
      delete next.instrumentPattern;
      p.tracks[i] = next;
    }
    if (id == null) continue;
    if (ops.length === 1 && ((ops[0].op === 'putInsert' && ops[0].insert.id !== t.insert)
      || (ops[0].op === 'putChannel' && ops[0].channel.id !== id))) continue;
    const ci = channels.findIndex(c => c.id === id && c.insert === t.insert);
    const mi = inserts.findIndex(m => m.id === t.insert && m.id !== 0);
    if (ci < 0 || mi < 0 || linked.has(t.insert)) {
      if (p.tracks === tracks) p.tracks = tracks.slice();
      const next = { ...t };
      delete next.instrumentChannel;
      delete next.instrumentPattern;
      p.tracks[i] = next;
      continue;
    }
    linked.add(t.insert);
    const c = channels[ci], m = inserts[mi];
    let source: typeof t | typeof c | typeof m | undefined;
    for (const o of ops) {
      if (o.op === 'putTrack' && o.track.id === t.id) source = t;
      if (o.op === 'putChannel' && o.channel.id === id) source = c;
      if (o.op === 'putInsert' && o.insert.id === m.id) source = m;
    }
    if (!source) continue;
    const { name, color, solo } = source;
    const muted = 'mute' in source ? source.mute : source.muted;
    const differs = (x: typeof t | typeof c | typeof m) => x.name !== name || x.color !== color || x.solo !== solo;
    if (differs(t) || t.muted !== muted) {
      if (p.tracks === tracks) p.tracks = tracks.slice();
      p.tracks[i] = { ...p.tracks[i], name, color, solo, muted };
    }
    if (differs(c) || c.mute !== muted) {
      if (p.channels === channels) p.channels = channels.slice();
      p.channels![ci] = { ...c, name, color, solo, mute: muted };
    }
    if (differs(m) || m.muted !== muted) {
      if (p.inserts === inserts) p.inserts = inserts.slice();
      p.inserts[mi] = { ...m, name, color, solo, muted };
    }
  }
}
