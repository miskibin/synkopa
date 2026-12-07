import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { euclideanOnsets } from '../lib/transforms';

// The Song Starter: the op batch composes existing op kinds, so the parity fixtures pin
// the op semantics. These tests pin the composition: lane wiring (inserts, synth presets,
// kit channels), the rhythm math (bass follows the kick's grid, backbeat shift, melody
// chord tones), seed determinism, and the whole sketch landing through the mock command
// path with undo/redo taking it back.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: vi.fn(async () => 'discard'), confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
});

let mock: MockBackend;
let store: typeof import('./store');
let edit: typeof import('./edit');
let starter: typeof import('./starter');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  starter = await import('./starter');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => { mock.dispose(); });

/** Project ids differ per run (allocId); kit channel ids are fixed. Replace every id-like
 *  integer ≥ 1008 with a per-run symbol so two runs compare equal. */
function stripIds(ops: unknown[]): unknown {
  const map = new Map<number, string>();
  let n = 0;
  const walk = (v: unknown): unknown => {
    if (typeof v === 'number' && Number.isInteger(v) && v >= 1008) {
      if (!map.has(v)) map.set(v, `#${n++}`);
      return map.get(v);
    }
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === 'object') {
      return Object.fromEntries(Object.entries(v as object).map(([k, x]) => [k, walk(x)]));
    }
    return v;
  };
  return walk(ops);
}

/** The kick steps a style's bass must follow (beats), from the recipe's euclid grid. */
function kickSteps(id: 'lofi' | 'pop' | 'trap' | 'house' | 'ambient', bars: number): number[] {
  const recipes: Record<string, { k: number; n: number; shift: number }> = {
    lofi: { k: 2, n: 16, shift: 0 }, pop: { k: 2, n: 16, shift: 0 },
    trap: { k: 6, n: 16, shift: 0 }, house: { k: 4, n: 16, shift: 0 },
  };
  const r = recipes[id];
  if (!r) return Array.from({ length: bars }, (_, b) => b * 16); // ambient: one root a bar, in steps
  const out: number[] = [];
  const onsets = euclideanOnsets(r.k, r.n, 0);
  for (let bar = 0; bar < bars; bar++) {
    onsets.forEach((on, i) => { if (on) out.push(bar * 16 + i * (16 / r.n)); });
  }
  return out;
}


/** The correct chords per genre, derived independently of the implementation: the pitch
 *  classes of the diatonic stack on each template degree, spelled by hand from the key.
 *  lofi/house: minloop i VI III VII (7ths) · pop: pop I V vi IV · trap: andalusian
 *  i VII VI V · ambient: canon I V vi iii IV I IV V (7ths). Octave-free on purpose:
 *  the degrees choose the octave, the classes catch wrong-degree spellings. */
const EXPECTED_PCS: Record<string, number[][]> = {
  lofi: [[9, 0, 4, 7], [5, 9, 0, 4], [0, 4, 7, 11], [7, 11, 2, 5]],   // Am7 Fmaj7 Cmaj7 G7
  pop: [[0, 4, 7], [7, 11, 2], [9, 0, 4], [5, 9, 0]],                 // C G Am F
  trap: [[5, 8, 0], [3, 7, 10], [1, 5, 8], [0, 3, 7]],               // Fm Eb Db Cm
  house: [[9, 0, 4, 7], [5, 9, 0, 4], [0, 4, 7, 11], [7, 11, 2, 5]],
  ambient: [[0, 4, 7, 11], [7, 11, 2, 5], [9, 0, 4, 7], [4, 7, 11, 2],
            [5, 9, 0, 4], [0, 4, 7, 11], [5, 9, 0, 4], [7, 11, 2, 5]],
};

