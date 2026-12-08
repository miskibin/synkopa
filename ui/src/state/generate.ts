import { be } from '../api/backend';
import { VARY_CLIP_CHANGED } from '../api/errors';
import { t } from '../lib/i18n';
import { createSignal, createStore } from '../lib/reactive';
import { sketchHarmony } from '../lib/chords';
import { songMode } from '../lib/loopFit';
import { fmtPos } from '../lib/format';
import { compiledSig } from '../lib/signatures';
import { songKey } from './songKey';
import { S } from './store';
import { play, stop } from './actions';
import { enqueue, onProjectLanded } from './edit';
import { setU, U } from './ui';
import { prefs } from './prefs';
import {
  variation, clearVariation, variationSetup, renderAvailable, cancelModelDownload, refreshVariationSetup,
} from './variation';

/** The project owns one temporary session, shared by both Generate audio tabs. */
export type GenerateMode = 'loop' | 'variation';
const [view, set] = createStore<{ open: boolean; mode: GenerateMode }>({ open: false, mode: 'loop' });
export const generateView = view;
export type GenerateSession = ReturnType<typeof createSession>;
const [session, setSession] = createSignal<GenerateSession | null>(null);
export const generateSession = session;
let opener: HTMLElement | undefined;
export const generateOpener = () => opener;

export function openGenerate(mode: GenerateMode, from?: HTMLElement) {
  const current = session();
  if (!view.open) {
    opener = from;
    current?.refreshLoopTarget();
  }
  set({ open: true, mode: current?.busy() || current?.installing() || variationSetup.downloading ? view.mode : mode });
  if (!current) {
    const next = createSession();
    setSession(next);
    void next.refresh();
  } else if (!current.setup()) {
    // an earlier check failed (or never answered): check again rather than wait forever
    void current.refresh();
  }
}
export function setGenerateMode(mode: GenerateMode) { set('mode', mode); }
export function closeGenerate() {
  set('open', false);
  void session()?.stopAll();
}
/** Drop the session and its takes. `cancelDownload`: the user discarded it, so a variation model
 *  download started from it stops too (the download is global; nothing else cancels it). */
export function discardGenerate(stopTransport = true, cancelDownload = true) {
  const current = session();
  set('open', false);
  setSession(null);
  clearVariation();
  if (cancelDownload) cancelModelDownload();
  return current?.dispose(stopTransport);
}

// unplaced takes belong to the project they were made for. A model download and the renderer
// install are not the project's: they keep running. The install is bound to this session (a new
// or closed one stops it), so while it runs the session stays and only its takes go.
onProjectLanded(() => {
  const current = session();
  if (!current) return;
  if (current.installing()) { clearVariation(); current.forgetTakes(); return; }
  void discardGenerate(false, false);
});

type Take = { index: number; peaks: number[]; start: number; autoStart: number; maxStart: number; bars: number; anchor: number };
/** A variation take of the session's source range; index 0 is the original. */
type VarTake = { index: number; peaks: number[] };
type Setup = { ready: boolean; root: string; installable: boolean };
const NOTES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export function projectKey() {
  const k = songKey(), mode = songMode(k.root, k.scale, k.from !== 'none');
  return mode ? NOTES[mode.root] + (mode.minor ? ' minor' : ' major') : null;
}

function captureLoopTarget() {
  const loop = S.project.loop;
  return { range: loop ? { ...loop } : null, anchor: Math.max(0, loop?.a ?? U.start) };
}

