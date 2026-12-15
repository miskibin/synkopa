import { describe, expect, it } from 'vitest';
import type { PluginParam } from '../api/types';
import { groupPluginParams, isParamModified, paramZero, pluginControlKind, snapNormalized } from './pluginGroups';

const mk = (id: number, name: string, extra: Partial<PluginParam> = {}): PluginParam => ({
  id, name, value: 0.5, def: 0.5, display: '50 %', ...extra,
});

describe('pluginControlKind', () => {
  it('picks segmented for <= 4 short options and select for longer/many options', () => {
    expect(pluginControlKind(mk(0, 'Mode', { options: [{ value: 0, label: 'IIR' }, { value: 0.5, label: 'FIR' }, { value: 1, label: 'FFT' }] }))).toBe('segmented');
    expect(pluginControlKind(mk(0, 'Wave', { options: [0, 1, 2, 3, 4].map(i => ({ value: i / 4, label: 'W' + i })) }))).toBe('select');
    expect(pluginControlKind(mk(0, 'Algo', { options: [{ value: 0, label: 'Concert Hall Large' }, { value: 1, label: 'Plate' }] }))).toBe('select');
  });

  it('picks toggle for boolean or 2-step params and knob for continuous/integer params', () => {
    expect(pluginControlKind(mk(0, 'True Peak', { toggle: true }))).toBe('toggle');
    expect(pluginControlKind(mk(0, 'Sync', { steps: 2 }))).toBe('toggle');
    expect(pluginControlKind(mk(0, 'Slope', { steps: 4, integer: true }))).toBe('knob');
    expect(pluginControlKind(mk(0, 'Cutoff'))).toBe('knob');
  });
});

describe('paramZero and snapNormalized', () => {
  it('computes exact bipolar zero from real min/max and falls back to named bipolar defs', () => {
    expect(paramZero(mk(0, 'Gain', { min: -36, max: 36 }))).toBeCloseTo(0.5);
    expect(paramZero(mk(0, 'Input Gain', { min: -10, max: 30 }))).toBeCloseTo(0.25);
    expect(paramZero(mk(0, 'Freq', { min: 20, max: 20000, log: true }))).toBe(0);
    expect(paramZero(mk(0, 'Pan', { def: 0.5 }))).toBe(0.5);
    expect(paramZero(mk(0, 'Drive', { def: 0.5 }))).toBe(0);
  });

  it('snaps toggles and linearly stepped parameters cleanly without distorting log params', () => {
    expect(snapNormalized({ toggle: true }, 0.49)).toBe(0);
    expect(snapNormalized({ toggle: true }, 0.51)).toBe(1);
    expect(snapNormalized({ steps: 4 }, 0.35)).toBeCloseTo(1 / 3);
    expect(snapNormalized({ steps: 100, log: true }, 0.977121)).toBeCloseTo(0.977121, 6);
    expect(snapNormalized({}, 0.37)).toBe(0.37);
  });

  it('detects modified parameters relative to default', () => {
    expect(isParamModified(mk(0, 'Mix', { value: 0.5, def: 0.5 }))).toBe(false);
    expect(isParamModified(mk(0, 'Mix', { value: 0.52, def: 0.5 }))).toBe(true);
  });
});

describe('groupPluginParams', () => {
  it('keeps small ungrouped plugins in one section', () => {
    const groups = groupPluginParams([mk(0, 'Gain'), mk(1, 'Threshold'), mk(2, 'Release'), mk(3, 'True Peak', { toggle: true })]);
    expect(groups).toHaveLength(1);
    expect(groups[0].items).toHaveLength(4);
  });

  it('uses explicit host groups and strips redundant group prefixes', () => {
    const groups = groupPluginParams([
      mk(0, 'Osc 1 Pitch', { group: 'Osc 1' }),
      mk(1, 'Osc 1 Level', { group: 'Osc 1' }),
      mk(2, 'Cutoff', { group: 'Filter/Main' }),
    ]);
    expect(groups.map(g => g.title)).toEqual(['Osc 1', 'Filter / Main']);
    expect(groups[0].items.map(i => i.label)).toEqual(['Pitch', 'Level']);
    expect(groups[1].items.map(i => i.label)).toEqual(['Cutoff']);
  });

  it('groups delimiter-prefixed names and strips the prefix', () => {
    const groups = groupPluginParams([
      mk(0, 'Filter: Cutoff'), mk(1, 'Filter: Resonance'),
      mk(2, 'Amp: Attack'), mk(3, 'Amp: Release'),
      mk(4, 'Master Volume'),
    ]);
    expect(groups.map(g => g.title)).toEqual(['Filter', 'Amp', 'General']);
    expect(groups[0].items.map(i => i.label)).toEqual(['Cutoff', 'Resonance']);
  });

  it('groups trailing-indexed EQ ports like LSP Parametric Equalizer', () => {
    const groups = groupPluginParams([
      mk(4, 'Equalizer mode'),
      mk(5, 'Frequency 0'), mk(6, 'Gain 0'), mk(7, 'Quality 0'), mk(8, 'Filter type 0'), mk(9, 'Slope 0'),
      mk(10, 'Attack'),
    ]);
    expect(groups.map(g => g.title)).toEqual(['Global', 'Band 0']);
    expect(groups[1].items.map(i => i.label)).toEqual(['Frequency', 'Gain', 'Quality', 'Filter type', 'Slope']);
  });

  it('groups flat ungrouped VST parameter lists into semantic audio sections', () => {
    const names = ['Input', 'Output', 'Mix', 'Drive', 'Tone', 'Attack', 'Release', 'Threshold', 'Ratio', 'Width', 'Low', 'High'];
    const groups = groupPluginParams(names.map((n, i) => mk(i, n)));
    expect(groups.map(g => g.title)).toEqual(['Input & Output', 'Tone & Filter', 'Dynamics', 'General']);
    expect(groups.find(g => g.title === 'Input & Output')!.items.map(i => i.label)).toEqual(['Input', 'Output', 'Mix']);
    expect(groups.find(g => g.title === 'Dynamics')!.items.map(i => i.label)).toEqual(['Attack', 'Release', 'Threshold', 'Ratio']);
  });
});