describe('starterOps composition', () => {
  const shapes = {
    lofi: { inserts: 3, fx: 2, patterns: 4, clips: 8 },
    pop: { inserts: 3, fx: 2, patterns: 4, clips: 8 },
    trap: { inserts: 3, fx: 2, patterns: 4, clips: 8 },
    house: { inserts: 2, fx: 1, patterns: 3, clips: 6 },
    ambient: { inserts: 3, fx: 2, patterns: 3, clips: 3 },
  } as const;

  it('every style: lane wiring, refs resolve, clips match the lanes', () => {
    for (const id of ['lofi', 'pop', 'trap', 'house', 'ambient'] as const) {
      const ops = starter.starterOps(store.S.project, id, 7, { chords: 9001, melody: 9002, bass: 9003 });
      const shape = shapes[id];
      expect(ops.filter(o => o.op === 'putInsert').map(o => o.insert.id)).toEqual(
        id === 'house' ? [5, 6] : [5, 6, 7]);
      expect(ops.filter(o => o.op === 'putFx').length).toBe(shape.fx);
      const putPatterns = ops.filter(o => o.op === 'putPattern') as Array<{ pattern: { id: number; name: string; swing?: number }; }>;
      void putPatterns;
      expect(putPatterns.length).toBe(shape.patterns);
      const patIds = new Set(putPatterns.map(o => o.pattern.id));
      const chanOps = ops.filter(o => o.op === 'putChannel') as Array<{ channel: { kind: string; synth?: { preset: string }; insert: number | null } }>;
      const synthCount = { lofi: 1, pop: 2, trap: 2, house: 1, ambient: 1 }[id];
      const sampleCount = { lofi: 2, pop: 1, trap: 1, house: 1, ambient: 2 }[id];
      expect(chanOps.filter(o => o.channel.kind === 'synth').length).toBe(synthCount);
      expect(chanOps.filter(o => o.channel.kind === 'sample' && o.channel.insert != null && o.channel.insert > 4).length).toBe(sampleCount);
      for (const o of chanOps.filter(o => o.channel.kind === 'synth')) {
        expect(o.channel.synth!.preset).toBeTruthy();
        expect([5, 6, 7]).toContain(o.channel.insert);
      }
      const clips = (ops.filter(o => o.op === 'putClips') as Array<{ clips: { ref: number; len: number; start: number }[] }>).flatMap(o => o.clips);
      expect(clips.length).toBe(shape.clips);
      for (const cl of clips) {
        expect(patIds.has(cl.ref)).toBe(true);
        expect(cl.len).toBe((id === 'ambient' ? 8 : 4) * 4);
        expect(cl.start === 0 || cl.start === (id === 'ambient' ? 32 : 16)).toBe(true);
      }
      // only the drums lane uses a transform verb now
      const verbs = ops.filter(o => o.op === 'transformNotes');
      expect(verbs.every(v => v.verb.kind === 'euclidDrums')).toBe(true);
      expect(ops.some(o => o.op === 'setBpm') && ops.some(o => o.op === 'setKey')).toBe(true);
      // lofi swings, the others do not
      const swung = putPatterns.filter(o => (o.pattern.swing ?? 0) > 0).length;
      expect(swung).toBe(id === 'lofi' ? shape.patterns : 0);
    }
  });

  it('bass follows the kick grid; chords sit on the stabs; melody stays in the chord', () => {
    for (const id of ['lofi', 'pop', 'trap', 'house', 'ambient'] as const) {
      const ops = starter.starterOps(store.S.project, id, 7, { chords: 9001, melody: 9002, bass: 9003 });
      const synth = (preset: string) => {
        const ch = (ops as Array<{ op: string; channel?: { kind: string; synth?: { preset: string }; id: number } }>).find(o => o.op === 'putChannel' && o.channel?.kind === 'synth' && o.channel.synth?.preset === preset);
        return ch?.channel?.id;
      };
      const pat = (name: string) => {
        const op = (ops as Array<{ op: string; pattern?: { name: string; notes: { step: number; p?: number }[] } }>).find(o => o.op === 'putPattern' && o.pattern?.name === name);
        return op?.pattern;
      };
      const bassPreset = { lofi: 'Sub Clean', pop: 'Melodic Bass', trap: null, house: 'Jack Bass', ambient: 'Sub Clean' }[id];
      const bassFile = { lofi: null, pop: null, trap: 'bass-808-sub.flac', house: null, ambient: null }[id];
      const bass = pat('Bass');
      const kick = kickSteps(id, id === 'ambient' ? 8 : 4);
      expect(bass).toBeTruthy();
      for (const n of bass!.notes) {
        expect(kick.some(k => Math.abs(k - n.step) < 0.01)).toBe(true); // both in sixteenth steps
        expect(n.p).toBeLessThan(68); // below the chords, plus house's jack-bounce octave
      }
      const chords = pat('Chords')!;
      const stabSteps = { lofi: [0], pop: [0], trap: [0], house: [0.5, 1.5, 2.5, 3.5], ambient: [0] }[id];
      for (const n of chords.notes) {
        const inBar = (n.step % 16) / 4; // back to beats within the bar
        expect(stabSteps.some(st => Math.abs(st - inBar) < 0.01)).toBe(true);
      }
      const melodyPreset = { lofi: null, pop: 'Pluck Nylon', trap: 'FM Bell', house: null, ambient: null }[id];
      const mel = pat('Melody');
      const hasMelody = melodyPreset != null || id === 'lofi' || id === 'ambient';
      if (hasMelody) {
        expect(mel).toBeTruthy();
        for (const n of mel!.notes) expect(n.p).toBeGreaterThanOrEqual(60); // an octave above the chords
      } else {
        expect(mel).toBeUndefined();
      }
      if (bassPreset) expect(synth(bassPreset)).toBeTruthy();
      if (bassFile) {
        const sampleLane = (ops as Array<{ op: string; channel?: { kind: string; name?: string; id: number } }>)
          .find(o => o.op === 'putChannel' && o.channel?.kind === 'sample' && o.channel.name === '808 Bass Sub');
        expect(sampleLane).toBeTruthy();
      }
    }
  });

  it('the chords decode to the genre-correct progression, pitch for pitch', () => {
    for (const id of ['lofi', 'pop', 'trap', 'house', 'ambient'] as const) {
      const ops = starter.starterOps(store.S.project, id, 7, { chords: 9001, melody: 9002, bass: 9003 });
      const chords = (ops as Array<{ op: string; pattern?: { name: string; notes: { step: number; p?: number }[] } }>)
        .find(o => o.op === 'putPattern' && o.pattern?.name === 'Chords')!.pattern!;
      const bars = EXPECTED_PCS[id].length;
      const perBar: Record<number, Set<number>> = {};
      for (const n of chords.notes) {
        if (n.p == null) continue;
        (perBar[Math.floor(n.step / 16)] ??= new Set()).add(n.p % 12);
      }
      expect(Object.keys(perBar).length).toBe(bars);
      for (let bar = 0; bar < bars; bar++) {
        expect([...perBar[bar]].sort((a, b) => a - b)).toEqual([...EXPECTED_PCS[id][bar]].sort((a, b) => a - b));
      }
    }
  });

  it('melody notes sound the chord of the bar they land in and never start past the pattern', () => {
    // lofi's motif spans two bars: bar-for-bar stamping played its bar-crossing steps
    // against the chord they were written over, and its last phrase started past the end
    for (const id of ['lofi', 'pop', 'trap', 'ambient'] as const) {
      const ops = starter.starterOps(store.S.project, id, 7, { chords: 9001, melody: 9002, bass: 9003 });
      const mel = (ops as Array<{ op: string; pattern?: { name: string; notes: { step: number; p?: number }[] } }>)
        .find(o => o.op === 'putPattern' && o.pattern?.name === 'Melody')!.pattern!;
      expect(mel.notes.length).toBeGreaterThan(0);
      const lenSteps = (id === 'ambient' ? 8 : 4) * 16;
      for (const n of mel.notes) {
        const bar = Math.floor(n.step / 16);
        expect(bar).toBeLessThan(EXPECTED_PCS[id].length); // inside the pattern (and its table)
        expect(n.step).toBeLessThan(lenSteps);
        expect(EXPECTED_PCS[id][bar]).toContain(n.p! % 12); // the landed bar's chord, not the written one
      }
    }
  });

  it('same seed, same music: two runs differ only in ids', () => {
    const a = starter.starterOps(store.S.project, 'lofi', 42, { chords: 9001, melody: 9002, bass: 9003 });
    const b = starter.starterOps(store.S.project, 'lofi', 42, { chords: 9001, melody: 9002, bass: 9003 });
    expect(stripIds(a)).toEqual(stripIds(b));
  });

  it('different seeds change the melody rests (and nothing structural)', () => {
    const a = starter.starterOps(store.S.project, 'lofi', 42, { chords: 9001, melody: 9002, bass: 9003 });
    const b = starter.starterOps(store.S.project, 'lofi', 99, { chords: 9001, melody: 9002, bass: 9003 });
    const melA = (a as Array<{ op: string; pattern?: { name: string; notes: { step: number }[] } }>).find(o => o.op === 'putPattern' && o.pattern?.name === 'Melody');
    const melB = (b as Array<{ op: string; pattern?: { name: string; notes: { step: number }[] } }>).find(o => o.op === 'putPattern' && o.pattern?.name === 'Melody');
    const steps = (m: unknown) => (m as { pattern: { notes: { step: number }[] } }).pattern.notes.map(n => n.step).sort((x, y) => x - y);
    expect(steps(melA)).not.toEqual(steps(melB)); // different rests
    // everything but the melody's rests and the drums' seed is seed-invariant
    const structural = (ops: typeof a, seed: number) => stripIds(
      ops
        .filter(o => !((o as { pattern?: { name?: string } }).pattern?.name === 'Melody'))
        .map(o => (o as { op: string; seed?: number }).op === 'transformNotes' ? { ...o, seed } : o),
    );
    expect(structural(a, 0)).toEqual(structural(b, 0));
  });
});

