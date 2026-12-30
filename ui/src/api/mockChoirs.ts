// The browser mock's Synkopa Choirs: no sound, only who sings, where and how (telemetry `choirs`),
// from the notes that play.
import { choirSeat, partOf, SINGER_BYTES } from '../lib/choir';
import { MockNotes } from './mockNotes';
import type { Channel, ChoirState, Id, Project } from './types';

/** The engine's line of words: how each syllable begins (shut) and its vowel [front, open]. */
const A = [0.5, 1], E = [0.95, 0.42], I = [0.95, 0.08], O = [0, 0.5], U = [0, 0.05];
const WORDS: [boolean, number[]][] = [[false, A], [true, O], [true, E], [true, I], [false, O], [true, U], [true, A], [false, A], [true, I], [true, A], [true, I], [false, A], [true, O], [true, A], [true, O], [true, A]];

interface Sung { key: number; at: number; vel: number; until: number; since: number; level: number; shut: number; front: number; open: number; word: number; free: number }
type ChoirCh = Extract<Channel, { kind: 'choir' }>;

export class MockChoirs {
  private all = new Map<Id, Sung[]>();
  private roots = new Map<Id, ChoirCh>();
  private notes = new MockNotes();
  private last = 0;
  private word = 0;
  private wordAt = 0;

  strike(ch: Id, key: number, vel: number, seconds: number) {
    const c = this.roots.get(ch)?.choir, now = performance.now(); if (!c) return;
    let list = this.all.get(ch); if (!list) this.all.set(ch, list = []);
    if (now - this.wordAt > 1500 && !list.length) this.word = 0;
    else if (now - this.wordAt > 50) this.word = (this.word + 1) % WORDS.length;
    this.wordAt = now;
    const until = now + seconds * 1000, shut = c.text === 3 ? +WORDS[this.word][0] : +(c.text > 0);
    // one line, or a note that follows another: the same singers pass to it
    const from = c.solo ? list.at(-1) : list.find(s => s.until !== Infinity && Math.abs(s.until - now) < 60 && Math.abs(s.key - key) <= 12);
    if (from) { Object.assign(from, { key, vel, until, since: now, word: this.word, free: 0 }); from.shut = Math.max(from.shut, 0.6 * shut); return; }
    list.push({ key, at: key - 0.5, vel, until, since: now, level: 0, shut, front: c.front / 100, open: c.open / 100, word: this.word, free: 0 });
  }

  step(project: Project, song: number | null, pat: { id: Id; beat: number } | null, keys: { ch: Id; key: number }[]) {
    this.roots = new Map((project.channels ?? []).filter((c): c is ChoirCh => c.kind === 'choir').map(c => [c.id, c]));
    this.notes.step(project, new Map([...this.roots].map(([id, c]) => [id, c.root])), song, pat, (ch, key, vel, secs) => this.strike(ch, key, vel, secs));
    const now = performance.now(), dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    const to = (x: number, goal: number, tau: number) => goal + (x - goal) * Math.exp(-dt / tau);
    for (const [id, list] of this.all) {
      const c = this.roots.get(id)?.choir;
      if (!c) { this.all.delete(id); continue; }
      const kept = list.filter(s => {
        const on = s.until === Infinity ? keys.some(k => k.ch === id && k.key === s.key) : now < s.until;
        if (!on) s.free += dt;
        s.level = to(s.level, on ? 0.12 + 0.88 * s.vel : 0, (on ? c.attack : c.release) / 3000);
        s.at = to(s.at, s.key, 0.04 * (c.glide / 100));
        s.shut = to(s.shut, now - s.since < 60 ? s.shut : 0, 0.03);
        const v = c.text === 3 ? WORDS[s.word][1].map((x, i) => 0.65 * x + 0.35 * (i ? c.open : c.front) / 100) : [c.front / 100, c.open / 100];
        s.front = to(s.front, v[0], 0.1); s.open = to(s.open, v[1], 0.1);
        return on || s.level > 0.01 || (c.inhale > 0 && s.free < 0.45);
      });
      if (kept.length) this.all.set(id, kept); else this.all.delete(id);
    }
  }

  frame() { return [...this.all].map(([chan, list]) => ({ chan, cast: encode(list, this.roots.get(chan)!.choir) })); }
}

function encode(list: Sung[], c: ChoirState): Uint8Array {
  const n = Math.round(c.voices), out = new Uint8Array(list.length * n * SINGER_BYTES), byte = (x: number) => Math.max(0, Math.min(255, Math.round(x * 255)));
  list.forEach((s, j) => {
    for (let i = 0; i < n; i++) {
      const o = (j * n + i) * SINGER_BYTES, part = partOf(c.section, s.key), own = Math.sin(i * 12.9 + j * 4.1), t = performance.now() / 1000;
      const cents = Math.round((s.at + (n > 1 ? 0.12 * own : 0)) * 100), level = s.level * (1 + 0.25 * own * +(n > 1)) * (1 + 0.08 * Math.sin(t * 1.7 + i));
      out[o] = part * 4 + ((i + Math.round(c.singer) - 1) % 4) + (s.free > 0.05 && s.level < 0.05 && c.inhale > 0 ? 16 : 0);
      out[o + 1] = byte(0.5 + 0.5 * choirSeat(c, part, i));
      out[o + 2] = level > 1e-4 ? Math.max(0, Math.min(255, Math.round(255 + (20 * Math.log10(level)) / 0.35))) : 0;
      out[o + 3] = cents & 255; out[o + 4] = cents >> 8;
      out[o + 5] = byte(s.front + 0.04 * own); out[o + 6] = byte(s.open - 0.04 * own); out[o + 7] = byte(Math.max(s.shut, c.hum / 100));
    }
  });
  return out;
}
