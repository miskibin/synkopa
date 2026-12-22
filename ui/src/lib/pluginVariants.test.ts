import { expect, it } from 'vitest';
import type { PluginInfo } from '../api/types';
import { pluginVariants, variantName } from './pluginVariants';

const p = (name: string, format: PluginInfo['format'] = 'vst3', over: Partial<PluginInfo> = {}): PluginInfo =>
  ({ name, format, vendor: 'Acme', category: 'Instrument', path: `/p/${name}.${format}`, cid: name + format, ...over });

it('lists a plugin installed as VST3 and CLAP once, VST3 first, sorted by name', () => {
  const r = pluginVariants([p('Vital', 'clap', { vendor: 'Vital Audio' }), p('Abacus'), p('Vital', 'vst3', { vendor: 'Vital' }), p('Synth 10'), p('Synth 9')]);
  expect(r.map(g => g.map(x => x.name + ' ' + x.format))).toEqual([['Abacus vst3'], ['Synth 9 vst3'], ['Synth 10 vst3'], ['Vital vst3', 'Vital clap']]);
});
it('keeps two makers of the same name apart', () => {
  expect(pluginVariants([p('Piano'), p('Piano', 'clap', { vendor: 'Other' })])).toHaveLength(2);
});
it('prefers the build that runs here', () => {
  expect(pluginVariants([p('X', 'vst3', { unsupported: 'no' }), p('X', 'clap')])[0].map(x => x.format)).toEqual(['clap', 'vst3']);
});
it('drops the same build found twice and names two different ones by their file', () => {
  expect(pluginVariants([p('X'), p('X', 'vst3', { path: '/q/X.vst3' })])[0]).toHaveLength(1);
  const g = pluginVariants([p('X', 'vst3', { cid: 'a', path: '/one/X.vst3' }), p('X', 'vst3', { cid: 'b', path: 'C:\\two\\X.vst3' })])[0];
  expect(g.map(x => variantName(x, g))).toEqual(['VST3 · one/X.vst3', 'VST3 · two/X.vst3']);
});
it('names no script-only name as the same plugin', () => {
  expect(pluginVariants([p('++', 'vst3'), p('!!', 'clap')])).toHaveLength(2);
});
