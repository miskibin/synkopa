// What an edit shows before the engine answers is what the engine then answers: every accepted case
// of the engine's own fixture, through the store's optimistic path.
import { describe, expect, it, vi } from 'vitest';
import fixture from '../lib/__fixtures__/ops.json';
import { newClip } from '../lib/clipOps';
import { close } from '../lib/closeCompare';
import type { Op, Project, StateDto } from '../api/types';
import { snapshot } from 'solid-js';
import { applyLocal, arrVersion, onArrangementChange, rawOf, replaceState, S } from './store';

vi.mock('../api/backend', () => ({ be: () => ({}), getBackend: async () => ({}) }));

type Row = { name: string; base: string; ops: Op[]; result: Project | null; error: string | null };
const bases = fixture.bases as unknown as Record<string, Project>;
const rows = fixture.cases as unknown as Row[];
let revision = 0;
const show = (project: Project) => replaceState({ revision: ++revision, project: structuredClone(project), transport: {}, canUndo: false, canRedo: false, path: null, dirty: false } as unknown as StateDto);

describe('the optimistic store matches the engine (ops.json)', () => {
  for (const row of rows) {
    it(row.name, () => {
      show(bases[row.base]);
      const before = structuredClone(rawOf(S.project));
      applyLocal(structuredClone(row.ops));
      const shown = snapshot(S.project), mirror = rawOf(S.project);
      expect(shown, 'the store and its plain mirror').toEqual(mirror);
      if (row.error) { if (row.ops.length === 1) expect(mirror).toEqual(before); return; }
      close(JSON.parse(JSON.stringify(mirror)), row.result);
    });
  }
});

describe('what an edit takes along is redrawn', () => {
  for (const name of ["removeFx of a Patcher drops what drove its modules", "putChannel with another plugin drops the old plugin's automations and bindings", 'a frozen channel a playing clip plays is unfrozen']) {
    it(name, () => {
      const row = rows.find(r => r.name === name)!;
      show(bases[row.base]);
      const version = arrVersion(), full: boolean[] = [];
      const off = onArrangementChange(ops => { full.push(ops === null); });
      applyLocal(structuredClone(row.ops));
      off();
      expect(full).toContain(true);
      expect(arrVersion()).toBeGreaterThan(version);
    });
  }

  it('an effect knob and a clip move ask for no full redraw', () => {
    show(bases.main);
    const full: boolean[] = [];
    const off = onArrangementChange(ops => { full.push(ops === null); });
    const m = bases.main.inserts.find(x => x.fx.some(f => f.type !== 'plugin'))!, fx = m.fx.find(f => f.type !== 'plugin')!;
    applyLocal([{ op: 'putFx', insertId: m.id, fx: { ...structuredClone(fx), bypass: !fx.bypass } }]);
    applyLocal([{ op: 'putClips', clips: [{ ...structuredClone(bases.main.clips[0]), start: 8 }] }]);
    off();
    expect(full).toEqual([false]);
  });
});

it('linked edits follow reordered lanes and never spread to unrelated channels on the same bus', () => {
  const p = structuredClone(bases.main);
  const [a, b] = p.tracks, [c, other] = p.channels!;
  const m = p.inserts.find(x => x.id !== 0)!;
  a.insert = m.id;
  a.instrumentChannel = c.id;
  c.insert = other.insert = m.id;
  show(p);
  applyLocal([{ op: 'putTrack', track: { ...a, id: b.id } }, { op: 'putTrack', track: { ...b, id: a.id } }]);
  expect(S.project.tracks[0].instrumentChannel).toBeUndefined();
  expect(S.project.tracks[1].instrumentChannel).toBe(c.id);
  applyLocal([{ op: 'putInsert', insert: { ...m, name: 'Tape keys', muted: true, color: '#143842' } }]);
  expect(S.project.tracks[1]).toMatchObject({ name: 'Tape keys', muted: true, color: '#143842' });
  expect(S.project.channels![0]).toMatchObject({ name: 'Tape keys', mute: true, color: '#143842' });
  expect(rawOf(S.project.channels![1])).toEqual(other);
  const clips = [newClip(100, 1, 24, 4, 'pat', p.patterns[1].id), newClip(101, 1, 28, 4, 'auto', p.automations![0].id)];
  applyLocal([{ op: 'putClips', clips }]);
  expect(S.project.clips.slice(-2).map(x => [x.track, x.kind])).toEqual([[1, 'pat'], [1, 'auto']]);
  expect(S.project.tracks[1].instrumentChannel).toBe(c.id);
  applyLocal([{ op: 'putChannel', channel: { ...c, insert: null } }]);
  expect(S.project.tracks[1].instrumentChannel).toBeUndefined();
  expect(snapshot(S.project)).toEqual(rawOf(S.project));
});

describe('a link that ends takes its mirrored solo along', () => {
  const linkedSolo = () => {
    const p = structuredClone(bases.main);
    const [a] = p.tracks, [c] = p.channels!, m = p.inserts.find(x => x.id !== 0)!;
    a.insert = c.insert = m.id;
    a.instrumentChannel = c.id;
    a.solo = c.solo = m.solo = a.muted = c.mute = m.muted = true;
    show(p);
    return { a, b: p.tracks[1], c, m };
  };
  const now = (c: { id: number }, m: { id: number }) => ({ c: S.project.channels!.find(x => x.id === c.id)!, m: S.project.inserts.find(x => x.id === m.id) });

  it.each(['removeTrack', 'removeInsert', 'reroute', 'unlink'] as const)('%s', how => {
    const { a, c, m } = linkedSolo();
    const { instrumentChannel: _, ...free } = a;
    applyLocal([how === 'removeTrack' ? { op: 'removeTrack', id: a.id } : how === 'removeInsert' ? { op: 'removeInsert', id: m.id }
      : how === 'reroute' ? { op: 'putChannel', channel: { ...c, insert: null } } : { op: 'putTrack', track: free }] as Op[]);
    const x = now(c, m);
    expect(x.c).toMatchObject({ solo: false, mute: true });
    if (how !== 'removeInsert') expect(x.m).toMatchObject({ solo: false, muted: false });
    if (how !== 'removeTrack') expect(S.project.tracks[0]).toMatchObject({ solo: true, muted: true });
    expect(snapshot(S.project)).toEqual(rawOf(S.project));
  });

  it('but a lane move keeps both', () => {
    const { a, b, c, m } = linkedSolo();
    applyLocal([{ op: 'putTrack', track: { ...a, id: b.id } }, { op: 'putTrack', track: { ...b, id: a.id } }]);
    expect(now(c, m)).toMatchObject({ c: { solo: true }, m: { solo: true, muted: true } });
  });
});
