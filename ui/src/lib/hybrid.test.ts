import { assert, describe, expect, it } from 'vitest';
import { SYNTH_CATALOG as synth } from '../api/synthCatalog';
import { HYBRID_CATALOG as hybrid } from '../api/hybridCatalog';
import { emptyProject, mockCatalog } from '../api/mockData';
import type { Channel } from '../api/types';
import { autoValueText, denormalize, normalize, readTarget, targetLabel, writeTargetOps } from './automation';
import { applyPatternOp, PatternOpError } from './pattern';
import { catalogFor, hybridLayerName, hybridTexture, hybridView, macroNames, matrixDests, newHybridChannel, newSynthChannel, synthOf, synthParam, synthParams, synthValue, withMacroName, withSynthParam, withSynthPreset } from './synth';

const cat = hybridView(synth, hybrid);

describe('hybrid catalog', () => {
  it('is the synth plus the Hybrid\'s own sections, starting from its own values', () => {
    expect(cat.sections.map(s => s.id)).toEqual([...synth.sections.map(s => s.id), 'layer', 'lfilter', 'lenv', 'grain', 'sculpt']);
    expect(cat.sections.find(s => s.id === 'layer')!.params.map(d => d.id)).toEqual(['smp_level', 'smp_coarse', 'smp_fine', 'smp_start', 'smp_oscfade', 'smp_route', 'smp_pan', 'smp_play']);
    expect(cat.sections.at(-1)!.params.map(d => d.id)).toEqual(['hy_balance', 'hy_tone', 'hy_space', 'hy_env']);
    // a Hybrid starts with its recordings up and oscillator 1 down; the synth's own defaults are untouched
    expect(synthParam(cat, 'smp_level')!.def).toBe(100);
    expect(synthParam(cat, 'o1_level')!.def).toBe(0);
    expect(synthParam(synth, 'o1_level')!.def).toBe(80);
    expect(synthParam(synth, 'smp_level')).toBeUndefined();
    // one view per catalog (a component's stable input)
    expect(hybridView(synth, hybrid)).toBe(cat);
    const c = mockCatalog();
    expect(catalogFor(c, { kind: 'hybrid' })).toBe(hybridView(c.synth, c.hybrid));
    expect(catalogFor(c, { kind: 'synth' })).toBe(c.synth);
  });

  it('has complete presets on catalog instruments, in every category', () => {
    const n = synthParams(cat).length;
    expect(hybrid.presets.length).toBeGreaterThanOrEqual(10);
    for (const p of hybrid.presets) {
      expect(Object.keys(p.params).length, p.name).toBe(n);
      expect(p.params.smp_level, p.name).toBeGreaterThan(0);
      expect(hybrid.categories, p.name).toContain(p.category);
    }
    for (const c of hybrid.categories) expect(hybrid.presets.some(p => p.category === c), c).toBe(true);
  });
});

