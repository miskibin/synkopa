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

/** The preview asked for and not answered yet; `dead` once it was stopped or another took its place. */
let latest: { dead: boolean } | null = null;
/** The load the engine is busy with. It starts the sound itself once the file is decoded, so the next
 *  preview waits for it: an earlier, slower file could otherwise replace the one picked after it. */
let inFlight: Promise<void> | null = null;

/** Whether a preview is still loading: not heard yet, but Stop is for it. */
export const previewLoading = () => latest !== null;

function drop() { if (latest) latest.dead = true; latest = null; }

/** Play a Browser preview: `start` asks the engine for it and answers with its waveform. */
export async function playPreview(key: string, name: string, start: () => Promise<PreviewWave>): Promise<void> {
  drop();
  const me = latest = { dead: false };
  setU('previewPath', key);
  while (inFlight) await inFlight;
  if (me.dead) return;
  const run = (async () => {
    try {
      const w = await start();
      if (me.dead) await be().previewStop(); // stopped, or another was picked, while the file was loading
      else setPreviewWave(key, name, w);
    } catch (e) {
      if (!me.dead) throw e;
    } finally {
      if (latest === me) latest = null;
    }
  })();
  const done = () => { inFlight = null; };
  inFlight = run.then(done, done);
  return run;
}
/** Stop the preview that sounds, or is about to. */
export function stopPreviewSound() {
  if (!U.previewing && U.previewPath == null) return;
  drop();
  if (U.previewPath != null) setU('previewPath', null);
  void be().previewStop().catch(e => console.warn(e));
}
