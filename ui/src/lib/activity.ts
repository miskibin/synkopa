// v1 codes are persisted on desktop. Append only. Never record command arguments,
// shortcut keys, event targets, labels, exception text or project data here.
const names = [
  'Play song', 'Stop', 'Pause', 'Play pattern', 'Stop pattern', 'Record', 'Open project', 'Save project',
  'Open plugin editor', 'Audio settings', 'Audio warning', 'Close requested', 'Close cancelled',
  'UI error', 'Delayed input', 'Undo', 'Redo', 'Import audio', 'Export audio', 'Scan plugins', 'Input to frame',
] as const;
type Action = typeof names[number];
const PENDING = -1, FAILED = -2, CANCELLED = -3, INSTANT = -4;
type Entry = { action: Action; at: number; result: number };
export interface Activity {
  /** Code, milliseconds before snapshot, duration or status. */
  events: [number, number, number][];
  audio: [number, number, number, number, number, number] | null;
  state: [number, number, number, number, number];
}
export interface ReportContext {
  runtime: string;
  previous: { runtime: string; saved: number; activity: Activity } | null;
}

export class Journal {
  private entries: Entry[] = [];
  private changed?: () => void;

  private add(action: Action, result: number) {
    const entry = { action, at: performance.now(), result };
    if (this.entries.length >= 24) this.entries.shift();
    this.entries.push(entry);
    this.changed?.();
    return entry;
  }

  note(action: Action) { this.add(action, INSTANT); }

  // Only low-frequency user commands. No subscriptions to meters, drags or edits.
  async track<T>(action: Action, run: () => Promise<T>): Promise<T> {
    const entry = this.add(action, PENDING);
    try {
      const value = await run();
      entry.result = (value as { cancelled?: boolean } | null)?.cancelled ? CANCELLED : Math.round(performance.now() - entry.at);
      return value;
    } catch (e) {
      entry.result = FAILED;
      throw e;
    } finally { this.changed?.(); }
  }

  delayed(stamp: number, action: 'Delayed input' | 'Input to frame' = 'Delayed input') {
    const now = performance.now(), delay = now - stamp;
    if (!(stamp > 0 && delay >= 250 && delay < 60_000)) return;
    // A burst released from the input queue should not erase the preceding commands.
    const last = this.entries.at(-1);
    if (last?.action === action && now - last.at < 1000) last.result = Math.max(last.result, Math.round(delay));
    else this.add(action, Math.round(delay));
  }

  events(): Activity['events'] {
    const now = performance.now();
    return this.entries.filter(e => now - e.at <= 60_000).map(e => [names.indexOf(e.action), Math.round(now - e.at), e.result]);
  }

  /** One trailing save per burst, at most one in flight. A dead backend cannot queue writes.
   * If idle there is no timer, polling or traffic. Never wait for storage on a command. */
  checkpoint(write: () => Promise<void>) {
    let busy = false, dirty = false, last = -Infinity;
    const schedule = () => {
      dirty = true;
      if (busy) return;
      busy = true;
      setTimeout(async () => {
        dirty = false;
        last = performance.now();
        try { await write(); } catch { /* the in-memory report still works */ }
        busy = false;
        if (dirty) schedule();
      }, Math.max(100, 5000 - (performance.now() - last)));
    };
    this.changed = schedule;
    schedule(); // baseline even if the first action hangs
  }
}

export const journal = new Journal();

export function watchDelay(w: Window) {
  let visibleSince = w.performance.now();
  w.document.addEventListener('visibilitychange', () => { visibleSince = w.performance.now(); });
  let waiting = false;
  const input = (e: KeyboardEvent | PointerEvent) => {
    if (!e.isTrusted || w.document.hidden || e.timeStamp < visibleSince || ('repeat' in e && e.repeat)) return;
    journal.delayed(e.timeStamp);
    // One callback on an already-waking frame. No idle polling or pointermove handler.
    if (waiting || e.type !== 'pointerdown') return;
    waiting = true;
    const start = w.performance.now();
    w.requestAnimationFrame(() => {
      waiting = false;
      if (!w.document.hidden && start >= visibleSince) journal.delayed(start, 'Input to frame');
    });
  };
  w.addEventListener('pointerdown', input, true);
  w.addEventListener('keydown', input, true);
}

export function activityText(a: Activity) {
  const [mode, armed, edits, gesture, age] = a.state;
  const lines = [
    '### Activity at snapshot',
    '- UI: ' + (['stopped', 'song', 'pattern'][mode] ?? '?') + (armed ? ', record armed' : '') +
      (gesture ? ', editing' : '') + ', queued edits: ' + edits + ', last meter update: ' + (age ? age - 1 + ' ms ago' : 'none'),
  ];
  if (a.audio) {
    const [running, rate, buffer, drops, restarts, recording] = a.audio;
    lines.push('- Audio: ' + (running ? 'running' : 'stopped') + (recording ? ', recording' : '') + ', ' + rate + ' Hz, ' + buffer +
      ' samples, dropouts: ' + drops + ', device restarts: ' + restarts);
  }
  if (a.events.length) lines.push('- Recent actions (up to 60 s before snapshot, duration includes dialogs):');
  for (const [code, ago, result] of a.events) {
    if (!names[code]) continue;
    const status = result === INSTANT ? '' : result === PENDING ? ' (pending)' : result === FAILED ? ' (failed)' :
      result === CANCELLED ? ' (cancelled)' : ' (' + result + ' ms)';
    lines.push('  - −' + (ago / 1000).toFixed(1) + ' s · ' + names[code] + status);
  }
  return lines.join('\n');
}
