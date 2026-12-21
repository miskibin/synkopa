// The desktop app's `state` event arrives as a patch on the message before it
// (app/src/state_pipe.rs): only the project fields that changed, and of a list keyed by
// `id` only the items that changed plus the new order. This rebuilds the whole state from
// the last one, so listeners get a fresh `StateDto` exactly as when the event carried all
// of it. Each listener gets its own objects (the store keeps and mutates what it is given).
import type { StateDto } from './types';

interface Keyed { ids: number[]; put: { id: number }[] }
type FieldPatch = { v: unknown } | Keyed;
interface Message {
  seq: number;
  base: number | null;
  meta?: Record<string, unknown>;
  project?: Record<string, unknown>;
  fields?: Record<string, FieldPatch>;
  drop?: string[];
  /** a state the app could not split: whole, and no base for the next patch */
  state?: StateDto;
}

/** A list field held by id: each item's JSON text, and their order. */
interface ById { order: number[]; items: Map<number, string> }

const keyedItems = (v: unknown): ById | null => {
  if (!Array.isArray(v)) return null;
  const items = new Map<number, string>(), order: number[] = [];
  for (const it of v) {
    const id = (it as { id?: unknown } | null)?.id;
    if (typeof id !== 'number' || items.has(id)) return null;
    items.set(id, JSON.stringify(it)); order.push(id);
  }
  return { order, items };
};

export class StatePipe {
  /** the message the held state is, or -1 when none is held */
  private seq = -1;
  private meta = '';
  private revision = -1;
  /** whether a whole state is held */
  private have = false;
  /** each project field's JSON text, or its items by id once a patch has touched them so */
  private fields = new Map<string, string | ById>();
  private text: string | null = null;
  private listeners = new Set<(dto: StateDto) => void>();
  private waiters: { rev: number; done: (dto: StateDto) => void }[] = [];
  private queued: Message[] = [];
  private catching = false;

  /** `last` asks the app for its last message whole (`state_last`). */
  constructor(private readonly last: () => Promise<string | null>) {}

  subscribe(cb: (dto: StateDto) => void): () => void {
    this.listeners.add(cb);
    return () => { this.listeners.delete(cb); };
  }

  /** A `state` event's payload. */
  receive(payload: string) {
    const m = JSON.parse(payload) as Message;
    if (this.catching) { this.queued.push(m); return; }
    if (!this.take(m)) { this.queued.push(m); void this.catchUp(); return; }
    this.deliver();
  }

  /** A state at `revision` or later: the one held when it is that far, else the next. */
  stateAt(revision: number): Promise<StateDto> {
    if (this.have && this.revision >= revision) return Promise.resolve(this.build());
    return new Promise(done => this.waiters.push({ rev: revision, done }));
  }

  /** Applies a message; false when it is a patch on a message this one does not hold. */
  private take(m: Message): boolean {
    if (m.state) {
      this.seq = -1; this.fields.clear(); this.meta = '';
      this.text = JSON.stringify(m.state); this.revision = m.state.revision; this.have = true;
      return true;
    }
    if (m.base == null) {
      this.fields.clear();
      for (const [k, v] of Object.entries(m.project ?? {})) this.fields.set(k, JSON.stringify(v));
    } else {
      if (m.base !== this.seq || this.seq < 0) return false;
      for (const [k, f] of Object.entries(m.fields ?? {})) {
        if ('v' in f) { this.fields.set(k, JSON.stringify(f.v)); continue; }
        let held = this.fields.get(k);
        if (typeof held === 'string') {
          const byId = keyedItems(JSON.parse(held));
          if (!byId) return false;
          held = byId;
        }
        if (!held) held = { order: [], items: new Map() };
        for (const it of f.put) held.items.set(it.id, JSON.stringify(it));
        if (f.ids.some(id => !held.items.has(id))) return false;
        const keep = new Set(f.ids);
        for (const id of held.items.keys()) if (!keep.has(id)) held.items.delete(id);
        held.order = f.ids;
        this.fields.set(k, held);
      }
      for (const k of m.drop ?? []) this.fields.delete(k);
    }
    this.seq = m.seq;
    this.meta = JSON.stringify(m.meta ?? {});
    this.revision = Number((m.meta as { revision?: number } | undefined)?.revision ?? -1);
    this.text = null; this.have = true;
    return true;
  }

  private async catchUp() {
    this.catching = true;
    let done = false;
    for (let tries = 0; tries < 3 && !done; tries++) {
      try {
        if (tries) await new Promise(r => setTimeout(r, 50 * tries));
        const whole = await this.last();
        if (whole == null) { this.have = false; break; }
        const w = JSON.parse(whole) as Message;
        this.take(w);
        const rest = this.queued.filter(q => q.seq > w.seq);
        this.queued = [];
        done = rest.every(q => this.take(q));
      } catch (e) {
        console.error('[wave] state catch-up failed', e);
      }
    }
    // not caught up: hold no chain, so the next message asks again instead of patching a stale state
    if (!done) this.seq = -1;
    this.catching = false;
    this.queued = [];
    if (done && this.have) this.deliver();
  }

  private build(): StateDto {
    if (this.text == null) {
      const parts: string[] = [];
      for (const [k, f] of this.fields) {
        const v = typeof f === 'string' ? f : '[' + f.order.map(id => f.items.get(id)).join(',') + ']';
        parts.push(JSON.stringify(k) + ':' + v);
      }
      const meta = this.meta.length > 2 ? this.meta.slice(0, -1) + ',' : '{';
      this.text = meta + '"project":{' + parts.join(',') + '}}';
    }
    return JSON.parse(this.text) as StateDto;
  }

  private deliver() {
    for (const cb of [...this.listeners]) cb(this.build());
    if (!this.waiters.length) return;
    const ready = this.waiters.filter(w => w.rev <= this.revision);
    this.waiters = this.waiters.filter(w => w.rev > this.revision);
    for (const w of ready) w.done(this.build());
  }
}
