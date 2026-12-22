// The incoming-MIDI monitor: the last messages the keyboard and control ports sent. Polled
// (about ten times a second) only while something shows it — the mappings dialog or an armed
// learn — so a spinning knob costs the app nothing the rest of the time.
import { be } from '../api/backend';
import type { MidiMonitorEntry } from '../api/types';
import { createSignal } from '../lib/reactive';

/** How many lines the monitor keeps. */
export const MONITOR_LINES = 6;
export const MONITOR_POLL_MS = 100;

const [entries, setEntries] = createSignal<MidiMonitorEntry[]>([]);
export { entries as monitorEntries };
/** The newest entry, or null (the learn banner shows it). */
export const lastMonitorEntry = () => entries().at(-1) ?? null;

let users = 0;
let since = 0;
let timer: ReturnType<typeof setInterval> | null = null;
let inFlight = false;
/** False until the current position is known: no backlog is shown. */
let primed = false;

async function poll() {
  if (inFlight || !primed) return;
  inFlight = true;
  try {
    const r = await be().midiMonitor(since);
    if (users && r.entries.length) setEntries([...entries(), ...r.entries].slice(-MONITOR_LINES));
    since = Math.max(since, r.seq);
  } catch { /* a monitor that cannot be read shows nothing new */ }
  finally { inFlight = false; }
}

/** Starts showing the monitor; the returned function stops this user's share. The first user
 *  starts from what arrives NOW (older traffic is not news), the last one stops the polling. */
export function watchMidiMonitor(): () => void {
  if (users++ === 0) {
    setEntries([]);
    primed = false;
    // skip the backlog: only messages after this moment are shown
    void be().midiMonitor(Number.MAX_SAFE_INTEGER).then(r => { since = r.seq; primed = true; }, () => { primed = true; });
    timer = setInterval(() => void poll(), MONITOR_POLL_MS);
  }
  let done = false;
  return () => {
    if (done) return;
    done = true;
    if (--users === 0 && timer) { clearInterval(timer); timer = null; }
  };
}