function createSession() {
  const [setup, setSetup] = createSignal<Setup | null>(null);
  const [prompt, setPrompt] = createSignal('');
  const [bars, setBars] = createSignal(4);
  const [takes, setTakes] = createSignal<Take[]>([]);
  const [selected, select] = createSignal(0);
  const [playing, setPlaying] = createSignal<number | null>(null);
  const [withProject, setWithProject] = createSignal(true);
  const [busy, setBusy] = createSignal(false);
  const [switching, setSwitching] = createSignal(false);
  const [error, setError] = createSignal('');
  const [installing, setInstalling] = createSignal(false);
  const [progress, setProgress] = createSignal({ done: 0, total: 0 });
  const [renderNumber, setRenderNumber] = createSignal(1);
  const [adjusting, setAdjusting] = createSignal(false);
  const id = crypto.randomUUID();
  let disposed = false, cancelled = false, ownsTransport = false, previewEpoch = 0;
  const [loopTarget, setLoopTarget] = createSignal(captureLoopTarget());
  const range = () => loopTarget().range;
  const anchor = () => loopTarget().anchor;
  const refreshLoopTarget = () => {
    // Keep active renders and existing takes aligned with their original section.
    if (!busy() && takes().length === 0) setLoopTarget(captureLoopTarget());
  };
  const length = () => {
    const selection = range();
    return selection ? (selection.b - selection.a) / 4 : bars();
  };
  const validLength = () => Number.isInteger(length()) && length() >= 1 && length() <= 8;
  const picked = () => takes().find(x => x.index === selected());
  const supported = () => !(S.project.tempoPoints?.length || S.project.sigPoints?.some(p => p.num !== 4 || p.den !== 4)) && S.project.bpm >= 30 && S.project.bpm <= 300;
  const canGenerate = () => !!setup()?.ready && !installing() && !!prompt().trim() && supported() && validLength() && takes().length < 16 && !switching();
  const harmony = () => sketchHarmony(S.project, anchor(), length());
  const fail = (err: unknown) => setError(String(err instanceof Error ? err.message : err));

  let opening = false;
  const refresh = async () => {
    if (opening || disposed) return;
    opening = true;
    setError('');
    try {
      const info = await be().sketchOpen(id);
      if (disposed) { await be().sketchClose(id); return; }
      setSetup(info);
    } catch (e) { if (!disposed) fail(e); }
    finally { opening = false; }
  };

  // ---- loop takes (Sketchpad session) ----
  let previewStop: Promise<void> | undefined;
  const stopAudition = async () => {
    setPlaying(null);
    const stopSong = ownsTransport;
    ownsTransport = false;
    await be().sketchAudition(id, null, null);
    if (stopSong && !disposed) await stop();
  };
  const cancel = async () => {
    cancelled = true;
    try { await be().sketchCancel(id); } catch (e) { fail(e); }
  };
  const install = async () => {
    if (installing() || busy()) return;
    setInstalling(true); setProgress({ done: 0, total: 0 }); setError(''); cancelled = false;
    try {
      await be().sketchInstall(id, (done, total) => setProgress({ done, total }));
      refreshVariationSetup();
      if (!disposed) await refresh();
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setInstalling(false); }
  };
  const generate = async () => {
    if (busy() || !canGenerate()) return;
    setBusy(true); setError(''); cancelled = false;
    const targetAnchor = anchor();
    const chords = harmony();
    const base = { prompt: prompt().trim() + (chords ? '. Chord progression: ' + chords : ''), bpm: S.project.bpm, bars: length(), key: projectKey() };
    const count = takes().length ? 1 : 3;
    try {
      for (let n = 0; n < count && !disposed && !cancelled; n++) {
        setRenderNumber(takes().length + 1);
        const take = await be().sketchGenerate(id, { ...base, seed: crypto.getRandomValues(new Uint32Array(1))[0] });
        if (!disposed) setTakes(prev => [...prev, { ...take, autoStart: take.start, bars: base.bars, anchor: targetAnchor }]);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); }
  };
  const audition = async (index: number) => {
    if (switching() || adjusting() || S.transport.rec) return;
    const preview = previewEpoch;
    setSwitching(true); setError('');
    try {
      await previewStop;
      if (disposed || preview !== previewEpoch) return;
      if (playing() === index) { await stopAudition(); return; }
      const take = takes().find(x => x.index === index);
      if (!take) return;
      select(index);
      const inSong = withProject() && S.project.clips.length > 0;
      if (inSong && (!U.playing || playing() == null)) {
        ownsTransport ||= !U.playing; await play(take.anchor);
        if (!U.playing) throw new Error(t('sk.transport'));
      } else if (!inSong && U.playing) {
        await stop(); ownsTransport = false;
      }
      if (disposed) return;
      if (preview !== previewEpoch) { if (ownsTransport) await stopAudition(); return; }
      await be().sketchAudition(id, index, inSong ? take.anchor : null);
      if (disposed) return;
      if (preview !== previewEpoch) await stopAudition();
      else setPlaying(index);
    } catch (e) { fail(e); if (ownsTransport) { ownsTransport = false; await stop(); } }
    finally { setSwitching(false); }
  };
  let pendingStart: number | null = null;
  const slip = async (value: number) => {
    const take = picked();
    if (!take) return;
    pendingStart = value;
    if (adjusting()) return;
    setAdjusting(true); setError('');
    try {
      while (pendingStart != null && !disposed) {
        const start = pendingStart;
        pendingStart = null;
        const result = await be().sketchSlip(id, take.index, start);
        if (disposed) return;
        setTakes(list => list.map(x => x.index === take.index ? { ...x, ...result } : x));
        if (generateView.open && playing() === take.index) await be().sketchAudition(id, take.index, withProject() && S.project.clips.length ? take.anchor : null);
      }
    } catch (e) { if (!disposed) fail(e); }
    finally { setAdjusting(false); }
  };
  const place = async () => {
    const take = picked();
    if (!take || busy() || switching() || adjusting()) return;
    const track = S.project.tracks.findIndex((_, i) => !S.project.clips.some(c => c.track === i && c.start < take.anchor + take.bars * 4 && c.start + c.len > take.anchor));
    if (track < 0) { setError(t('d.act.noFreeTrack')); return; }
    setSwitching(true);
    try {
      await stopAudition();
      const result = await enqueue(async () => disposed ? null : be().sketchPlace(id, take.index, track, take.anchor));
      if (disposed || !result) return;
      setU('sel', result.clipIds);
      if (!disposed) discardGenerate(true, false);
    } catch (e) { fail(e); }
    finally { setSwitching(false); }
  };

  // ---- variation takes (same session; the original is take 0) ----
  const [direction, setDirection] = createSignal('');
  const [original, setOriginal] = createSignal<VarTake | null>(null);
  const [varTakes, setVarTakes] = createSignal<VarTake[]>([]);
  const [varSel, setVarSel] = createSignal<number | null>(null);
  const [varPlaying, setVarPlaying] = createSignal<number | null>(null);
  const [preparing, setPreparing] = createSignal(false);
  const resetVariation = () => {
    void stopAll();
    setOriginal(null); setVarTakes([]); setVarSel(null);
    setError('');
  };
  const varRange = () => {
    const j = variation(); if (!j) return '';
    const sig = compiledSig(S.project.sigPoints);
    return fmtPos(j.from, sig) + ' – ' + fmtPos(j.to, sig);
  };
  const varCanGenerate = () => !!setup() && !!variation() && !!renderAvailable() && !installing() && !variationSetup.downloading && !switching() && varTakes().length < 16;
  const stopVar = async () => {
    if (varPlaying() == null) return;
    setVarPlaying(null);
    await be().sketchVaryAudition(id, null);
  };
  const stopAll = () => {
    previewEpoch++;
    if (playing() == null && varPlaying() == null) return;
    previewStop = Promise.all([playing() == null ? undefined : stopAudition(), stopVar()]).then(() => {}, e => {
      if (!disposed) fail(e);
    });
  };
  const generateVar = async () => {
    const j = variation();
    if (busy() || !j || !varCanGenerate()) return;
    setBusy(true); setError(''); cancelled = false;
    const instruction = direction().trim();
    const options = { model: prefs().variationModel, device: prefs().variationDevice };
    try {
      if (!original()) {
        setPreparing(true);
        const src = await be().sketchVarySource(id, j.clip, j.from, j.to);
        if (disposed || cancelled) return;
        setOriginal({ index: 0, peaks: src.peaks });
      }
      setPreparing(false);
      const count = varTakes().length ? 1 : 3;
      for (let n = 0; n < count && !disposed && !cancelled; n++) {
        setRenderNumber(varTakes().length + 1);
        const take = await be().sketchVary(id, instruction, options);
        if (disposed) return;
        setVarTakes(list => [...list, take]);
        if (varSel() == null || varSel() === 0) setVarSel(take.index);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); setPreparing(false); }
  };
  const auditionVar = async (index: number) => {
    if (switching() || S.transport.rec) return;
    const preview = previewEpoch;
    setSwitching(true); setError('');
    try {
      await previewStop;
      if (disposed || preview !== previewEpoch) return;
      setVarSel(index);
      if (varPlaying() === index) { await stopVar(); return; }
      if (playing() != null) await stopAudition();
      // the take plays alone: the song would play the original under it
      if (U.playing) await stop();
      if (disposed || preview !== previewEpoch) return;
      await be().sketchVaryAudition(id, index);
      if (disposed) return;
      if (preview !== previewEpoch) await be().sketchVaryAudition(id, null);
      else setVarPlaying(index);
    } catch (e) { fail(e); }
    finally { setSwitching(false); }
  };
  const replace = async () => {
    const index = varSel();
    if (!index || switching() || busy()) return;
    setSwitching(true); setError('');
    try {
      await stopVar();
      const result = await enqueue(async () => disposed ? null : be().sketchVaryReplace(id, index));
      if (disposed || !result) return;
      setU('sel', [result.clipId]);
      if (!disposed) discardGenerate(true, false);
    } catch (e) {
      fail(e);
      // the engine dropped its takes only when the clip changed: the list goes too. Other
      // failures (a full disk, an edit in progress) keep the takes to try again
      if (String(e instanceof Error ? e.message : e).includes(VARY_CLIP_CHANGED)) { setOriginal(null); setVarTakes([]); setVarSel(null); }
    } finally { setSwitching(false); }
  };


  /** The project changed under a session that must stay (an install runs): its takes and targets go. */
  const forgetTakes = () => {
    void stopAll();
    setTakes([]); setOriginal(null); setVarTakes([]); setVarSel(null); setError('');
    setLoopTarget(captureLoopTarget());
  };

  const dispose = async (stopTransport: boolean) => {
    disposed = true;
    const stopSong = ownsTransport && stopTransport;
    ownsTransport = false;
    const close = be().sketchClose(id);
    if (stopSong) void stop();
    await close.catch(() => {});
  };

  return {
    setup, prompt, setPrompt, bars, setBars, takes, selected, playing, withProject, setWithProject,
    busy, switching, error, setError, installing, progress, renderNumber, adjusting, range, anchor,
    length, validLength, picked, supported, canGenerate, harmony, fail, refresh, refreshLoopTarget, stopAudition,
    cancel, install, generate, audition, slip, place, direction, setDirection, original, varTakes,
    varSel, varPlaying, preparing, varRange, varCanGenerate, stopAll, generateVar, auditionVar,
    replace, resetVariation, forgetTakes, dispose,
  };
}
