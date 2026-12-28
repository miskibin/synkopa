import type { Id, Op, Project } from '../api/types';

const linkOps = new Set<Op['op']>(['putTrack', 'putChannel', 'putInsert', 'removeInsert', 'removeChannel', 'removeSource']);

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
