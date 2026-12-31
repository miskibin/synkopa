// Telemetry stream → plain mutable objects read by the frame loop (no per-frame Solid churn).
// Only edges (play/stop, preview on/off) are written into the reactive UI store.
import { be } from '../api/backend';
import { createSignal } from '../lib/reactive';
import { TelemetryDecoder, type FxFrame, type RecFrame, type PatRecF, type RecNoteF } from '../api/telemetry';
import { noteMasterPeak } from './masterClip';
import { noteUnderruns } from './underruns';
import { noteCollisions } from './mixAssist';
import { setU, U } from './ui';
import { wakeFrames } from '../lib/wake';

/** A frame can be older than the last play/stop/pattern command the UI sent (it was produced
 *  before the audio thread took the command): for this long after one, frames do not overwrite
 *  the play state the command set, so a quick PAT/SONG switch never flips back. */
const SETTLE_MS = 250;
let cmdAt = -Infinity;
/** Call when sending a command that changes what plays (song play/stop, pattern loop on/off). */
export function markPlayCmd() { cmdAt = performance.now(); }

export const tele = new TelemetryDecoder();
/** Does this frame show something that moves: playback, a take, or sound on any insert or the input? */
export function frameMoves(f: typeof tele.frame): boolean {
  if (f.playing || f.previewing || f.recording || f.patBeat >= 0 || f.rec || f.patRec || f.pianos.size || f.choirs.size || f.guitars.size || f.flutes.size || f.inLevel > SILENT) return true;
  for (const m of f.ins.values()) if (m.l > SILENT || m.r > SILENT) return true;
  return false;
}
/** Where the meters read zero. */
const SILENT = 1e-5;

/** Bumped on every decoded frame. */
export const teleClock = { frames: 0, lastAt: 0 };

export interface RecWave { clipStart: number; seconds: number; peaks: Float32Array; nPeaks: number }
const HISTORY = 31;
export { recLayout };
// Only pass boundaries affect layout. Peak updates stay off the reactive path.
const [recLayout, setRecLayout] = createSignal<{ track: number; start: number; numbers: number[] } | null>(null);

/** Peaks of the take being recorded, accumulated from the per-frame deltas. */
export const recState = {
  active: false, track: 0, clipStart: 0, seconds: 0,
  peaks: new Float32Array(4096), nPeaks: 0, version: 0,
  /** Loop recording: passes started so far (0 = first pass); each pass becomes a take. */
  pass: 0, history: [] as RecWave[],
};

/**
 * The notes of the pattern recording that runs (the Piano roll draws them as they are played):
 * the finished ones by their index in the take, the held ones as long as they have been held.
 * `version` moves whenever something to draw changed.
 */
export const patRecState = {
  active: false, pattern: -1, serial: -1,
  notes: [] as (RecNoteF | undefined)[], held: [] as RecNoteF[], version: 0,
};
/** How many steps the running pattern recording reaches (whole 4/4 bars over its notes and the
 *  playhead; 0 = none): the Piano roll lets its view scroll that far while the pattern extends. */
const [patRecSteps, setPatRecSteps] = createSignal(0);
export { patRecSteps };

/** Takes a frame's pattern-recording notes in (exported for tests). */
export function notePatRec(r: PatRecF | null, patBeat: number) {
  const st = patRecState;
  if (!r) {
    if (st.active) { st.active = false; st.pattern = -1; st.notes = []; st.held = []; st.version++; setPatRecSteps(0); }
    return;
  }
  if (!st.active || r.serial !== st.serial || r.pattern !== st.pattern) {
    st.active = true; st.serial = r.serial; st.pattern = r.pattern; st.notes = []; st.held = []; st.version++;
  }
  r.done.forEach((n, i) => { st.notes[r.offset + i] = n; });
  if (r.done.length || r.held.length || st.held.length) st.version++;
  st.held = r.held;
  let end = Math.max(0, patBeat) * 4;
  for (const n of st.notes) if (n) end = Math.max(end, n.step + n.len);
  for (const n of st.held) end = Math.max(end, n.step + n.len);
  const steps = Math.ceil((end + 1e-6) / 16) * 16;
  if (steps !== patRecSteps()) setPatRecSteps(steps);
}

