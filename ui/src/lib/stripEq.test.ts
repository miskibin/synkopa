import { describe, expect, it } from 'vitest';
import { EQ_DEFAULT, EQ_PARAM_IDS, eqDenorm, eqFlat, eqIsDefault, eqNorm, eqOf, eqResponse, eqValueText } from './stripEq';
import { denormalize, normalize, readTarget, targetKey, targetLabel, writeTargetOps } from './automation';
import { emptyProject } from './factory';
import type { StripEq } from '../api/types';

const eq = (p: Partial<StripEq>): StripEq => ({ ...EQ_DEFAULT, ...p });

describe('strip EQ values', () => {
  it('normalizes like the engine (model.rs StripEq::norm / denorm)', () => {
    for (const p of EQ_PARAM_IDS) for (const v of [0, 0.25, 0.5, 1]) expect(eqNorm(p, eqDenorm(p, v))).toBeCloseTo(v, 6);
    // gains linear ±18 dB; corners logarithmic
    expect(eqDenorm('lo', 0.5)).toBeCloseTo(0, 6);
    expect(eqDenorm('mid', 1)).toBe(18);
    expect(eqDenorm('midF', 0.5)).toBeCloseTo(1000, 3);
    expect(eqDenorm('hp', 0)).toBe(20);
    expect(eqDenorm('lp', 1)).toBeCloseTo(20000, 3);
  });
  it('fills an older or partial insert with the defaults', () => {
    expect(eqOf({})).toEqual(EQ_DEFAULT);
    expect(eqOf({ eq: { lo: 3 } })).toEqual(eq({ lo: 3 }));
    expect(eqIsDefault(eqOf({}))).toBe(true);
    expect(eqIsDefault(eq({ slope: 'hard' }))).toBe(false);
  });
  it('is flat when off, or with every band at 0 dB and both filters out', () => {
    expect(eqFlat(EQ_DEFAULT)).toBe(true);
    expect(eqFlat(eq({ on: false, lo: 12 }))).toBe(true);
    expect(eqFlat(eq({ hp: 21 }))).toBe(false);
    expect(eqFlat(eq({ lp: 19999 }))).toBe(false);
  });
  it('draws the response the engine measures (strip_eq_tests.rs)', () => {
    expect(eqResponse(EQ_DEFAULT, 1000)).toBe(0);
    expect(eqResponse(eq({ lo: 6 }), 30)).toBeCloseTo(6, 0);
    expect(eqResponse(eq({ mid: -9 }), 1000)).toBeCloseTo(-9, 1);
    expect(eqResponse(eq({ hi: 12 }), 16000)).toBeGreaterThan(11);
    // the slopes: two octaves under a 1 kHz high-pass, and the −3 dB corner
    expect(eqResponse(eq({ hp: 1000, slope: 'gentle' }), 250)).toBeCloseTo(-24, -1);
    expect(eqResponse(eq({ hp: 1000, slope: 'normal' }), 250)).toBeCloseTo(-48, -1);
    expect(eqResponse(eq({ hp: 1000, slope: 'hard' }), 500)).toBeCloseTo(-48, 0);
    expect(eqResponse(eq({ lp: 1000 }), 1000)).toBeCloseTo(-3, 0);
    expect(eqResponse(eq({ on: false, lp: 100 }), 5000)).toBe(0);
  });
  it('says Off at the filters’ ends', () => {
    expect(eqValueText('hp', 20)).toBe('Off');
    expect(eqValueText('lp', 20000)).toBe('Off');
    expect(eqValueText('lp', 1200)).toBe('1.20 kHz');
    expect(eqValueText('lo', 3)).toBe('+3.0 dB');
    expect(eqValueText('loF', 120)).toBe('120 Hz');
  });
});

describe('strip EQ automation target', () => {
  const p = emptyProject();
  const id = p.inserts[1].id;
  const t = { kind: 'insertEq' as const, id, param: 'lp' as const };
  it('reads, writes and names the insert’s EQ', () => {
    expect(readTarget(p, t)).toBe(20000);
    expect(normalize(p, null, t, 20000)).toBeCloseTo(1, 6);
    expect(denormalize(p, null, t, 0)).toBe(20);
    const ops = writeTargetOps(p, t, 800)!;
    expect(ops).toHaveLength(1);
    expect(ops[0]).toMatchObject({ op: 'putInsert', insert: { id, eq: { ...EQ_DEFAULT, lp: 800 } } });
    expect(targetKey(t)).toBe('ie:' + id + ':lp');
    expect(targetLabel(p, null, t)).toContain('Low-pass');
  });
});
