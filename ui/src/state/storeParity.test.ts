// What an edit shows before the engine answers is what the engine then answers: every accepted case
// of the engine's own fixture, through the store's optimistic path.
import { describe, expect, it, vi } from 'vitest';
import fixture from '../lib/__fixtures__/ops.json';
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
