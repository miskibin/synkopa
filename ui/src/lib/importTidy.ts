// What a MIDI or MusicXML import leaves tidy, for the in-browser mock: the engine's own is
// app/src/import_tidy.rs. Keep the two in step.
import type { AutoTarget, Channel, Id, Op, Project } from '../api/types';
import { emptyProject } from './factory';
import { freeInserts } from './mixer';

const srcPath = (p: Project, c: Channel) => (c.kind === 'sample' ? p.sources.find(s => s.id === c.source)?.path : undefined);
const same = (a: unknown, b: unknown) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
const sorted = (v: unknown): unknown => Array.isArray(v) ? v.map(sorted)
  : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)])) : v;

/** The project once `c` is gone and its insert has the plain name a new insert has. */
const without = (p: Project, c: Channel): Project => ({
  ...p, channels: (p.channels ?? []).filter(x => x.id !== c.id),
  inserts: p.inserts.map(m => (m.id === c.insert && m.name === c.name ? { ...m, name: `Insert ${m.id}` } : m)),
});

/** The starter channels (Kick, Clap, Hat, Snare) nobody has used or changed since the project was made. */
export function unusedStarter(p: Project): Channel[] {
  const fresh = emptyProject();
  const links = (c: Channel) => (t: AutoTarget) => ((t.kind === 'chanVol' || t.kind === 'chanPan') && t.id === c.id)
    || ((t.kind === 'insertVol' || t.kind === 'insertPan' || t.kind === 'insertWidth' || t.kind === 'insertEq') && t.id === c.insert);
  return (p.channels ?? []).filter(c => {
    const made = fresh.channels!.find(k => k.name === c.name);
    if (!made || made.kind !== 'sample' || c.kind !== 'sample' || srcPath(fresh, made) !== srcPath(p, c)) return false;
    if (c.insert != null && c.insert !== made.insert) return false;
    if (!same({ ...made, id: c.id, source: c.source, insert: c.insert }, c)) return false;
    const key = String(c.id), used = p.patterns.some(t => t.notes.some(n => n.ch === c.id) || [t.channelLoops, t.channelRates, t.channelLoopModes].some(m => m && key in m));
    if (used || (p.automations ?? []).some(a => links(c)(a.target)) || (p.ccMaps ?? []).some(m => links(c)(m.target))) return false;
    return c.insert == null || freeInserts(without(p, c)).some(m => m.id === c.insert);
  });
}

/** The ops that take the unused starter channels away and free their inserts, and the project after them. */
export function dropStarter(p: Project): { ops: Op[]; after: Project } {
  let after = p;
  const ops: Op[] = [];
  for (const c of unusedStarter(p)) {
    after = without(after, c);
    ops.push({ op: 'removeChannel', id: c.id });
    const m = after.inserts.find(x => x.id === (c.insert as Id | null));
    if (m) ops.push({ op: 'putInsert', insert: structuredClone(m) });
  }
  return { ops, after };
}

/** `wanted` with the repeats numbered: "Strings", "Strings 2" (after a digit "Violin 1 (2)"), also
 *  against the project's channels. A number never takes the name of another part. */
export function numbered(p: Project, wanted: readonly string[]): string[] {
  const key = (s: string) => s.trim().toLowerCase();
  const used = new Set((p.channels ?? []).map(c => key(c.name))), asked = new Set(wanted.map(key));
  return wanted.map(raw => {
    const w = raw.trim();
    let name = w;
    for (let k = 2; used.has(key(name)) || (k > 2 && asked.has(key(name))); k++) name = /\d$/.test(w) ? `${w} (${k})` : `${w} ${k}`;
    used.add(key(name));
    return name;
  });
}
