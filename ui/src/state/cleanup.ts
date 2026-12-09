// "Clean up recording" dialog state: whole-take analysis, repair settings, A/B preview,
// optional DeepFilterNet3 download for speech, and single-undo apply.
import { createStore } from '../lib/reactive';
import { be } from '../api/backend';
import type { CleanupAnalysis, CleanupKind, CleanupModelStatus, CleanupProgress, CleanupSettings, Id } from '../api/types';
import { t } from '../lib/i18n';
import { endWheelGestures, enqueue, resync } from './edit';
import { S } from './store';
import { say } from './ui';

export type CleanupStage = 'analyze' | 'download' | CleanupProgress['stage'];

interface CleanupState {
  win: Id | null;
  analyzing: boolean;
  analysis: CleanupAnalysis | null;
  settings: CleanupSettings;
  model: CleanupModelStatus | null;
  busy: 'download' | 'preview' | 'apply' | null;
  stage: CleanupStage | null;
  frac: number;
  playing: 'original' | 'cleaned' | null;
  error: string | null;
}

const DEFAULT_SETTINGS: CleanupSettings = { amount: 0.5, declick: true, dehum: true, denoise: true, kind: null };

const [st, setSt] = createStore<CleanupState>({
  win: null,
  analyzing: false,
  analysis: null,
  settings: { ...DEFAULT_SETTINGS },
  model: null,
  busy: null,
  stage: null,
  frac: 0,
  playing: null,
  error: null,
});

export const CLEANUP = st;

let analyzeSeq = 0;

export function refreshCleanupModel() {
  be().cleanupModelStatus().then(m => setSt('model', m)).catch(() => {});
}

export function openCleanup(clipId: Id) {
  const seq = ++analyzeSeq;
  setSt({
    win: clipId,
    analyzing: true,
    analysis: null,
    settings: { ...DEFAULT_SETTINGS },
    busy: null,
    stage: 'analyze',
    frac: 0,
    playing: null,
    error: null,
  });
  refreshCleanupModel();
  be().cleanupAnalyze(clipId).then(a => {
    if (seq !== analyzeSeq || st.win !== clipId) return;
    setSt({ analyzing: false, analysis: a, settings: { ...a.suggested }, stage: null, frac: 0 });
  }).catch(e => {
    if (seq !== analyzeSeq || st.win !== clipId) return;
    setSt({ analyzing: false, stage: null, error: String((e as Error)?.message ?? e) });
  });
}

export function stopCleanupPreview() {
  if (st.playing) {
    setSt('playing', null);
    void be().previewStop();
  }
}

export function closeCleanup() {
  analyzeSeq++;
  stopCleanupPreview();
  if (st.busy) void be().cleanupCancel();
  setSt({ win: null, analyzing: false, busy: null, stage: null, frac: 0, playing: null, error: null });
}

export function setCleanupSetting<K extends keyof CleanupSettings>(key: K, val: CleanupSettings[K]) {
  setSt('settings', key, val);
  setSt('error', null);
}

export function effectiveCleanupKind(): CleanupKind {
  return st.settings.kind ?? st.analysis?.kind ?? 'music';
}

export function needsSpeechModel(): boolean {
  return st.settings.denoise && st.settings.amount > 0 && effectiveCleanupKind() === 'speech' && st.model != null && !st.model.installed;
}

async function ensureSpeechModel(): Promise<boolean> {
  if (!needsSpeechModel()) return true;
  setSt({ busy: 'download', stage: 'download', frac: 0, error: null });
  const offM = be().on('model-progress', p => {
    if (p.id === 'deepfilternet3' && st.busy === 'download' && p.total > 0) setSt('frac', p.done / p.total);
  });
  try {
    const m = await be().cleanupModelInstall();
    if ('cancelled' in m) {
      say(t('d.clean.say.cancelled'));
      return false;
    }
    setSt('model', m);
    return true;
  } catch (e) {
    setSt('error', t('d.clean.err.download', { err: String((e as Error)?.message ?? e) }));
    return false;
  } finally {
    void offM.then(f => f());
  }
}

export async function previewCleanup(which: 'original' | 'cleaned') {
  const clipId = st.win;
  if (clipId == null || st.analyzing || st.busy) return;
  if (st.playing === which) {
    stopCleanupPreview();
    return;
  }
  setSt('error', null);
  if (which === 'original') {
    try {
      await be().cleanupPreview(clipId, { ...st.settings }, 'original');
      if (st.win === clipId) setSt('playing', 'original');
    } catch (e) {
      setSt('error', String((e as Error)?.message ?? e));
    }
    return;
  }
  if (!(await ensureSpeechModel())) {
    setSt({ busy: null, stage: null, frac: 0 });
    return;
  }
  setSt({ busy: 'preview', stage: 'declick', frac: 0 });
  const offP = be().on('cleanup-progress', p => {
    if (p.clipId === clipId && st.busy === 'preview') setSt({ stage: p.stage, frac: p.frac });
  });
  try {
    const r = await be().cleanupPreview(clipId, { ...st.settings }, 'cleaned');
    if (st.win === clipId && !r.cancelled) setSt('playing', 'cleaned');
  } catch (e) {
    setSt('error', String((e as Error)?.message ?? e));
  } finally {
    setSt({ busy: null, stage: null, frac: 0 });
    void offP.then(f => f());
  }
}

export async function applyCleanup() {
  const clipId = st.win;
  if (clipId == null || st.analyzing || st.busy) return;
  stopCleanupPreview();
  setSt('error', null);
  if (!(await ensureSpeechModel())) {
    setSt({ busy: null, stage: null, frac: 0 });
    return;
  }
  setSt({ busy: 'apply', stage: 'declick', frac: 0 });
  const offP = be().on('cleanup-progress', p => {
    if (p.clipId === clipId && st.busy === 'apply') setSt({ stage: p.stage, frac: p.frac });
  });
  try {
    endWheelGestures();
    await enqueue(async () => {});
    const r = await be().cleanupApply(clipId, { ...st.settings });
    if ('cancelled' in r) {
      say(t('d.clean.say.cancelled'));
      return;
    }
    await enqueue(async () => {});
    await resync();
    const c = S.project.clips.find(x => x.id === clipId);
    const name = S.project.sources.find(s => s.id === c?.ref)?.name ?? '';
    if (st.win === clipId) setSt({ win: null, analysis: null, playing: null });
    say(t('d.clean.say.done', { name }));
  } catch (e) {
    const msg = String((e as Error)?.message ?? e);
    setSt('error', msg);
    say(t('d.clean.say.fail', { err: msg }));
    void resync();
  } finally {
    setSt({ busy: null, stage: null, frac: 0 });
    void offP.then(f => f());
  }
}

export const cancelCleanup = () => { void be().cleanupCancel(); };