describe('hybrid channels', () => {
  it('a new channel plays its preset on the preset\'s instrument; a plain one the grand piano alone', () => {
    const c = newHybridChannel(cat, 7, 'Glass Bell');
    assert(c.kind === 'hybrid', 'Glass Bell creates a Hybrid channel');
    expect(c.hybrid.instrument).toBe('glockenspiel');
    expect(c.hybrid.preset).toBe('Glass Bell');
    expect(synthOf(c)).toBe(c.hybrid);
    const plain = newHybridChannel(cat, 8, null);
    assert(plain.kind === 'hybrid', 'a blank Hybrid uses the sample layer');
    expect(plain.name).toBe('Hybrid');
    expect(plain.hybrid.instrument).toBe('grand-piano');
    expect(synthValue(cat, plain.hybrid, 'smp_level')).toBe(100);
    expect(synthValue(cat, plain.hybrid, 'o1_level')).toBe(0);
  });

  it('a knob edits the patch and keeps the instrument; a preset brings its own', () => {
    const c = newHybridChannel(cat, 7, 'Glass Bell');
    const e = withSynthParam(cat, c, 'smp_oscfade', 5000);
    if (e.kind !== 'hybrid') throw new Error('kind');
    expect(e.hybrid.params.smp_oscfade).toBe(2000);
    expect(e.hybrid.preset).toBeNull();
    expect(e.hybrid.instrument).toBe('glockenspiel');
    const p = withSynthPreset(cat, e, 'Lo-Fi Flute');
    if (p.kind !== 'hybrid') throw new Error('kind');
    expect(p.hybrid).toMatchObject({ instrument: 'flute', preset: 'Lo-Fi Flute' });
    // the layer's knobs are not a synth channel's
    const s = newSynthChannel(synth, 9, null);
    expect(withSynthParam(synth, s, 'smp_level', 50)).toBe(s);
  });

  it('the ops accept a Hybrid and check its parameters and instrument like the engine', () => {
    const p = emptyProject();
    const c = newHybridChannel(cat, 4242, 'Kalimba Sky');
    const put = (ch: Channel) => applyPatternOp(p, { op: 'putChannel', channel: ch }, true);
    put(c);
    expect((p.channels ?? []).some(x => x.id === 4242 && x.kind === 'hybrid')).toBe(true);
    assert(c.kind === 'hybrid', 'Kalimba Sky creates a Hybrid channel');
    expect(() => put({ ...c, hybrid: { ...c.hybrid, instrument: 'theremin' } })).toThrow(PatternOpError);
    expect(() => put({ ...c, hybrid: { ...c.hybrid, instrument: 'theremin' } })).toThrow(/theremin/);
    expect(() => put({ ...c, hybrid: { ...c.hybrid, params: { nope: 1 } } })).toThrow(PatternOpError);
    // a synth channel has no sample layer
    const s = newSynthChannel(synth, 4243, null);
    assert(s.kind === 'synth', 'a blank synth has no sample layer');
    expect(() => put({ ...s, synth: { preset: null, params: { smp_level: 50 } } })).toThrow(PatternOpError);
    // the matrix's Hybrid destinations are refused on a synth (as `ops.rs` does), kept on a Hybrid
    expect(() => put({ ...s, synth: { preset: null, params: { m1_dst: hybrid.hybridDests } } })).toThrow(/Hybrid's own/);
    expect(() => put({ ...s, synth: { preset: null, params: { m1_dst: hybrid.hybridDests - 1 } } })).not.toThrow();
    expect(() => put({ ...c, hybrid: { ...c.hybrid, params: { m1_dst: hybrid.hybridDests } } })).not.toThrow();
  });

  it('automation reads and writes a Hybrid\'s parameters, the layer\'s too', () => {
    const p = { ...emptyProject(), channels: [newHybridChannel(cat, 4242, 'Glass Bell')] };
    const t = { kind: 'synth' as const, chanId: 4242, param: 'smp_level' };
    expect(readTarget(p, t)).toBe(100);
    const ops = writeTargetOps(p, t, 40);
    expect(ops).toHaveLength(1);
    const ch = (ops![0] as { channel: Channel }).channel;
    expect(ch.kind === 'hybrid' && ch.hybrid.params.smp_level).toBe(40);
    expect(ch.kind === 'hybrid' && ch.hybrid.instrument).toBe('glockenspiel');
    // a layer parameter keeps its range, name and unit; a shared one starts from the Hybrid's value
    const c = mockCatalog();
    const coarse = { kind: 'synth' as const, chanId: 4242, param: 'smp_coarse' };
    expect(normalize(p, c, coarse, 12)).toBeCloseTo(0.75);
    expect(denormalize(p, c, coarse, 0.25)).toBeCloseTo(-12);
    expect(targetLabel(p, c, coarse)).toContain('Coarse');
    expect(autoValueText(p, c, coarse, 0.75)).toContain('st');
    const plain = { ...p, channels: [newHybridChannel(cat, 4242, null)] };
    if (plain.channels[0].kind === 'hybrid') plain.channels[0].hybrid.params = {};
    expect(denormalize(plain, c, { kind: 'synth', chanId: 4242, param: 'smp_level' }, 0.5)).toBeCloseTo(100);
  });
});

describe('Hybrid 2 state', () => {
  const someTex = hybrid.textures[0];
  const preset = hybrid.presets[0];

  it('a preset brings its macro names and its source; the user\'s own sample gives way', () => {
    const c = newHybridChannel(cat, 7, preset.name);
    assert(c.kind === 'hybrid', 'a Hybrid');
    expect(c.hybrid.macros).toEqual(preset.macros);
    const own = { ...c, hybrid: { ...c.hybrid, sample: 42, macros: ['A', 'B', 'C', 'D'] } };
    const next = withSynthPreset(cat, own, hybrid.presets[1].name);
    assert(next.kind === 'hybrid', 'a Hybrid');
    expect(next.hybrid.sample).toBeUndefined();
    expect(next.hybrid.macros).toEqual(hybrid.presets[1].macros);
    expect(next.hybrid.instrument).toBe(hybrid.presets[1].instrument);
    // a knob keeps the source and the names
    const k = withSynthParam(cat, own, 'gr_size', 120);
    assert(k.kind === 'hybrid', 'a Hybrid');
    expect(k.hybrid).toMatchObject({ sample: 42, macros: ['A', 'B', 'C', 'D'], preset: null });
    expect(k.hybrid.params.gr_size).toBe(120);
  });

  it('names macros: the stored ones, the defaults, a rename cut to 24 characters', () => {
    expect(macroNames({})).toEqual(['Macro 1', 'Macro 2', 'Macro 3', 'Macro 4']);
    expect(macroNames({ macros: ['Tone', ''] })).toEqual(['Tone', 'Macro 2', 'Macro 3', 'Macro 4']);
    expect(withMacroName({}, 2, '  Shimmer  ')).toEqual(['Macro 1', 'Shimmer', 'Macro 3', 'Macro 4']);
    expect(withMacroName({}, 1, 'x'.repeat(40))[0]).toHaveLength(24);
    // back to four defaults: stored as none
    expect(withMacroName({ macros: ['Tone', 'Macro 2', 'Macro 3', 'Macro 4'] }, 1, '')).toEqual([]);
  });

  it('knows its textures, and names what the layer plays', () => {
    expect(hybridTexture(hybrid, 'tex:' + someTex.id)).toEqual(someTex);
    expect(hybridTexture(hybrid, someTex.id)).toBeUndefined();
    expect(hybridLayerName({ instrument: 'tex:' + someTex.id }, [])).toBe(someTex.name);
    expect(hybridLayerName({ instrument: 'grand-piano' }, [])).toBe('Grand Piano');
    expect(hybridLayerName({ instrument: 'grand-piano', sample: 5 }, [{ id: 5, name: 'Vocal take' }])).toBe('Vocal take');
  });

  it('a synth channel\'s matrix stops before the Hybrid\'s own destinations', () => {
    const all = [...Array.from({ length: 16 }, (_, i) => `d${i}`), 'Layer level', 'Layer cutoff', 'Grain position', 'Grain size', 'Grain density', 'Balance'];
    expect(matrixDests(all, 'synth', hybrid.hybridDests)).toHaveLength(16);
    expect(matrixDests(all, 'synth', hybrid.hybridDests)).not.toContain('Layer level');
    expect(matrixDests(all, 'hybrid', hybrid.hybridDests)).toEqual(all);
  });

  it('the ops check a Hybrid like the engine: textures, its own sample, macro names; removing the source clears it', () => {
    const p = emptyProject();
    p.sources.push({ id: 900, name: 'Vocal take', path: 'C:/a/vocal.wav', color: '#fff', dur: 2, sr: 48000, ch: 1 } as never);
    const c = newHybridChannel(cat, 4250, preset.name);
    assert(c.kind === 'hybrid', 'a Hybrid');
    const put = (h: Partial<typeof c.hybrid>) => applyPatternOp(p, { op: 'putChannel', channel: { ...c, hybrid: { ...c.hybrid, ...h } } }, true);
    put({ instrument: 'tex:' + someTex.id });
    expect(() => put({ instrument: 'tex:nope' })).toThrow(PatternOpError);
    put({ sample: 900 });
    expect(() => put({ sample: 901 })).toThrow(/source/);
    expect(() => put({ macros: ['a', 'b', 'c', 'd', 'e'] })).toThrow(/macro/);
    expect(() => put({ macros: ['x'.repeat(25)] })).toThrow(/macro/);
    put({ macros: ['x'.repeat(24)] });
    // every Hybrid parameter is a Hybrid's; a synth channel rejects them
    put({ params: { gr_pos: 40, lf_cutoff: 800, hy_tone: 20, la_a: 5 } });
    const s = newSynthChannel(synth, 4251, null);
    assert(s.kind === 'synth', 'a synth');
    for (const id of ['gr_pos', 'lf_cutoff', 'la_a', 'hy_tone', 'smp_route']) {
      expect(() => applyPatternOp(p, { op: 'putChannel', channel: { ...s, synth: { preset: null, params: { [id]: 1 } } } }, true), id).toThrow(PatternOpError);
    }
    put({ sample: 900 });
    applyPatternOp(p, { op: 'removeSource', id: 900 }, true);
    const after = p.channels!.find(x => x.id === 4250);
    assert(after?.kind === 'hybrid', 'still a Hybrid');
    expect(after.hybrid.sample).toBeUndefined();
  });
});
