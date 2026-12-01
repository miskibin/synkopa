// The song's key as its notes sound: mirrors `crates/engine/src/project_key.rs` (notes) and
// `music.rs` (the key profiles) for the browser preview, which has no audio to listen to.
// The app asks the engine (`projectKey`), which also hears the audio clips.
import type { Channel, Project, ProjectKey } from '../api/types';
import { factoryFile } from './factory';

const MAJOR = [0.238, 0.006, 0.111, 0.006, 0.137, 0.094, 0.016, 0.214, 0.009, 0.080, 0.008, 0.081];
const MINOR = [0.220, 0.006, 0.104, 0.123, 0.019, 0.103, 0.012, 0.214, 0.062, 0.022, 0.061, 0.052];
const MIN_NOTES = 8, MIN_PITCH_CLASSES = 4, MIN_CONFIDENCE = 0.3, MARGIN = 0.08;

function pearson(x: number[], p: number[], shift: number): number {
  const mx = x.reduce((a, b) => a + b, 0) / 12, mp = p.reduce((a, b) => a + b, 0) / 12;
  let s = 0, a2 = 0, b2 = 0;
  for (let i = 0; i < 12; i++) {
    const a = x[i] - mx, b = p[(i + 12 - shift) % 12] - mp;
    s += a * b; a2 += a * a; b2 += b * b;
  }
  return a2 <= 0 || b2 <= 0 ? 0 : s / Math.sqrt(a2 * b2);
}
const norm = (c: number[]) => { const m = Math.max(...c); return m > 0 ? c.map(v => v / m) : null; };
export const keyScore = (c: number[], root: number, minor: boolean) => { const n = norm(c); return n ? pearson(n, minor ? MINOR : MAJOR, root % 12) : 0; };

/** engine `music::estimate_key` */
export function estimateKey(c: number[]): { root: number; minor: boolean; confidence: number } | null {
  const n = norm(c); if (!n) return null;
  const all = Array.from({ length: 12 }, (_, r) => [{ root: r, minor: false, score: pearson(n, MAJOR, r) }, { root: r, minor: true, score: pearson(n, MINOR, r) }]).flat()
    .sort((a, b) => b.score - a.score);
  const [best, second] = all;
  const clamp = (v: number) => Math.min(1, Math.max(0, v));
  return { root: best.root, minor: best.minor, confidence: clamp(clamp((best.score - second.score) * 10) * 0.5 + clamp(best.score) * 0.5) };
}

const modeOf = (scale: number): boolean | null => (scale === 1 || scale === 3 ? false : scale === 2 || scale === 4 ? true : null);

function pitchClass(p: Project, ch: Channel, key: number): number | null {
  if (ch.kind !== 'sample') return ((key % 12) + 12) % 12;
  if (ch.slices?.length) return null;
  const src = p.sources.find(s => s.id === ch.source);
  const f = src ? factoryFile(src.path) : undefined;
  if (!f?.pitched) return null;
  return (((f.root + key - ch.root + (ch.sampler?.semi ?? 0)) % 12) + 12) % 12;
}

/** engine `project_key::note_chroma` */
export function noteChroma(p: Project): [number[], number, number] {
  const anySolo = p.tracks.some(t => t.solo);
  const plays = new Map<number, number>();
  for (const c of p.clips) {
    if (c.kind !== 'pat' || c.muted) continue;
    const tr = p.tracks[c.track];
    if (!tr || tr.muted || (anySolo && !tr.solo)) continue;
    const pat = p.patterns.find(x => x.id === c.ref); if (!pat) continue;
    plays.set(pat.id, (plays.get(pat.id) ?? 0) + Math.max(0.25, c.len / Math.max(pat.len, 0.25)));
  }
  if (!plays.size) for (const x of p.patterns) plays.set(x.id, 1);
  const w = new Array(12).fill(0);
  let notes = 0;
  for (const [pid, times] of plays) {
    const pat = p.patterns.find(x => x.id === pid); if (!pat) continue;
    for (const n of pat.notes) {
      const ch = (p.channels ?? []).find(c => c.id === n.ch);
      if (!ch || ch.mute) continue;
      const pc = pitchClass(p, ch, n.p ?? ch.root); if (pc == null) continue;
      w[pc] += Math.min(8, Math.max(0.25, n.len / 4)) * times * Math.max(0.05, n.v ?? 1);
      notes++;
    }
  }
  return [w, notes, w.filter(v => v > 0).length];
}

/** engine `project_key::decide`, from the notes only. */
export function projectKeyFromNotes(p: Project): ProjectKey {
  const [chroma, notes, classes] = noteChroma(p);
  let current: { root: number; minor: boolean | null } | null = null;
  if (p.key != null) current = { root: p.key % 12, minor: modeOf(p.scale ?? 1) };
  else {
    const f = p.inserts.flatMap(i => i.fx).find(x => x.type === 'tune' && (x.params.scale ?? 0) > 0);
    if (f) current = { root: ((Math.round(f.params.key ?? 0) % 12) + 12) % 12, minor: modeOf(f.params.scale ?? 1) };
  }
  const cur = current && current.minor != null ? { root: current.root, minor: current.minor } : null;
  const none: ProjectKey = { key: null, suggestion: null, current: cur, notes, audioClips: 0 };
  if (notes < MIN_NOTES || classes < MIN_PITCH_CLASSES) return none;
  const est = estimateKey(chroma); if (!est) return none;
  const best = { root: est.root, minor: est.minor };
  let suggestion: { root: number; minor: boolean } | null = null;
  if (est.confidence >= MIN_CONFIDENCE) {
    if (!current) suggestion = best;
    else {
      const same = current.root === best.root && (current.minor == null || current.minor === best.minor);
      const fit = current.minor != null ? keyScore(chroma, current.root, current.minor) : Math.max(keyScore(chroma, current.root, false), keyScore(chroma, current.root, true));
      if (!same && keyScore(chroma, best.root, best.minor) - fit >= MARGIN) suggestion = best;
    }
  }
  return { key: { root: est.root, minor: est.minor, confidence: est.confidence }, suggestion, current: cur, notes, audioClips: 0 };
}
