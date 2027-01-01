// A computed instrument's settings as one table (`crates/instruments/src/knobs.rs`): ranges, defaults and
// factory presets, and the travel of a knob between 0 and 1.
export interface TableKnob<P extends string> { id: P; min: number; max: number; def: number; log: boolean; live: boolean; integer?: boolean }
export type KnobState<P extends string> = { preset?: string | null } & Record<P, number>;
export interface KnobPreset<P extends string> { name: string; set: Partial<Record<P, number>> }

const c01 = (x: number) => Math.min(1, Math.max(0, x));

/** `what`: what the engine's errors call the instrument. */
export function knobTable<P extends string>(what: string, knobs: TableKnob<P>[], presets: KnobPreset<P>[]) {
  const by = Object.fromEntries(knobs.map(x => [x.id, x])) as Record<P, TableKnob<P>>;
  const defaults = (): KnobState<P> => ({ preset: null, ...(Object.fromEntries(knobs.map(q => [q.id, q.def])) as Record<P, number>) });
  return {
    knobs, presets, defaults,
    knob: (id: P) => by[id],
    norm(id: P, x: number): number {
      const q = by[id], v = Math.min(q.max, Math.max(q.min, x));
      return q.log ? Math.log(v / q.min) / Math.log(q.max / q.min) : (v - q.min) / (q.max - q.min);
    },
    denorm(id: P, v: number): number {
      const q = by[id];
      return q.log ? q.min * Math.pow(q.max / q.min, c01(v)) : q.min + (q.max - q.min) * c01(v);
    },
    preset(name: string): KnobState<P> | null {
      const p = presets.find(x => x.name === name);
      return p ? { ...defaults(), ...p.set, preset: p.name } : null;
    },
    /** The settings no preset or knob has touched. */
    untouched: (s: KnobState<P>) => s.preset == null && knobs.every(q => s[q.id] === q.def),
    /** Why the engine would refuse these settings, or null. */
    error(s: KnobState<P>): string | null {
      const bad = knobs.find(q => !((!q.integer || Number.isInteger(s[q.id])) && s[q.id] >= q.min && s[q.id] <= q.max));
      return bad ? `${what} ${bad.id} must be ${bad.min}..${bad.max}` : null;
    },
  };
}
export type KnobTable<P extends string> = ReturnType<typeof knobTable<P>>;
export const tableKnob = <P extends string>(id: P, min: number, max: number, def: number, log = false, live = true): TableKnob<P> => ({ id, min, max, def, log, live });
