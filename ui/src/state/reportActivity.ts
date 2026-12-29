import { untrack } from 'solid-js';
import type { Backend } from '../api/backend';
import { journal, watchDelay, type Activity } from '../lib/activity';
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

export function startReportActivity(backend: Backend) {
  watchDelay(window);
  const write = backend.reportCheckpoint;
  if (write) journal.checkpoint(() => write(snapshot()));
}
