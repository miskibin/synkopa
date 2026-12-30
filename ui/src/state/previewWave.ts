// What the Browser is previewing, for the toolbar's status line (FL shows the clicked sample there):
// its name, length and waveform, keyed like `U.previewPath` (a file path, or `src:<id>` for a project
// source). The status line shows it while that preview plays, and the hint text otherwise.
import { createSignal } from '../lib/reactive';
import { be } from '../api/backend';
import type { PreviewWave } from '../api/types';
import { setU, U } from './ui';

export interface PreviewShown { key: string; name: string; secs: number; peaks: Float32Array }

const [wave, setWave] = createSignal<PreviewShown | null>(null);

/** Remember what preview `key` looks like; a late answer for an earlier preview is dropped. */
export function setPreviewWave(key: string, name: string, w: PreviewWave) {
  if (U.previewPath !== key) return;
  setWave({ key, name, secs: w.secs, peaks: Float32Array.from(w.peaks) });
}

/** The preview the status line shows now: the one that is playing, if its waveform is known. */
export function shownPreview(): PreviewShown | null {
  const w = wave();
  return w && U.previewing && U.previewPath === w.key ? w : null;
}

/** Stopped since the last preview began: one still decoding must not start sounding after that. */
let stopped = false;
/** Play a Browser preview: `start` asks the engine for it and answers with its waveform. */
export async function playPreview(key: string, name: string, start: () => Promise<PreviewWave>) {
  stopped = false;
  setU('previewPath', key);
  const w = await start();
  if (stopped) return void await be().previewStop(); // stopped (or dropped into the song) while the file was loading
  setPreviewWave(key, name, w);
}
/** Stop the preview that sounds, or is about to. */
export function stopPreviewSound() {
  if (!U.previewing && U.previewPath == null) return;
  stopped = true;
  if (U.previewPath != null) setU('previewPath', null);
  void be().previewStop().catch(e => console.warn(e));
}