describe('starter through the mock (engine parity)', () => {
  it('the sketch lands: bpm, key, synths, patterns, clips; undo takes it all back', async () => {
    await mock.projectNew(false);
    await sync();
    // the recipe's recorded one-shots are imported first, like the real action
    const r = await mock.importAudio({ paths: starter.styleFiles('lofi').map(f => 'lib:Standard/' + f), step: false });
    expect(r.errors.length).toBe(0);
    const byPath = new Map(r.sourceIds.map((sid, k) => [starter.styleFiles('lofi')[k], sid]));
    const ops = starter.starterOps(store.S.project, 'lofi', 42, {
      chords: byPath.get('fm-piano.flac'),
      melody: byPath.get('kalimba.flac'),
    });
    await mock.applyOps(ops, { label: 'sketch' });
    await sync();
    const p = store.S.project;
    expect(p.bpm).toBe(82);
    expect(p.key).toBe(9);
    expect(p.scale).toBe(2);
    const chans = p.channels ?? [];
    expect(chans.filter(c => c.kind === 'synth').length).toBe(1); // Sub Clean
    expect(chans.find(c => c.kind === 'synth' && (c as { synth?: { preset?: string } }).synth?.preset === 'Sub Clean')).toBeTruthy();
    expect(chans.find(c => c.kind === 'sample' && c.name === 'FM Piano')).toBeTruthy();
    expect(chans.find(c => c.kind === 'sample' && c.name === 'Kalimba')).toBeTruthy();

    const byName = (name: string) => p.patterns.find(x => x.name === name);
    expect(['Drums', 'Bass', 'Chords', 'Melody'].every(n => byName(n))).toBe(true);
    expect(byName('Drums')!.notes.length).toBeGreaterThan(10);
    expect(byName('Bass')!.notes.length).toBe(8); // two kicks a bar, four bars
    // the bass follows the kick the engine's euclid verb actually wrote into the pattern,
    // not a reconstruction of the recipe's grid
    const kickId = chans.find(c => c.kind === 'sample' && c.name === 'Kick')!.id;
    const kickSteps = byName('Drums')!.notes.filter(n => n.ch === kickId).map(n => n.step).sort((a, b) => a - b);
    expect(kickSteps.length).toBe(8);
    expect(byName('Bass')!.notes.map(n => n.step).sort((a, b) => a - b)).toEqual(kickSteps);
    expect(byName('Chords')!.notes.length).toBe(16); // 4 tones × 4 bars
    // clips: 4 lanes × 2 passes
    expect(p.clips.filter(c => c.kind === 'pat').length).toBe(8);
    // the melody/chords inserts carry their reverb
    const inserts = p.inserts.filter(i => [5, 6, 7].includes(i.id));
    expect(inserts.length).toBe(3);
    expect(inserts.find(i => i.id === 5)!.fx.length).toBe(0);
    expect(inserts.find(i => i.id === 6)!.fx[0]?.type).toBe('reverb');
    expect(inserts.find(i => i.id === 7)!.fx[0]?.type).toBe('reverb');
    // undo removes the whole sketch, redo brings it back
    await mock.undo();
    await sync();
    expect(store.S.project.bpm).toBe(128);
    expect(store.S.project.patterns.length).toBe(1);
    await mock.redo();
    await sync();
    expect(store.S.project.bpm).toBe(82);
    expect(store.S.project.patterns.length).toBe(5);
  });
});
