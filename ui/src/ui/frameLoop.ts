// The one requestAnimationFrame loop. Everything that animates (playhead, clock, meters,
// effect visualisations) registers a task here and writes straight to canvas/DOM.
//
// It rests while nothing moves. A page that asks for every frame has already used up the current
// one when a click comes, so the browser answers the click a frame later (10 ms at 60 Hz in the
// median). Input, a write to the stores and sound wake it, and a task that is still moving something
// calls `wakeFrames`. While it rests, the tasks run on a slow timer that asks for no frame: a
// change nobody announced shows up to IDLE_MS late instead of never.
import { onNotesFirst, onWake, wakeFrames } from '../lib/wake';
import { theme } from './theme';
import { dprOf, frameHost, listenAll, onSurfaceRemoved } from './surfaces';

export type FrameTask = (now: number) => void;

const tasks = new Set<FrameTask>();
let pendingHost: Window | null = null;
let pendingId = 0;

/** How long one wake keeps the loop running. */
export const AWAKE_MS = 120;
/** How often the tasks run while the loop rests. */
export const IDLE_MS = 100;
/** How long the picture waits for the other keys of a chord (`notesFirst`): a frame or two, too short to see. */
export const CHORD_MS = 30;
/** What to draw once the chord is in; null while nothing is held back. */
let held: Set<() => void> | null = null;
/** A chord was held back and its frame has not run yet: the next one does not put it off again. */
let owed = false;
let awakeUntil = 0;
let restTimer: ReturnType<typeof setTimeout> | null = null;

onWake(() => {
  awakeUntil = performance.now() + AWAKE_MS;
  if (restTimer == null) return; // running already, or a task called: the frame's end decides
  clearTimeout(restTimer); restTimer = null;
  lastStart = 0;
  schedule();
});

// Counted from the first key, not the last, and one frame runs between two waits: under a fast player
// the picture still moves.
onNotesFirst(draw => {
  if (held) { held.add(draw); return; }
  // behind a minimised window timers come once a second: an editor in its own window would freeze that long
  if (owed || document.hidden) { draw(); return; }
  held = new Set([draw]);
  setTimeout(() => {
    const draws = held!;
    held = null;
    if (typeof document === 'undefined') return; // the page is gone (a test's window closed under the timer)
    for (const d of draws) { try { d(); } catch (e) { console.error(e); } }
    owed = started;
    wakeFrames();
    if (started && !pendingHost) schedule(); // the frame it turned away
  }, CHORD_MS);
});

/** After a run of the tasks: the next frame, or a rest. A hidden window waits for its frame. */
function next() {
  if (performance.now() < awakeUntil || (document.hidden && !frameHost())) schedule();
  else restTimer = setTimeout(() => {
    restTimer = null;
    if (typeof document === 'undefined') return; // the page is gone (a test's window closed under the timer)
    if (held) return;
    lastStart = 0; runTasks(); next();
  }, IDLE_MS);
}

// Work time per frame, for the performance check (window.__wavePerf).
const N = 600;
const work = new Float32Array(N);
const gaps = new Float32Array(N);
let wi = 0, wn = 0, lastStart = 0;

function schedule(host = frameHost() ?? window) {
  if (held) { pendingHost = null; return; } // asked for again when the chord is in
  pendingHost = host;
  pendingId = host === window ? requestAnimationFrame(frame) : host.requestAnimationFrame(frame);
}

function moveFrame() {
  const host = frameHost() ?? window;
  if (!pendingHost || pendingHost === host) return;
  try {
    if (pendingHost === window) cancelAnimationFrame(pendingId);
    else pendingHost.cancelAnimationFrame(pendingId);
  } catch { /* the popup already closed */ }
  schedule(host);
}

listenAll('visibilitychange', moveFrame);
for (const t of ['pointerdown', 'pointermove', 'pointerup', 'wheel', 'keydown', 'keyup', 'scroll', 'resize', 'dragover', 'drop', 'visibilitychange'] as const) listenAll(t, wakeFrames, true);
onSurfaceRemoved(moveFrame);

function frame() {
  pendingHost = null;
  if (held) return;
  runTasks();
  next();
}

