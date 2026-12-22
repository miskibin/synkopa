// Replay the engine's fixtures through MockBackend.applyOps, including revision and undo.
// The mock builds its initial project from `window.__waveFixture` (the perf harness hook);
// node has no window, so it is stubbed per test.
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import fixture from '../lib/__fixtures__/ops.json';
import { close } from '../lib/closeCompare';
import { projectEq } from '../lib/projectEq';
import { MockBackend } from './mock';
import type { Op, Project } from './types';

type Row = { name: string; base: string; ops: Op[]; result: Project | null; error: string | null };
const bases = fixture.bases as unknown as Record<string, Project>;
const rows = fixture.cases as unknown as Row[];

beforeAll(() => {
  vi.stubGlobal('window', {});
});

// each backend runs a 60 Hz frame clock; release it as soon as its case ends so neither
// the timers nor the project states accumulate across the suite
const created: MockBackend[] = [];
afterEach(() => {
  for (const be of created.splice(0)) be.dispose();
});

function withBase(key: string): MockBackend {
  vi.stubGlobal('window', { __waveFixture: structuredClone(bases[key]) });
  const be = new MockBackend();
  created.push(be);
  return be;
}

/** A fixture with the explicit-default shapes the engine never writes (an old project, or a
 * hand-fed perf fixture): `stretch: 1` on a clip and no `key` field at all. */
function withRawDefaults(): MockBackend {
  const raw = structuredClone(bases.main);
  raw.clips[1].stretch = 1;
  delete (raw as { key?: number | null }).key;
  vi.stubGlobal('window', { __waveFixture: raw });
  const be = new MockBackend();
  created.push(be);
  return be;
}

describe('MockBackend parity with the engine (ops.json)', () => {
  it('keeps the fixture broad across operation kinds, accepts and rejections', () => {
    const kinds = new Set(rows.flatMap(r => r.ops.map(o => o.op)));
    expect(kinds.size).toBe(34);
    expect(rows.filter(r => r.error).length).toBeGreaterThanOrEqual(50);
    expect(rows.filter(r => !r.error).length).toBeGreaterThanOrEqual(30);
  });

  for (const row of rows) {
    it(`applyOps: ${row.name}`, async () => {
      const be = withBase(row.base);
      if (row.error) {
        let msg = '';
        try {
          await be.applyOps(row.ops);
        } catch (e) {
          msg = String(e).replace(/^Error: /, '');
        }
        expect(msg).toBe(row.error);
        const st = await be.getState();
        close(st.project, bases[row.base]);
        expect(st.revision).toBe(1);
        expect(st.canUndo).toBe(false);
        return;
      }
      const { revision } = await be.applyOps(row.ops);
      const st = await be.getState();
      expect(st.revision).toBe(revision);
      close(st.project, row.result);
      const changed = !projectEq(bases[row.base], row.result);
      expect(st.revision).toBe(changed ? 2 : 1);
      expect(st.canUndo).toBe(changed);
    });
  }

  it('a fixture carrying explicit defaults is normalized at the door, so identical re-puts stay no-ops', async () => {
    const be = withRawDefaults();
    // the clip re-put is byte-identical to what the engine stores (defaults dropped), and
    // clearing an absent key to null is what the engine already holds — both are no-ops
    const clip = structuredClone(bases.main.clips[1]);
    const r1 = await be.applyOps([{ op: 'putClips', clips: [clip] }]);
    expect(r1.revision).toBe(1);
    expect((await be.getState()).canUndo).toBe(false);
    const r2 = await be.applyOps([{ op: 'setKey', key: null, scale: bases.main.scale ?? 1 }]);
    expect(r2.revision).toBe(1);
    const st = await be.getState();
    expect(st.canUndo).toBe(false);
    expect(st.project.key ?? null).toBeNull();
  });

  it('rejects a dead automation target with the shared INVALID_TARGET prefix, like the engine', async () => {
    const be = withBase('main');
    const ops = [{
      op: 'putAutomation',
      automation: { id: 51, name: 'x', color: '#e0a44a', target: { kind: 'plugin', fxId: 903, paramId: 999 }, points: [] },
    }] as unknown as Op[];
    await expect(be.applyOps(ops)).rejects.toThrow(/^INVALID_TARGET: effect 903 has no plugin parameter 999 to automate$/);
    const st = await be.getState();
    expect(st.project.automations?.length ?? 0).toBe(bases.main.automations?.length ?? 0);
  });

  it('undo returns to the base project, redo reapplies', async () => {
    const be = withBase('main');
    await be.applyOps([{ op: 'setBpm', bpm: 140 }]);
    const afterUndo = await be.undo();
    expect(afterUndo.project.bpm).toBe(bases.main.bpm);
    expect(afterUndo.canRedo).toBe(true);
    const afterRedo = await be.redo();
    expect(afterRedo.project.bpm).toBe(140);
  });

  it('a Patcher edit is one undo step, and its ids are not handed out again after the undo', async () => {
    // like the engine (tests/patcher.rs): undo restores the graph, the id high-water mark stays
    const be = withBase('patcher');
    const owner = () => be.getState().then(s => s.project.inserts[2].fx.find(f => f.id === 970)!);
    await be.applyOps([{ op: 'editPatch', patcherId: 970, changes: [
      { change: 'add', module: { fx: { id: 980, type: 'comp', bypass: false, mix: 1, preset: null, params: {} }, x: 0, y: 0 } },
      { change: 'connect', cable: { id: 981, from: { kind: 'module', id: 972 }, to: { kind: 'module', id: 980 }, gain: 1 } },
    ] }]);
    expect((await owner()).patch!.modules.map(m => m.fx.id)).toEqual([971, 972, 980]);
    const undone = await be.undo();
    expect((await owner()).patch).toEqual(bases.patcher.inserts[2].fx.find(f => f.id === 970)!.patch);
    expect(undone.project.nextId).toBe(982);
    const redone = await be.redo();
    expect(redone.project.nextId).toBe(982);
    expect((await owner()).patch!.cables.map(c => c.id)).toEqual([973, 974, 975, 981]);
  });
});
