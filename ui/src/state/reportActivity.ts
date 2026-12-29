import { untrack } from 'solid-js';
import type { Backend } from '../api/backend';
import { journal, type Activity } from '../lib/activity';
import { listenAll, onSurfaceRemoved } from '../ui/surfaces';
import { audioStatus } from './audioWatch';
import { inGesture, waitingEdits } from './edit';
import { S } from './store';
import { tele, teleClock } from './telemetry';
import { U } from './ui';

/** Constant-size reads, only on an explicit report or a coalesced desktop checkpoint. */
export function snapshot(): Activity {
  return untrack(() => {
    const a = audioStatus();
    return {
      events: journal.events(),
      audio: a ? [+a.running, a.actualRate, a.actualBuffer, tele.frame.underruns, a.restarts, +tele.frame.recording] : null,
      state: [U.playing ? 1 : U.patPlaying ? 2 : 0, +S.transport.rec, waitingEdits(), +inGesture(),
        teleClock.frames ? 1 + Math.round(performance.now() - teleClock.lastAt) : 0],
    };
  });
}

// Each window has its own time origin and frame queue. Only durations cross into the shared journal.
function watchDelay() {
  const clocks = new WeakMap<Window, { visibleSince: number; waiting: boolean }>();
  clocks.set(window, { visibleSince: performance.now(), waiting: false });
  listenAll('visibilitychange', e => {
    const w = e.currentTarget as Window;
    clocks.set(w, { visibleSince: w.performance.now(), waiting: false });
  }, true);
  onSurfaceRemoved(w => clocks.delete(w));

  const input = (e: KeyboardEvent | PointerEvent) => {
    const w = e.currentTarget as Window;
    if (!e.isTrusted || w.document.hidden || !(e.timeStamp > 0) || ('repeat' in e && e.repeat)) return;
    let clock = clocks.get(w);
    if (!clock) {
      clock = { visibleSince: 0, waiting: false };
      clocks.set(w, clock);
    }
    if (e.timeStamp < clock.visibleSince) return;
    journal.delayed(w.performance.now() - e.timeStamp);
    // One callback per active window. No idle polling or pointermove handler.
    if (clock.waiting || e.type !== 'pointerdown') return;
    clock.waiting = true;
    const start = w.performance.now();
    w.requestAnimationFrame(() => {
      // Hiding, closing or reattaching a panel invalidates its outstanding measurement.
      if (clocks.get(w) !== clock) return;
      clock.waiting = false;
      if (!w.document.hidden) journal.delayed(w.performance.now() - start, 'Input to frame');
    });
  };
  listenAll('pointerdown', input, true);
  listenAll('keydown', input, true);
}

export function startReportActivity(backend: Backend) {
  watchDelay();
  const write = backend.reportCheckpoint;
  if (write) journal.checkpoint(() => write(snapshot()));
}