/** Per-effect frame listeners: called for every decoded analysis frame (bursts included), not once per animation frame. */
const fxListeners = new Map<number, Set<(a: FxFrame, at: number) => void>>();
export function onFxFrame(id: number, cb: (a: FxFrame, at: number) => void): () => void {
  let s = fxListeners.get(id); if (!s) fxListeners.set(id, s = new Set());
  s.add(cb);
  return () => { s!.delete(cb); };
}

function onFrame() {
  const f = tele.frame;
  teleClock.frames++; teleClock.lastAt = performance.now();
  if (frameMoves(f)) wakeFrames();
  for (const id of f.fxIds) {
    const ls = fxListeners.get(id), a = tele.fx.get(id);
    if (ls && a) for (const cb of ls) { try { cb(a, teleClock.lastAt); } catch (e) { console.error(e); } }
  }
  const master = f.ins.get(0);
  if (master) noteMasterPeak(master.l, master.r, f.beat, f.patBeat);
  noteUnderruns(f.underruns);
  noteCollisions(f.collisions);
  const settled = teleClock.lastAt - cmdAt > SETTLE_MS;
  if (settled && f.playing !== U.playing) setU('playing', f.playing);
  // what plays now is what Play started (here or from the CLI): the paused position is used up
  if (settled && U.paused && (f.playing || f.patBeat >= 0)) setU('paused', null);
  if (f.previewing !== U.previewing) setU('previewing', f.previewing);
  if (settled && (f.patBeat >= 0) !== U.patPlaying) setU('patPlaying', f.patBeat >= 0);
  notePatRec(f.patRec, f.patBeat);
  noteAudioRec(f.rec);
}

export function noteAudioRec(r: RecFrame | null) {
  if (r) {
    const fresh = !recState.active || r.track !== recState.track;
    // The first pass may start halfway through the loop. A wrap resets
    // peakOffset and can change clipStart back to the left locator.
    const wrap = !fresh && r.peakOffset === 0 && recState.nPeaks > 0;
    if (fresh || wrap) {
      if (fresh) {
        recState.pass = 0;
        recState.history.length = 0;
      } else {
        const { clipStart, seconds, peaks, nPeaks } = recState;
        recState.history.push({ clipStart, seconds, peaks: peaks.slice(0, nPeaks * 2), nPeaks });
        if (recState.history.length > HISTORY) recState.history.shift();
        recState.pass++;
      }
      recState.active = true; recState.nPeaks = 0; recState.track = r.track; recState.clipStart = r.clipStart;
      const first = recState.pass - recState.history.length + 1;
      setRecLayout({ track: r.track, start: r.clipStart, numbers: Array.from({ length: recState.history.length + 1 }, (_, i) => first + i) });
    }
    recState.seconds = r.seconds;
    const need = (r.peakOffset + r.nPeaks) * 2;
    if (recState.peaks.length < need) { const nb = new Float32Array(Math.max(need, recState.peaks.length * 2)); nb.set(recState.peaks); recState.peaks = nb; }
    recState.peaks.set(r.peaks, r.peakOffset * 2);
    recState.nPeaks = Math.max(recState.nPeaks, r.peakOffset + r.nPeaks);
    recState.version++;
  } else if (recState.active) {
    recState.active = false; recState.version++;
    recState.history.length = 0; setRecLayout(null);
  }
}

export async function startTelemetry() {
  await be().subscribeTelemetry(buf => { if (tele.decode(buf)) onFrame(); });
}

/** Where Play starts the song: where it was paused, else the start marker. */
export const songFrom = (): number => (U.paused?.pat === null ? U.paused.at : U.start);
/** Current playhead beat: telemetry while playing, otherwise where Play starts the song. */
export function curBeat(): number {
  return tele.frame.playing ? tele.frame.beat : songFrom();
}
