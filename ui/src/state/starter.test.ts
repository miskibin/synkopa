import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// The Song Starter: the op batch composes existing op kinds, so the parity fixtures pin
// the op semantics. These tests pin the composition: lane wiring (inserts, synth presets,
// the genre kits), the rhythm math (bass follows the kick, melody chord tones), seed
// determinism, and the whole sketch landing through the mock command path with undo/redo
// taking it back.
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

const IDS = ['trap', 'lofi'] as const;
const SRC = { chords: 9001, melody: 9002, bass: 9003 };
type PatOp = { op: string; pattern?: { name: string; notes: { step: number; p?: number; ch: number }[]; swing?: number; id: number } };
const pat = (ops: unknown[], name: string) => (ops as PatOp[]).find(o => o.op === 'putPattern' && o.pattern?.name === name)?.pattern;

/** The kick's sixteenth steps in each drum loop, written by hand from each genre's groove
 *  (trap: a two-bar loop). */
const KICK: Record<string, number[]> = { trap: [0, 9, 16, 30], lofi: [0, 7, 10] };

/** The correct chords per genre, derived independently of the implementation: the pitch
 *  classes of the diatonic stack on each template degree, spelled by hand from the key.
 *  trap: C minor andalusian i VII VI v · lofi: A minor minloop i VI III VII (7ths).
 *  Octave-free on purpose: the degrees choose the
 *  octave, the classes catch wrong-degree spellings. */
const EXPECTED_PCS: Record<string, number[][]> = {
  trap: [[0, 3, 7], [10, 2, 5], [8, 0, 3], [7, 10, 2]],              // Cm Bb Ab Gm
  lofi: [[9, 0, 4, 7], [5, 9, 0, 4], [0, 4, 7, 11], [7, 11, 2, 5]],
};

