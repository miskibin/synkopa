// Chords of an audio clip (the tempo and key dialog's Chords section): the model's install state and its one
// download, the detail the musician picked (kept between uses), song sections (opt-in: the all-in-one model and,
// for audio not separated yet, the stem model) and "Send to piano roll".
import { createStore } from '../lib/reactive';
import { be } from '../api/backend';
import type { ChordAuditionMix, ChordDetail, ChordModelStatus, ChordsToPatternArgs, StemModelStatus, StructureModelStatus, StructureProgressStage } from '../api/types';
import { t } from '../lib/i18n';
import { endWheelGestures, enqueue, resync } from './edit';
import { openRoll, setCurPattern } from './pattern';
import { say, setU } from './ui';

interface ChordsState {
  model: ChordModelStatus | null;
  /** 0..1 while the model downloads. */
  download: number | null;
  /** Why the download failed. */
  error: string | null;
  detail: ChordDetail;
  /** Song sections are wanted (kept between uses). */
  sections: boolean;
  structModel: StructureModelStatus | null;
  stemModel: StemModelStatus | null;
  /** The sections' models downloading: which one and 0..1 of it. */
  structDownload: { model: 'allin1' | 'htdemucs'; frac: number } | null;
  structError: string | null;
  /** What a played loop lets you hear: the song, its chords on the instrument, or both (kept between uses). */
  auditionMix: ChordAuditionMix;
}

const [st, setSt] = createStore<ChordsState>({
  model: null, download: null, error: null, detail: 'full', sections: false, structModel: null, stemModel: null, structDownload: null, structError: null, auditionMix: 'both',
});
export const CHORDS = st;
export const setChordDetail = (d: ChordDetail) => setSt('detail', d);
export const setSections = (on: boolean) => setSt('sections', on);
export const setAuditionMix = (m: ChordAuditionMix) => setSt('auditionMix', m);

export function refreshStructureModels() {
  be().structureModelStatus().then(m => setSt('structModel', m)).catch(() => {});
  be().stemsModelStatus().then(m => setSt('stemModel', m)).catch(() => {});
}

/** The sections' models (all-in-one, then the stem model when `withStems`), each once. Resolves true when they are
 *  installed; false when one failed (`structError` says why) or was cancelled. */
export async function installStructureModels(withStems: boolean): Promise<boolean> {
  if (st.structDownload) return false;
  setSt({ structError: null });
  const off = be().on('model-progress', p => {
    const d = st.structDownload;
    if (d && p.id === d.model && p.total > 0) setSt('structDownload', { model: d.model, frac: p.done / p.total });
  });
  try {
    if (!st.structModel?.installed) {
      setSt('structDownload', { model: 'allin1', frac: 0 });
      setSt('structModel', await be().structureModelInstall());
    }
    if (withStems && !st.stemModel?.installed) {
      setSt('structDownload', { model: 'htdemucs', frac: 0 });
      const m = await be().stemsModelInstall();
      if ('cancelled' in m) return false;
      setSt('stemModel', m);
    }
    return true;
  } catch (e) {
    const msg = String((e as Error)?.message ?? e);
    if (msg !== 'cancelled') setSt('structError', msg);
    return false;
  } finally {
    setSt('structDownload', null);
    void off.then(f => f());
  }
}

/** Stops the sections' model download. */
export function cancelStructureDownload() {
  const d = st.structDownload;
  if (!d) return;
  void (d.model === 'allin1' ? be().structureCancel() : be().stemsCancel());
}

/** What a sections analysis is doing, as the musician reads it (the stage names of `structure-progress`). */
export const STRUCT_STAGES: Record<StructureProgressStage, 'd.chords.sec.stage.prepare' | 'd.chords.sec.stage.separate' | 'd.chords.sec.stage.listen'> = {
  chords: 'd.chords.sec.stage.prepare', prepare: 'd.chords.sec.stage.prepare', separate: 'd.chords.sec.stage.separate',
  spectrogram: 'd.chords.sec.stage.listen', infer: 'd.chords.sec.stage.listen', decode: 'd.chords.sec.stage.listen', complete: 'd.chords.sec.stage.listen',
};

export function refreshChordModel() {
  be().chordsModelStatus().then(m => setSt('model', m)).catch(() => {});
}

/** Downloads the model (once; a second call while it runs does nothing). Resolves true when it is installed. */
export async function installChordModel(): Promise<boolean> {
  if (st.download != null) return false;
  setSt({ download: 0, error: null });
  const off = be().on('model-progress', p => { if (p.id === 'chordmini' && p.total > 0) setSt('download', p.done / p.total); });
  try {
    setSt('model', await be().chordsModelInstall());
    return true;
  } catch (e) {
    setSt('error', String((e as Error)?.message ?? e));
    return false;
  } finally {
    setSt('download', null);
    void off.then(f => f());
  }
}

/**
 * "Send to piano roll": the chords between `from..to`, or loop `loop` of the analysis, as a new pattern (on
 * `channel`, else a new piano), shown in the Piano roll. One undo step. Resolves false (with the reason said) when
 * nothing was written.
 */
export async function sendChordsToRoll(a: ChordsToPatternArgs): Promise<boolean> {
  endWheelGestures();
  try {
    const r = await enqueue(() => be().chordsToPattern(a));
    await resync();
    setCurPattern(r.patternId, true);
    setU('musicWin', null);
    openRoll(r.channelId);
    say(a.loop != null
      ? t(r.newChannel ? 'd.chords.say.loopNew' : 'd.chords.say.loop', { n: r.chords })
      : t(r.newChannel ? 'd.chords.say.doneNew' : 'd.chords.say.done', { n: r.chords }));
    return true;
  } catch (e) {
    say(t('d.chords.say.fail', { err: String((e as Error)?.message ?? e) }));
    void resync();
    return false;
  }
}
