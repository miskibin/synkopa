// "Extract stems" (FL's *Extract stems from sample*): the dialog's open clip, the one job that may run
// (model download, then the separation, in the background while the musician keeps working) and its
// last error. The job is not queued behind edits (`enqueue`): it takes minutes and edits must go on.
import { createStore } from '../lib/reactive';
import { be } from '../api/backend';
import { ERR_NO_STEM_MODEL } from '../api/errors';
import type { Id, StemId, StemModelStatus, StemsProgress } from '../api/types';
import { t } from '../lib/i18n';
import { endWheelGestures, enqueue, resync } from './edit';
import { S } from './store';
import { say, setU } from './ui';

export const STEM_IDS: StemId[] = ['drums', 'bass', 'other', 'vocals'];
/** The colours the engine gives each stem's track (app/src/stems_actions.rs `STEMS`). */
export const STEM_COLORS: Record<StemId, string> = { drums: '#e8a33d', bass: '#8f6ee8', other: '#47b8a8', vocals: '#e05a8a', reverb: '#8f6ee8' };

export type StemsStage = 'runtime' | 'download' | StemsProgress['stage'];
export interface StemsJob { clipId: Id; name: string; stems: StemId[]; stage: StemsStage; frac: number }

interface StemsState {
  /** The clip whose dialog is open (`null` = closed; a running job then shows as a chip). */
  win: Id | null;
  job: StemsJob | null;
  /** Why the last job for `errorClip` failed (shown in its dialog). */
  error: string | null;
  errorClip: Id | null;
  models: StemModelStatus[];
  splitModel: string;
  dereverb: boolean;
  vocalOutputs: StemId[];
  /** The stems ticked in the dialog (kept between uses, like FL). */
  picked: StemId[];
}

const [st, setSt] = createStore<StemsState>({ win: null, job: null, error: null, errorClip: null, models: [], splitModel: 'htdemucs', dereverb: false, vocalOutputs: ['vocals'], picked: [...STEM_IDS] });
export const STEMS = st;

export const currentModel = () => st.models.find(m => m.id === (st.dereverb ? 'dereverb' : st.splitModel));
export const selectedOutputs = () => st.dereverb ? st.vocalOutputs : st.picked;

export function chooseModel(id: string) {
  if (st.job || !st.models.some(m => m.id === id)) return;
  setSt({ dereverb: id === 'dereverb', ...(id !== 'dereverb' ? { splitModel: id } : {}), error: null, errorClip: null });
}

let request = 0;
export function refreshStemModel() {
  const token = ++request;
  be().stemsModels().then(models => {
    if (token === request) setSt('models', models);
  }).catch(e => {
    if (token === request) setSt({ error: String(e), errorClip: st.win });
  });
}

export function openStems(clipId: Id) {
  setSt({ win: clipId, ...(st.errorClip !== clipId ? { error: null, errorClip: null } : {}) });
  if (!st.job) refreshStemModel();
}
/** Hides the dialog; a running job goes on (its chip brings the dialog back). */
export const closeStems = () => setSt('win', null);
export function toggleStem(s: StemId) {
  if (st.job) return;
  const p = selectedOutputs();
  const next = p.includes(s) ? p.filter(x => x !== s) : [...p, s];
  if (st.dereverb) setSt('vocalOutputs', next);
  else setSt('picked', next);
}
let cancelling = false;
export const cancelStems = () => { cancelling = true; void be().stemsCancel(); };

const sourceName = (clipId: Id) => {
  const c = S.project.clips.find(x => x.id === clipId);
  return S.project.sources.find(s => s.id === c?.ref)?.name ?? '';
};

/** Downloads the model when it is missing, then separates `clipId` into the ticked stems. */
export async function runStems(clipId: Id) {
  const model = currentModel();
  if (st.job || !model) return;
  const stems = model.stems.filter(s => selectedOutputs().includes(s));
  cancelling = false;
  if (!stems.length) return;
  const name = sourceName(clipId);
  const needModel = !model.installed;
  setSt({ job: { clipId, name, stems, stage: model.runtimeNeeded ? 'runtime' : needModel ? 'download' : 'prepare', frac: 0 }, error: null, errorClip: null });
  const offP = be().on('stems-progress', p => { if (st.job?.clipId === p.clipId) setSt('job', { stage: p.stage, frac: p.frac }); });
  const offM = be().on('model-progress', p => {
    if (p.id === model.id && (st.job?.stage === 'download' || st.job?.stage === 'runtime') && p.total > 0) {
      setSt('job', { stage: 'download', frac: p.done / p.total });
    }
  });
  const fail = (msg: string) => {
    setSt({ error: msg, errorClip: clipId, win: clipId });
    say(t('d.stems.say.fail', { err: msg }));
  };
  try {
    if (needModel) {
      let m;
      try { m = await be().stemsModelInstall(model.id); } catch (e) { fail(t('d.stems.err.download', { err: String((e as Error)?.message ?? e) })); return; }
      if ('cancelled' in m) { say(t('d.stems.say.cancelled')); return; }
      refreshStemModel();
      setSt('job', { stage: 'prepare', frac: 0 });
    }
    // the engine reads the clip as it is: edits made so far must have reached it
    endWheelGestures();
    await enqueue(async () => {});
    if (cancelling) { say(t('d.stems.say.cancelled')); return; }
    const r = await be().extractStems(clipId, stems, model.id);
    if ('cancelled' in r) { say(t('d.stems.say.cancelled')); return; }
    await enqueue(async () => {});
    await resync();
    setU('sel', r.clipIds);
    if (st.win === clipId) setSt('win', null);
    say(r.clipIds.length === 1 ? t('d.stems.say.done1', { name }) : t('d.stems.say.done', { n: r.clipIds.length, name }));
  } catch (e) {
    const msg = String((e as Error)?.message ?? e);
    if (msg.startsWith(ERR_NO_STEM_MODEL)) refreshStemModel();
    fail(msg.replace(ERR_NO_STEM_MODEL, '').trim());
    void resync();
  } finally {
    setSt('job', null);
    void offP.then(f => f());
    void offM.then(f => f());
  }
}

/** A length of audio: "0:12", "3:24". */
export function fmtSpan(s: number): string {
  const all = Math.max(0, Math.round(s)), m = Math.floor(all / 60);
  return `${m}:${String(all % 60).padStart(2, '0')}`;
}
/** A wait: "20 s", "2 min". */
export const fmtEta = (s: number) => (s < 60 ? Math.max(5, Math.round(s / 5) * 5) + ' s' : Math.round(s / 60) + ' min');
/** Measured on a 6-core desktop CPU: ~0.38 s per second of audio plus the model load; slower machines take longer. */
export const stemsEta = (audioS: number) => 2 + (audioS + 6) * 0.4;