describe('starterOps composition', () => {
  it('every style: lane wiring, refs resolve, clips match the lanes', () => {
    for (const id of IDS) {
      const ops = starter.starterOps(store.S.project, id, 7, SRC);
      expect(ops.filter(o => o.op === 'putInsert').map(o => o.insert.id)).toEqual([5, 6, 7]);
      // chords and melody reverb; trap drives its 808 on the Bass insert
      expect(ops.filter(o => o.op === 'putFx').map(o => o.fx.type)).toEqual(id === 'trap' ? ['reverb', 'reverb', 'sat'] : ['reverb', 'reverb']);
      const pats = (ops as PatOp[]).filter(o => o.op === 'putPattern').map(o => o.pattern!);
      // trap's 808 is a row of the beat, so it has no Bass lane
      expect(pats.map(x => x.name)).toEqual(id === 'trap' ? ['Drums', 'Chords', 'Melody'] : ['Drums', 'Bass', 'Chords', 'Melody']);
      const patIds = new Set(pats.map(x => x.id));
      const clips = (ops.filter(o => o.op === 'putClips') as Array<{ clips: { ref: number; len: number; start: number }[] }>).flatMap(o => o.clips);
      expect(clips.length).toBe(pats.length * 2); // every lane x 2 passes
      for (const cl of clips) {
        expect(patIds.has(cl.ref)).toBe(true);
        expect(cl.len).toBe(16);
        expect([0, 16]).toContain(cl.start);
      }
      // the clips' rows follow the lanes: no empty row between them
      expect([...new Set(clips.map(c => (c as unknown as { track: number }).track))].sort()).toEqual(pats.map((_, i) => i));
      expect(ops.some(o => o.op === 'setBpm') && ops.some(o => o.op === 'setKey')).toBe(true);
      const swung = pats.filter(x => (x.swing ?? 0) > 0).length;
      expect(swung).toBe(id === 'trap' ? 0 : 4); // lo-fi swings
      // every lane channel sits on its insert, in the rack's Instruments group, under 0 dB
      const lanes = (ops as Array<{ op: string; channel?: { insert: number | null; group?: string; vol: number } }>)
        .filter(o => o.op === 'putChannel' && o.channel?.group === starter.INSTRUMENTS).map(o => o.channel!);
      expect(lanes.length).toBe(id === 'trap' ? 2 : 3);
      for (const c of lanes) { expect([5, 6, 7]).toContain(c.insert); expect(c.vol).toBeLessThan(0.7937); }
    }
  });

  it('the genre kit: every voice on its own sample, unused kit channels removed', () => {
    const r = starter.starterOps(store.S.project, 'lofi', 7, { ...SRC, kit: { Kick: 9101, Snare: 9102, Hat: 9103, 'Open Hat': 9104, Perc: 9105 } });
    const chans = (r as Array<{ op: string; channel?: { name: string; source?: number; group?: string } }>).filter(o => o.op === 'putChannel').map(o => o.channel!);
    expect(chans.find(c => c.name === 'Kick')?.source).toBe(9101);
    expect(chans.find(c => c.name === 'Open Hat')?.source).toBe(9104);
    expect(chans.filter(c => c.group === starter.DRUMS).map(c => c.name).sort()).toEqual(['Hat', 'Kick', 'Open Hat', 'Perc', 'Snare']);
    // styleFiles names each kit sample once (trap has no file-based lane)
    expect(starter.styleFiles('trap')).toEqual(['kick-trap-top.flac', 'snare-trap-clean.flac', 'clap-trap-warm.flac', 'hat-trap-tight.flac', 'bass-808-pure.flac']);
    // trap's 808: a kit row on the Bass insert, at the recipe's own fader
    const t = starter.starterOps(store.S.project, 'trap', 7, { ...SRC, kit: { '808': 9201 } });
    const b808 = (t as Array<{ op: string; channel?: { name: string; source?: number; insert: number | null; vol: number; group?: string } }>).find(o => o.op === 'putChannel' && o.channel?.name === '808')!.channel!;
    expect(b808).toMatchObject({ source: 9201, insert: 5, vol: 0.487, group: starter.DRUMS });
  });

  it('bass follows the kick; chords sit on the stabs', () => {
    for (const id of IDS) {
      const ops = starter.starterOps(store.S.project, id, 7, SRC);
      const style = starter.starterStyle(id);
      const at = Array.from({ length: 4 }, (_, b) => KICK[id].map(s => b * 16 + s)).flat();
      for (const n of pat(ops, 'Bass')?.notes ?? []) {
        expect(at).toContain(n.step);
        expect(n.p).toBeLessThan(56); // under the chords
        expect(n.p).toBeGreaterThanOrEqual(28); // and never below E1
      }
      for (const n of pat(ops, 'Chords')!.notes) {
        const inBar = (n.step % 16) / 4;
        expect(style.stabs.some(([st]) => Math.abs(st - inBar) < 0.01)).toBe(true);
      }
      expect(pat(ops, 'Melody')!.notes.length).toBeGreaterThan(0);
    }
  });

  it('drum steps: the two-bar loop repeats, the 808 lands with the kick on its own notes', () => {
    const ops = starter.starterOps(store.S.project, 'trap', 7, SRC);
    const drums = pat(ops, 'Drums')!;
    const kickCh = store.S.project.channels!.find(c => c.name === 'Kick')!.id;
    const kicks = drums.notes.filter(n => n.ch === kickCh).map(n => n.step);
    expect(kicks).toEqual([0, 32].flatMap(o => KICK.trap.map(s => o + s)));
    const c808 = (ops as Array<{ op: string; channel?: { id: number; name: string; sampler?: { semi: number } } }>).find(o => o.op === 'putChannel' && o.channel?.name === '808')!.channel!;
    const ch808 = c808.id;
    expect(c808.sampler!.semi).toBe(12); // a plain step sounds C2 (65 Hz), not the barely audible C1
    const bass = drums.notes.filter(n => n.ch === ch808);
    expect(bass.map(n => n.step)).toEqual(kicks);
    // the root, down a major third in bar 2 (Ab1 with the tune), back to the root at the turn
    expect(bass.slice(0, 4).map(n => n.p)).toEqual([24, 24, 20, 24]);
    // the hat roll and triplets play off the grid; the taught hats stay on the eighths
    const hatCh = store.S.project.channels!.find(c => c.name === 'Hat')!.id;
    const offGrid = drums.notes.filter(n => n.ch === hatCh && !Number.isInteger(n.step));
    expect(offGrid.length).toBeGreaterThan(0);
  });

  it('the chords decode to the genre-correct progression, pitch for pitch', () => {
    for (const id of IDS) {
      const chords = pat(starter.starterOps(store.S.project, id, 7, SRC), 'Chords')!;
      const perBar: Record<number, Set<number>> = {};
      for (const n of chords.notes) if (n.p != null) (perBar[Math.floor(n.step / 16)] ??= new Set()).add(n.p % 12);
      expect(Object.keys(perBar).length).toBe(4);
      for (let bar = 0; bar < 4; bar++) {
        expect([...perBar[bar]].sort((a, b) => a - b)).toEqual([...EXPECTED_PCS[id][bar]].sort((a, b) => a - b));
      }
    }
  });

  it('melody notes sound the chord of the bar they land in and never start past the pattern', () => {
    for (const id of IDS) {
      const mel = pat(starter.starterOps(store.S.project, id, 7, SRC), 'Melody')!;
      for (const n of mel.notes) {
        const bar = Math.floor(n.step / 16);
        expect(n.step).toBeLessThan(64);
        expect(EXPECTED_PCS[id][bar]).toContain(n.p! % 12);
      }
    }
  });

  it('same seed, same music: two runs differ only in ids', () => {
    const a = starter.starterOps(store.S.project, 'lofi', 42, SRC);
    const b = starter.starterOps(store.S.project, 'lofi', 42, SRC);
    expect(stripIds(a)).toEqual(stripIds(b));
  });

  it('different seeds change the melody rests and hat shades, nothing structural', () => {
    const a = starter.starterOps(store.S.project, 'lofi', 42, SRC);
    const b = starter.starterOps(store.S.project, 'lofi', 99, SRC);
    const steps = (ops: unknown[]) => pat(ops, 'Melody')!.notes.map(n => n.step).sort((x, y) => x - y);
    expect(steps(a)).not.toEqual(steps(b));
    const drumSteps = (ops: unknown[]) => pat(ops, 'Drums')!.notes.map(n => n.step);
    expect(drumSteps(a)).toEqual(drumSteps(b));
    const structural = (ops: typeof a) => stripIds(ops.filter(o => !((o as PatOp).pattern?.name === 'Melody' || (o as PatOp).pattern?.name === 'Drums')));
    expect(structural(a)).toEqual(structural(b));
  });
});

