import { fluteBodies } from '../lib/flute';
import { MockNotes } from './mockNotes';
import type { Channel, Id, Project } from './types';

interface Fingering { key: number; raw: number; vel: number }
interface Player extends Fingering {
  body: number; since: number; until: number; air: number; phase: number; depth: number;
  held: Fingering[];
}
type Flute = Extract<Channel, { kind: 'flute' }>;

export class MockFlutes {
  private players = new Map<Id, Player[]>();
  private roots = new Map<Id, Flute>();
  private notes = new MockNotes();
  private last = 0;

  strike(ch: Id, raw: number, vel: number, seconds: number) {
    const c = this.roots.get(ch)?.flute;
    if (!c) return;
    const { lo, hi } = fluteBodies[c.body];
    const since = performance.now(), until = since + seconds * 1000, key = Math.min(hi, Math.max(lo, raw));
    const list = this.players.get(ch) ?? [];
    const from = c.legato && list.find(p => p.body === c.body && p.key !== key && since - p.since >= 32 && p.until > since
      && (seconds === Infinity ? p.until === Infinity : p.until - since <= c.legato * 1.5));
    const held = from ? from.held.filter(k => k.raw !== raw) : [];
    if (seconds === Infinity) held.push({ key, raw, vel });
    if (from) Object.assign(from, { key, raw, vel, since, until, held });
    else {
      if (list.length === 4) {
        const free = list.findIndex(p => p.until <= since);
        const oldest = list.reduce((a, b) => a.since <= b.since ? a : b);
        list.splice(free >= 0 ? free : list.indexOf(oldest), 1);
      }
      list.push({ body: c.body, key, raw, vel, since, until, held, air: 0, phase: 0, depth: 0 });
    }
    this.players.set(ch, list);
  }

  syncKeys(keys: { ch: Id; key: number }[]) {
    for (const [id, list] of this.players) {
      for (const p of list) {
        if (p.until !== Infinity) continue;
        p.held = p.held.filter(k => keys.some(n => n.ch === id && n.key === k.raw));
        const last = p.held.at(-1);
        if (last?.raw === p.raw) continue;
        if (last && this.roots.get(id)?.flute.legato) Object.assign(p, last, { since: performance.now() });
        else p.until = performance.now();
      }
    }
  }

  step(project: Project, song: number | null, pat: { id: Id; beat: number } | null, keys: { ch: Id; key: number }[]) {
    this.roots = new Map((project.channels ?? []).filter((c): c is Flute => c.kind === 'flute').map(c => [c.id, c]));
    this.syncKeys(keys);
    this.notes.step(project, new Map([...this.roots].map(([id, c]) => [id, c.root])), song, pat, (...args) => this.strike(...args));
    const now = performance.now(), dt = now - this.last;
    this.last = now;
    for (const [id, list] of this.players) {
      const c = this.roots.get(id)?.flute;
      if (!c) { this.players.delete(id); continue; }
      const kept = list.filter(p => {
        const on = p.until > now, level = Math.max(.035, .68 + (p.vel - .68) * c.dynamics * .011);
        // Approximate the pressure display. A slur leaves the breath cycle running.
        const span = p.until - p.since;
        const tail = Math.min(1000, .28 * span);
        const taper = on && span > 750 ? Math.max(0, 1 - (p.until - now) / tail) * Math.min(1, (span - 750) / 1150) : 0;
        const depth = span > 250 && now - p.since > 180 ? c.vibrato * .0019 : 0;
        p.depth += (depth - p.depth) * (1 - Math.exp(-dt / 85));
        p.phase = (p.phase + dt * .002 * Math.PI * c.rate) % (2 * Math.PI);
        p.air = on ? level * (1 + p.depth * Math.sin(p.phase)) * (1 - .7 * taper) : p.air * Math.exp(-dt / (.55 * c.release));
        return on || p.air > .004;
      });
      if (kept.length) this.players.set(id, kept); else this.players.delete(id);
    }
  }

  frame() {
    return [...this.players].map(([chan, list]) => {
      const keys = new Uint8Array(8);
      list.forEach((v, i) => { keys[i * 2] = v.key; keys[i * 2 + 1] = Math.min(255, v.air * 255); });
      return { chan, keys };
    });
  }
}
