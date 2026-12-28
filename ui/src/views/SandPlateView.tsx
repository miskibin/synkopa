// The Resonator's sand plate: grains that jump with the channel's sound and settle into the figure
// of its modes. At rest it draws nothing and lets the frame loop sleep.
import { createMemo } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import type { Id } from '../api/types';
import { t } from '../lib/i18n';
import type { ModeBar } from '../lib/resonator';
import { SandPlate } from '../lib/sandPlate';
import { wakeFrames } from '../lib/wake';
import { tele } from '../state/telemetry';
import { motionOK } from '../ui/editMotion';
import { addFrameTask, fitCanvas, releaseCanvases } from '../ui/frameLoop';
import { dprOf } from '../ui/surfaces';
import { theme } from '../ui/theme';

/** Shortest time between two steps: a 144 Hz screen shakes the sand no faster than a 60 Hz one. */
const STEP_MS = 15;
/** Below this the plate is still. */
const STILL = 0.02;

export function SandPlateView(props: { bars: () => ModeBar[]; insert: () => Id }) {
  let cv!: HTMLCanvasElement;
  const plate = new SandPlate();
  const bars = createMemo(() => props.bars());
  let shown: ModeBar[] | null = null, epoch = -1, energy = 0, last = 0, ink = '';

  const draw = () => {
    const w = cv.clientWidth, h = cv.clientHeight;
    if (!w || !h) return;
    fitCanvas(cv, w, h);
    const g = cv.getContext('2d');
    if (!g) return;
    const W = cv.width, H = cv.height, s = Math.max(1, Math.round(dprOf(cv))), P = plate.pos;
    g.clearRect(0, 0, W, H);
    g.fillStyle = ink;
    g.globalAlpha = 0.85;
    for (let i = 0; i < P.length; i += 2) g.fillRect((P[i] * (W - s)) | 0, (P[i + 1] * (H - s)) | 0, s, s);
    g.globalAlpha = 1;
  };

  onMount(() => {
    const stop = addFrameTask(now => {
      const next = bars(), calm = !motionOK();
      const retheme = epoch !== theme.epoch, resized = cv.width !== Math.max(1, Math.round(cv.clientWidth * dprOf(cv)));
      if (retheme) { epoch = theme.epoch; ink = getComputedStyle(cv).color; }
      if (next !== shown) {
        const first = !shown;
        shown = next;
        plate.setModes(next);
        // opened, or motion turned off: the finished figure at once; else a turned knob taps the plate
        if (first || calm) { for (let i = 0; i < 160; i++) plate.step(0.7); draw(); }
        else energy = Math.max(energy, 0.45);
      }
      if (calm) energy = 0;
      else {
        const m = tele.frame.ins.get(props.insert());
        // square root: a quiet pad still moves the sand
        energy = Math.max(energy, Math.min(1, Math.sqrt(Math.max(m?.l ?? 0, m?.r ?? 0))));
      }
      if (energy > STILL) {
        wakeFrames();
        if (now - last < STEP_MS) return;
        last = now;
        plate.step(energy);
        energy *= 0.9;
        draw();
      } else if (retheme || resized) draw();
    });
    onCleanup(() => { stop(); releaseCanvases(cv); });
  });

  return (
    <div class="res-sand flcd" title={t('b.res.sandTip')}>
      <canvas ref={cv} role="img" aria-label={t('b.res.sandLabel')} />
    </div>
  );
}
