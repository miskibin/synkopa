import { be, type VariationChoices } from '../api/backend';
import { prefs } from './prefs';
import type { Clip } from '../api/types';
import { createStore } from '../lib/reactive';
import { barAt, beatAtBar, compiledSig } from '../lib/signatures';
import { endWheelGestures, enqueue, replacedAtOf, resync } from './edit';
import { playlistFront } from './actions';
import { S } from './store';
import { revealInPlaylist, setU, U } from './ui';
import { closeGenerate, generateView, openGenerate } from './generate';

interface Variation {
  clip: number; epoch?: number; from: number; to: number; name: string;
  direction: string; phase: 'edit' | 'running' | 'ready' | 'error'; error: string;
  take?: number;
}
const [view, set] = createStore<{ job: Variation | null }>({ job: null });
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
export const variation = () => view.job;
export const editDirection = (direction: string) => set('job', { direction });
/** Whether the Generate dialog is showing the variation job (the background toast hides meanwhile). */
export const variationShown = () => generateView.open && generateView.mode === 'variation';
/** Closing the dialog drops a variation that was never started; a running or finished one stays in its toast. */
export function dropUnstartedVariation() {
  if (view.job?.phase === 'edit') set('job', null);
}
export function hideVariation() { dropUnstartedVariation(); closeGenerate(); }
export function openVariation(c: Clip, beat: number) {
  if (view.job?.phase === 'running') { openGenerate('variation'); return; }
  if (!setup.downloading) setSetup({choices: null, error: ''});
  void refreshChoices();
  const map = compiledSig(S.project.sigPoints);
  const end = c.start + c.len;
  beat = Math.max(c.start, Math.min(beat, end - Math.max(1, Math.abs(end)) * Number.EPSILON));
  const bar = barAt(map, beat);
  const range = U.compSel?.clipId === c.id ? { a: c.start - c.offset + U.compSel.from, b: c.start - c.offset + U.compSel.to } : S.project.loop;
  const useRange = range && range.b > c.start && range.a < c.start + c.len && beat >= range.a && beat < range.b;
  const from = Math.max(c.start, useRange ? range.a : beatAtBar(map, bar));
  const to = Math.min(c.start + c.len, useRange ? range.b : beatAtBar(map, bar + 1));
  const name = (c.kind === 'comp' ? S.project.comps : S.project.sources)?.find(x => x.id === c.ref)?.name ?? '';
  set('job', { clip: c.id, epoch: replacedAtOf(), from, to, name, direction: view.job?.phase === 'edit' ? view.job.direction : '', phase: 'edit', error: '' });
  openGenerate('variation');
}
export async function generateVariation() {
  const j = view.job;
  if (!j || !renderAvailable() || j.phase === 'running' || j.phase === 'ready') return;
  const { clip, epoch, from, to, direction } = j;
  const options = {model: prefs().variationModel, device: prefs().variationDevice};
  set('job', { phase: 'running', error: '' });
  closeGenerate();
  try {
    endWheelGestures();
    await enqueue(async () => {});
    if (replacedAtOf() !== epoch) { set('job', null); return; }
    const take = await be().generateVariation(clip, from, to, direction, options);
    await enqueue(async () => {});
    await resync();
    if (replacedAtOf() !== epoch) { set('job', null); return; }
    set('job', { take, phase: 'ready' });
  } catch (e) {
    if (replacedAtOf() !== epoch) set('job', null);
    else set('job', { phase: 'error', error: String(e instanceof Error ? e.message : e) });
  }
}
export function revisitVariation() {
  const j = view.job;
  if (!j) return;
  if (j.epoch !== replacedAtOf()) { set('job', null); closeGenerate(); return; }
  if (j.phase !== 'ready') { openGenerate('variation'); return; }
  const c = S.project.clips.find(c => c.id === j.clip && c.kind === 'comp');
  if (c && S.project.comps?.find(cp => cp.id === c.ref)?.takes.some(t => t.id === j.take)) {
    playlistFront();
    setU('sel', [c.id]); setU('takesOpen', S.project.tracks[c.track].id, true);
    revealInPlaylist(c.track, j.from);
  }
  set('job', null);
  closeGenerate();
}
export function dismissVariation() { if (view.job?.phase !== 'running') set('job', null); }
