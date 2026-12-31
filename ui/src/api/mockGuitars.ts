// The browser mock's Synkopa Guitars: no sound, only the strings and the left hand (telemetry
// `guitars`), from the notes that play. The hand takes the nearest free string, as the engine's does.
import { FRETS, GUITAR_BYTES, OPEN, STRINGS } from '../lib/guitar';
import { MockNotes } from './mockNotes';
import type { Channel, Id, Project } from './types';

interface Str { level: number; key: number; until: number; at: number; from: number; since: number }
interface Guitar { str: Str[]; hand: number; string: number | null; bytes: Uint8Array }
const SLIDE_S = 0.12;

export class MockGuitars {
  private all = new Map<Id, Guitar>();
  private last = 0;
  private notes = new MockNotes();

  private of(ch: Id) {
    let q = this.all.get(ch);
    if (!q) this.all.set(ch, q = { str: OPEN.map(key => ({ level: 0, key, until: 0, at: 0, from: 0, since: 0 })), hand: 1, string: null, bytes: new Uint8Array(GUITAR_BYTES) });
    return q;
  }
  /** The string (1 = the highest) of the next note. */
  choose(ch: Id, string: number) { this.of(ch).string = STRINGS - string; }

  strike(ch: Id, key: number, vel: number, seconds: number) {
    const q = this.of(ch), now = performance.now(), want = q.string; q.string = null;
    let best = -1, least = Infinity;
    for (let s = 0; s < STRINGS; s++) {
      const f = key - OPEN[s]; if (f < 0 || f > FRETS) continue;
      const cost = (want === s ? -1000 : 0) + (q.str[s].until > now ? 5 : 0) + (f ? Math.max(0, q.hand - f, f - q.hand - 3) + 0.1 * f : 0);
      if (cost < least) { least = cost; best = s; }
    }
    if (best < 0) return;
    const s = q.str[best], fret = key - OPEN[best];
    if (fret && (fret < q.hand || fret > q.hand + 3)) q.hand = Math.max(1, fret < q.hand ? fret : fret - 3);
    Object.assign(s, { level: 0.15 + 0.35 * vel * vel, key, until: now + seconds * 1000, at: fret, from: s.until > now && s.at ? s.at : fret, since: now });
  }

  /** `song`, `pat`: where playback is, null when it is not. */
  step(project: Project, song: number | null, pat: { id: Id; beat: number } | null, keys: { ch: Id; key: number }[]) {
    const chans = new Map((project.channels ?? []).filter((c): c is Extract<Channel, { kind: 'guitar' }> => c.kind === 'guitar').map(c => [c.id, c]));
    this.notes.step(project, new Map([...chans].map(([id, c]) => [id, c.root])), song, pat, (ch, key, vel, secs) => this.strike(ch, key, vel, secs));
    const now = performance.now(), dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    for (const [id, q] of this.all) {
      const c = chans.get(id);
      let loud = 0;
      q.str.forEach((s, i) => {
        const on = s.until === Infinity ? keys.some(k => k.ch === id && k.key === s.key) : now < s.until;
        if (!on) s.until = 0;
        s.level *= Math.pow(10, (-3 * dt) / (on ? 6 * (c?.guitar.sustain ?? 100) / 100 : 0.4));
        const go = Math.min(1, (now - s.since) / 1000 / SLIDE_S), level = s.level > 1e-5 ? Math.max(0, Math.min(255, Math.round(255 + (20 * Math.log10(s.level)) / 0.35))) : 0;
        q.bytes.set([level, Math.round((s.from + (s.at - s.from) * go) * 10), +on | (on && go < 1 && s.from !== s.at ? 2 : 0), 128], i * 4);
        loud = Math.max(loud, level);
      });
      if (!c || (loud < 60 && q.string == null)) this.all.delete(id);
    }
  }

  frame() { return [...this.all].map(([chan, q]) => ({ chan, strings: q.bytes })); }
}
