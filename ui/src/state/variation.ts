import { be, type VariationChoices } from '../api/backend';
import { prefs } from './prefs';
import type { Clip } from '../api/types';
import { createStore } from '../lib/reactive';
import { barAt, beatAtBar, compiledSig } from '../lib/signatures';
import { S } from './store';
import { U } from './ui';
import { generateSession, generateView, openGenerate } from './generate';
import { t } from '../lib/i18n';

export interface VariationTarget { clip: number; kind: Clip['kind']; from: number; to: number; name: string }
const [view, set] = createStore<{ target: VariationTarget | null }>({ target: null });
const [setup, setSetup] = createStore<{choices: VariationChoices | null; error: string; downloading: string; done: number; total: number}>(
  { choices: null, error: '', downloading: '', done: 0, total: 0 });
export const variationSetup = setup;
let discovery = 0;
async function refreshChoices() {
  const request = ++discovery;
  try {
    const choices = await be().variationChoices();
    if (request === discovery) setSetup({choices, error: ''});
  } catch (e) {
    if (request === discovery) setSetup({choices: null, error: String(e)});
  }
}
export async function downloadSelectedModel() {
  if (setup.downloading) return;
  const model = prefs().variationModel;
  setSetup({downloading: model, error: '', done: 0, total: selectedModel()?.bytes ?? 0});
  try { await be().downloadVariationModel(model, (done, total) => setSetup({done, total})); await refreshChoices(); }
  catch (e) { const msg = String(e instanceof Error ? e.message : e); if (!msg.includes('download cancelled')) setSetup('error', msg); }
  finally { setSetup('downloading', ''); }
}
export function cancelModelDownload() { if (setup.downloading) void be().cancelVariationDownload(); }
export function refreshVariationSetup() { void refreshChoices(); }
export const selectedModel = () => setup.choices?.models.find(m => m.id === prefs().variationModel);
export const renderAvailable = () => setup.choices?.ready && selectedModel()?.installed &&
  (!prefs().variationDevice || setup.choices.devices.includes(prefs().variationDevice));
/** The clip range the Variation tab works on: picked when the tab opens from a clip. */
export const variation = () => view.target;
export function clearVariation() { set('target', null); }
/** Opens the Generate window's Variation tab on clip `c` (audio, comp or pattern) at `beat`: the comp
 *  selection or loop range around `beat` when there is one, otherwise the bar under it. */
export function openVariation(c: Clip, beat: number) {
  const map = compiledSig(S.project.sigPoints);
  const end = c.start + c.len;
  beat = Math.max(c.start, Math.min(beat, end - Math.max(1, Math.abs(end)) * Number.EPSILON));
  const bar = barAt(map, beat);
  const range = U.compSel?.clipId === c.id ? { a: c.start - c.offset + U.compSel.from, b: c.start - c.offset + U.compSel.to } : S.project.loop;
  const useRange = range && range.b > c.start && range.a < c.start + c.len && beat >= range.a && beat < range.b;
  const from = Math.max(c.start, useRange ? range.a : beatAtBar(map, bar));
  const to = Math.min(c.start + c.len, useRange ? range.b : beatAtBar(map, bar + 1));
  const name = (c.kind === 'comp' ? S.project.comps?.find(x => x.id === c.ref)?.name
    : c.kind === 'pat' ? S.project.patterns.find(x => x.id === c.ref)?.name
      : S.project.sources.find(x => x.id === c.ref)?.name) ?? '';
  const prev = variation(), session = generateSession();
  if (!prev || prev.clip !== c.id || prev.kind !== c.kind || prev.from !== from || prev.to !== to) {
    if (session?.busy() || session?.switching() || session?.installing() || setup.downloading) {
      session?.setError(t('gen.sourceBusy'));
      openGenerate(generateView.mode);
      return;
    }
    session?.resetVariation();
  }
  set('target', { clip: c.id, kind: c.kind, from, to, name });
  if (!setup.downloading) void refreshChoices();
  openGenerate('variation');
}
