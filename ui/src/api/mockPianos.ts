// The browser mock's Synkopa Pianos: no sound, only how the strings move (telemetry `pianos`), from
// the notes that play. Struck strings decay as real ones do, longer in the bass; undamped strings
// that share partials with them ring along.
import type { Channel, Id, Note, Project } from './types';

const LOW = 21, N = 88;
interface Piano { own: Float32Array; along: Float32Array; until: Float64Array; strings: Uint8Array; pedal: number }
const byte = (x: number) => (x <= 0 ? 0 : Math.max(0, Math.min(255, Math.round(255 + (20 * Math.log10(x)) / 0.35))));
/** Semitones between strings with a common partial, and how strongly they couple. */
const SHARED: [number, number][] = [[12, 0.16], [19, 0.1], [24, 0.09], [7, 0.05], [28, 0.05], [5, 0.04], [31, 0.04], [36, 0.04]];

export class MockPianos {
  private all = new Map<Id, Piano>();
  private last = 0;
  private songAt: number | null = null;
  private patAt: { id: Id; beat: number } | null = null;

  strike(ch: Id, key: number, vel: number, seconds: number) {
    const i = key - LOW; if (i < 0 || i >= N) return;
    let p = this.all.get(ch);
    if (!p) this.all.set(ch, p = { own: new Float32Array(N), along: new Float32Array(N), until: new Float64Array(N), strings: new Uint8Array(2 * N), pedal: 0 });
    p.own[i] = Math.max(p.own[i], 0.35 * vel * vel);
    p.until[i] = performance.now() + seconds * 1000;
  }

  /** `song`, `pat`: where playback is, null when it is not. */
  step(project: Project, song: number | null, pat: { id: Id; beat: number } | null, keys: { ch: Id; key: number }[]) {
    const chans = new Map((project.channels ?? []).filter((c): c is Extract<Channel, { kind: 'piano' }> => c.kind === 'piano').map(c => [c.id, c]));
    if (chans.size) this.schedule(project, chans, song, pat);
    this.songAt = song; this.patAt = pat;
    const now = performance.now(), dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    for (const [id, p] of this.all) {
      const c = chans.get(id);
      p.pedal = c ? c.piano.pedal / 100 : 0;
      const held = new Set(keys.filter(k => k.ch === id).map(k => k.key - LOW)), sing = (c?.piano.sustain ?? 100) / 100;
      const free = (i: number) => i > 67 || p.pedal > 0.4 || held.has(i) || p.until[i] > now && p.until[i] !== Infinity;
      let loud = 0;
      for (let i = 0; i < N; i++) {
        const t60 = free(i) ? 14 * Math.pow(2, -i / 17) * sing : 0.25;
        p.own[i] *= Math.pow(10, (-3 * dt) / t60);
        let drive = 0;
        if (free(i)) for (const [d, a] of SHARED) drive = Math.max(drive, a * Math.max(p.own[i - d] ?? 0, p.own[i + d] ?? 0));
        drive *= (c?.piano.resonance ?? 100) / 100;
        p.along[i] = p.along[i] < drive ? p.along[i] + (drive - p.along[i]) * Math.min(1, dt * 6) : p.along[i] * Math.pow(10, (-3 * dt) / t60);
        p.strings[i] = byte(p.own[i]); p.strings[N + i] = byte(p.along[i]);
        loud = Math.max(loud, p.strings[i], p.strings[N + i]);
      }
      if (!c || loud < 60) this.all.delete(id);
    }
  }

  frame() { return [...this.all].map(([chan, p]) => ({ chan, pedal: p.pedal, strings: p.strings })); }

  private schedule(project: Project, chans: Map<Id, Channel>, song: number | null, pat: { id: Id; beat: number } | null) {
    const spb = 60 / project.bpm;
    const notes = (list: Note[], from: number, to: number) => {
      for (const n of list) {
        if (!chans.has(n.ch) || n.step / 4 < from || n.step / 4 >= to) continue;
        this.strike(n.ch, n.p ?? chans.get(n.ch)!.root, n.v ?? 0.8, (n.len / 4) * spb);
      }
    };
    if (song != null && this.songAt != null && song > this.songAt && song - this.songAt < 1) for (const c of project.clips) {
      if (c.kind !== 'pat' || c.muted || project.tracks[c.track]?.muted || song < c.start || this.songAt >= c.start + c.len) continue;
      const pt = project.patterns.find(x => x.id === c.ref); if (!pt) continue;
      const a = Math.max(this.songAt, c.start) - c.start + c.offset, len = song - Math.max(this.songAt, c.start), at = a % pt.len;
      notes(pt.notes, at, at + len);
      if (at + len > pt.len) notes(pt.notes, 0, at + len - pt.len);
    }
    if (pat && this.patAt?.id === pat.id) {
      const pt = project.patterns.find(x => x.id === pat.id);
      if (pt) { if (pat.beat >= this.patAt.beat) notes(pt.notes, this.patAt.beat, pat.beat); else notes(pt.notes, 0, pat.beat); }
    } else if (pat) notes(project.patterns.find(x => x.id === pat.id)?.notes ?? [], 0, pat.beat);
  }
}