describe('starter through the mock (engine parity)', () => {
  it('the sketch lands: bpm, key, kit, synths, patterns, clips; undo takes it all back', async () => {
    await mock.projectNew(false);
    await sync();
    // the recipe's library samples (lanes and kit) are imported first, like the real action
    const files = starter.styleFiles('lofi');
    const r = await mock.importAudio({ paths: files.map(f => 'lib:Standard/' + f), step: false });
    expect(r.errors.length).toBe(0);
    await sync();
    const ops = starter.starterOps(store.S.project, 'lofi', 42, starter.starterSources('lofi', files, r.sourceIds));
    await mock.applyOps(ops, { label: 'sketch' });
    await sync();
    const p = store.S.project;
    expect(p.bpm).toBe(82);
    expect(p.key).toBe(9);
    expect(p.scale).toBe(2);
    const chans = p.channels ?? [];
    expect(chans.filter(c => c.kind === 'synth').map(c => (c as { synth: { preset: string } }).synth.preset).sort()).toEqual(['EP FM', 'Warm Bass']);
    expect(chans.find(c => c.kind === 'keys' && c.keys.instrument === 'grand-piano')).toBeTruthy(); // the melody: the bundled Grand Piano
    // the kit plays the genre's samples, not the new project's 808s
    const kick = chans.find(c => c.name === 'Kick')!;
    const kickSrc = p.sources.find(s => kick.kind === 'sample' && s.id === kick.source)!;
    expect(kickSrc.path).toBe('lib:Standard/kick-rock-tape.flac');
    expect(chans.some(c => c.name === 'Clap')).toBe(false); // lofi has no clap voice

    const byName = (name: string) => p.patterns.find(x => x.name === name);
    expect(['Drums', 'Bass', 'Chords', 'Melody'].every(n => byName(n))).toBe(true);
    const kickSteps = byName('Drums')!.notes.filter(n => n.ch === kick.id).map(n => n.step).sort((a, b) => a - b);
    expect(kickSteps.length).toBe(12);
    expect(byName('Bass')!.notes.map(n => n.step).sort((a, b) => a - b)).toEqual(kickSteps);
    expect(byName('Chords')!.notes.length).toBe(16); // 4 tones x 4 bars
    expect(p.clips.filter(c => c.kind === 'pat').length).toBe(8);
    const inserts = p.inserts.filter(i => [5, 6, 7].includes(i.id));
    expect(inserts.length).toBe(3);
    expect(inserts.find(i => i.id === 6)!.fx[0]?.type).toBe('reverb');
    await mock.undo();
    await sync();
    expect(store.S.project.bpm).toBe(128);
    expect(store.S.project.patterns.length).toBe(1);
    await mock.redo();
    await sync();
    expect(store.S.project.bpm).toBe(82);
  });
});