function runTasks() {
  // Tasks get performance.now(), not the rAF timestamp: telemetry arrival times are taken with
  // performance.now() too, and some webviews (WebKitGTK) use a different base for rAF stamps.
  const t0 = performance.now();
  owed = false;
  for (const t of tasks) {
    try { t(t0); } catch (e) { console.error(e); }
  }
  const t1 = performance.now();
  work[wi] = t1 - t0;
  gaps[wi] = lastStart ? t0 - lastStart : 16.7;
  lastStart = t0;
  wi = (wi + 1) % N; wn = Math.min(N, wn + 1);
}

let started = false;
export function addFrameTask(t: FrameTask): () => void {
  tasks.add(t);
  if (!started) { started = true; schedule(); }
  wakeFrames();
  return () => { tasks.delete(t); };
}

// Summarize only when requested. Idle and hidden gaps are not evidence of a freeze.
export function frameWork() {
  const { p95, max } = stats(work);
  return wn ? 'UI frame tasks (' + wn + ' samples): p95 ' + p95.toFixed(1) + ' ms, max ' + max.toFixed(1) + ' ms' : '';
}

function stats(a: Float32Array) {
  const v = Array.from(a.subarray(0, wn)).sort((x, y) => x - y);
  if (!v.length) return { avg: 0, p95: 0, max: 0 };
  return { avg: v.reduce((s, x) => s + x, 0) / v.length, p95: v[Math.floor(v.length * 0.95)], max: v[v.length - 1] };
}

(window as unknown as { __wavePerf: unknown }).__wavePerf = {
  reset() { wi = 0; wn = 0; lastStart = 0; },
  get work() { return stats(work); },
  get gaps() { return stats(gaps); },
  get frames() { return wn; },
};

/** Size a canvas backing store to its CSS box × devicePixelRatio. Returns true if it changed. */
export function fitCanvas(cv: HTMLCanvasElement, W: number, H: number): boolean {
  const dpr = dprOf(cv);
  const w = Math.max(1, Math.round(W * dpr)), h = Math.max(1, Math.round(H * dpr));
  if (cv.width === w && cv.height === h) return false;
  cv.width = w; cv.height = h;
  return true;
}

/**
 * Gives the pixels of canvases back at once. A canvas taken off the page keeps them until the
 * garbage collector runs, and WebKit does not count them as a reason to: a closed Piano roll held
 * 40–80 MB for minutes. The next `fitCanvas` or `Layer.get` makes them again.
 */
export function releaseCanvases(...cvs: (HTMLCanvasElement | Layer | null | undefined)[]) {
  for (const c of cvs) {
    if (!c) continue;
    if (c instanceof Layer) c.release();
    else if (c.width || c.height) c.width = c.height = 0;
  }
}

/** Bumped when web fonts finish loading, so canvases drawn with fallback glyphs redraw. */
export const fonts = { epoch: 0 };
if (typeof document !== 'undefined' && document.fonts) {
  document.fonts.ready.then(() => { fonts.epoch++; });
  document.fonts.addEventListener('loadingdone', () => { fonts.epoch++; });
}

/** Offscreen layer cache: re-rendered only when `key` changes. */
export class Layer {
  cv: HTMLCanvasElement | OffscreenCanvas | null = null;
  key = '';
  get(W: number, H: number, key: string, draw: (g: CanvasRenderingContext2D, W: number, H: number) => void, dpr = window.devicePixelRatio || 1) {
    const fullKey = key + '|' + W + 'x' + H + '@' + dpr + '#' + fonts.epoch + 't' + theme.epoch;
    if (this.cv && this.key === fullKey) return this.cv;
    if (!this.cv) this.cv = document.createElement('canvas');
    const cv = this.cv as HTMLCanvasElement;
    const w = Math.max(1, Math.round(W * dpr)), h = Math.max(1, Math.round(H * dpr));
    if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
    const g = cv.getContext('2d')!;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, w, h);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    draw(g, W, H);
    this.key = fullKey;
    return cv;
  }
  release() { if (this.cv) this.cv.width = this.cv.height = 0; this.key = ''; }
}
