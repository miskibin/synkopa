import { createMemo, For, Show, untrack } from 'solid-js';
import { Portal, type JSX } from '@solidjs/web';
import { be } from '../api/backend';
import { VARY_CLIP_CHANGED } from '../api/errors';
import type { Clip } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal, onCleanup, onMount, watch } from '../lib/reactive';
import { sketchHarmony } from '../lib/chords';
import { songMode } from '../lib/loopFit';
import { fmtBytes, fmtPos } from '../lib/format';
import { compiledSig } from '../lib/signatures';
import { songKey } from '../state/songKey';
import { S } from '../state/store';
import { play, stop } from '../state/actions';
import { setU, U } from '../state/ui';
import { prefs, setPref } from '../state/prefs';
import { closeGenerate, generateView, setGenerateMode, type GenerateMode } from '../state/generate';
import {
  variation, clearVariation, openVariation, variationSetup, selectedModel, renderAvailable, downloadSelectedModel, cancelModelDownload, refreshVariationSetup,
} from '../state/variation';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';

type Take = { index: number; peaks: number[]; start: number; autoStart: number; maxStart: number; bars: number; anchor: number };
/** A variation take of the session's source range; index 0 is the original. */
type VarTake = { index: number; peaks: number[] };
type Setup = { ready: boolean; root: string; installable: boolean };
const NOTES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
function projectKey() {
  const k = songKey(), mode = songMode(k.root, k.scale, k.from !== 'none');
  return mode ? NOTES[mode.root] + (mode.minor ? ' minor' : ' major') : null;
}
function waveform(peaks: number[]) {
  return peaks.map((v, i) => {
    const h = Math.max(.4, 17 * v);
    return `M${i} ${18 - h}v${2 * h}`;
  }).join(' ');
}
/** Research pilot (docs/research/ace-step-pilot, PR #505): Turbo rendered four bars about 4x faster than Base on a
 *  six-thread CPU and won the blind votes against it; XL was preferred over Base by the producer, at GPU-scale cost. */
const MODEL_NOTE: Record<string, 'gen.m.Turbo' | 'gen.m.Base' | 'gen.m.XL Turbo' | 'gen.m.XL Base'> =
  { Turbo: 'gen.m.Turbo', Base: 'gen.m.Base', 'XL Turbo': 'gen.m.XL Turbo', 'XL Base': 'gen.m.XL Base' };
/** XL Turbo when the renderer found a GPU, otherwise Turbo. */
const recommendedModel = () => variationSetup.choices?.devices.some(d => d !== 'CPU') ? 'XL Turbo' : 'Turbo';
/** The single audio, comp or pattern clip the user has selected, the source a Variation tab opened from the Library uses. */
function selectedSourceClip(): Clip | undefined {
  const picked = S.project.clips.filter(c => U.sel.includes(c.id) && c.kind !== 'auto');
  return picked.length === 1 ? picked[0] : undefined;
}

/** Bytes, percent and Cancel for one download. Used for the first install and for each extra model. */
function Progress(props: { label: string; done: number; total: number; cancel: () => void }) {
  const pct = () => props.total > 0 ? Math.min(100, Math.round(100 * props.done / props.total)) : 0;
  return <div class="gen-dl" role="status">
    <div class="gen-dl-row"><span class="ell">{props.label}</span>
      <span class="gen-dl-num">{fmtBytes(props.done)} / {fmtBytes(props.total)} · {pct()}%</span></div>
    <div class="gen-bar" role="progressbar" aria-label={props.label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct()}><i style={{ width: pct() + '%' }} /></div>
    <div class="gen-dl-row"><span class="gen-hint">{t('gen.closeCancels')}</span>
      <button type="button" class="smallbtn" onClick={props.cancel}>{t('d.pitch.cancel')}</button></div>
  </div>;
}

/** Context of the request, as compact chips: source, range, tempo, key and chords. */
function Chips(props: { items: (string | null | undefined | false)[]; children?: JSX.Element }) {
  return <div class="gen-ctx"><For each={props.items.filter((x): x is string => !!x)}>{c => <span class="gen-chip">{c}</span>}</For>{props.children}</div>;
}

export function GenerateHost() {
  return <Show when={generateView.open}><GenerateWindow /></Show>;
}

function GenerateWindow() {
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
  let disposed = false, cancelled = false, ownsTransport = false;
  const mode = () => generateView.mode;
  // The loop range and play marker are taken once: takes stay aligned with the section they were made for.
  const range = untrack(() => S.project.loop ? { ...S.project.loop } : null);
  const anchor = untrack(() => Math.max(0, range?.a ?? U.start));
  const length = () => range ? (range.b - range.a) / 4 : bars();
  const validLength = () => Number.isInteger(length()) && length() >= 1 && length() <= 8;
  const picked = () => takes().find(x => x.index === selected());
  const supported = () => !(S.project.tempoPoints?.length || S.project.sigPoints?.some(p => p.num !== 4 || p.den !== 4)) && S.project.bpm >= 30 && S.project.bpm <= 300;
  const canGenerate = () => !!prompt().trim() && supported() && validLength() && takes().length < 16 && !switching();
  const harmony = createMemo(() => sketchHarmony(S.project, anchor, length()));
  let loopInput: HTMLInputElement | undefined, varInput: HTMLInputElement | undefined;
  const fail = (err: unknown) => setError(String(err instanceof Error ? err.message : err));
  const focusPrompt = () => queueMicrotask(() => (mode() === 'loop' ? loopInput : varInput)?.focus());

  const close = () => {
    clearVariation();
    closeGenerate();
  };
  const refresh = async () => {
    try {
      const info = await be().sketchOpen(id);
      if (disposed) { await be().sketchClose(id); return; }
      setSetup(info);
      if (info.ready) focusPrompt();
    } catch (e) { fail(e); }
  };
  onMount(() => {
    void refresh();
    if (mode() === 'variation') refreshVariationSetup();
  });
  onCleanup(() => {
    disposed = true; cancelled = true;
    void be().sketchClose(id).catch(() => {});
    cancelModelDownload();
    if (ownsTransport) void stop();
  });

  const switchMode = (next: GenerateMode) => {
    if (next === mode() || busy()) return;
    setError('');
    void stopAll();
    if (next === 'variation' && !variation()) {
      const c = selectedSourceClip();
      const loop = S.project.loop;
      if (c) { openVariation(c, loop && loop.a >= c.start && loop.a < c.start + c.len ? loop.a : c.start); focusPrompt(); return; }
    }
    setGenerateMode(next);
    if (next === 'variation') refreshVariationSetup();
    focusPrompt();
  };

  // ---- loop takes (Sketchpad session) ----
  const stopAudition = async () => {
    await be().sketchAudition(id, null, null);
    if (ownsTransport) { ownsTransport = false; await stop(); }
    setPlaying(null);
  };
  const cancel = async () => {
    cancelled = true;
    try { await be().sketchCancel(id); } catch (e) { fail(e); }
  };
  const install = async () => {
    if (installing()) return;
    setInstalling(true); setProgress({ done: 0, total: 0 }); setError(''); cancelled = false;
    try {
      await be().sketchInstall(id, (done, total) => setProgress({ done, total }));
      if (!disposed) { await refresh(); refreshVariationSetup(); }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setInstalling(false); }
  };
  const generate = async () => {
    if (busy() || !canGenerate()) return;
    setBusy(true); setError(''); cancelled = false;
    const chords = harmony();
    const base = { prompt: prompt().trim() + (chords ? '. Chord progression: ' + chords : ''), bpm: S.project.bpm, bars: length(), key: projectKey() };
    const count = takes().length ? 1 : 3;
    try {
      for (let n = 0; n < count && !disposed && !cancelled; n++) {
        setRenderNumber(takes().length + 1);
        const take = await be().sketchGenerate(id, { ...base, seed: crypto.getRandomValues(new Uint32Array(1))[0] });
        if (!disposed) setTakes(prev => [...prev, { ...take, autoStart: take.start, bars: base.bars, anchor }]);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); }
  };
  const audition = async (index: number) => {
    if (switching() || adjusting() || S.transport.rec) return;
    setSwitching(true); setError('');
    try {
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
      if (!disposed) { await be().sketchAudition(id, index, inSong ? take.anchor : null); setPlaying(index); }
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
        if (playing() === take.index) await be().sketchAudition(id, take.index, withProject() && S.project.clips.length ? take.anchor : null);
      }
    } catch (e) { if (!disposed) fail(e); }
    finally { setAdjusting(false); }
  };
  const place = async () => {
    const take = picked();
    if (!take || switching() || adjusting()) return;
    const track = S.project.tracks.findIndex((_, i) => !S.project.clips.some(c => c.track === i && c.start < take.anchor + take.bars * 4 && c.start + c.len > take.anchor));
    if (track < 0) { setError(t('d.act.noFreeTrack')); return; }
    setSwitching(true);
    try {
      await stopAudition();
      const result = await be().sketchPlace(id, take.index, track, take.anchor);
      setU('sel', result.clipIds);
      close();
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
  // a new source range starts a new list (the engine renders it again)
  watch(() => { const j = variation(); return j ? j.clip + ':' + j.from + ':' + j.to : ''; }, (key, prev) => {
    if (prev === undefined || key === prev) return;
    setOriginal(null); setVarTakes([]); setVarSel(null);
    if (varPlaying() != null) { setVarPlaying(null); void be().sketchVaryAudition(id, null).catch(() => {}); }
  });
  const varRange = () => {
    const j = variation(); if (!j) return '';
    const sig = compiledSig(S.project.sigPoints);
    return fmtPos(j.from, sig) + ' – ' + fmtPos(j.to, sig);
  };
  const varCanGenerate = () => !!variation() && !!renderAvailable() && !switching() && varTakes().length < 16;
  const stopVar = async () => {
    if (varPlaying() == null) return;
    setVarPlaying(null);
    await be().sketchVaryAudition(id, null);
  };
  const stopAll = async () => { try { if (playing() != null) await stopAudition(); await stopVar(); } catch (e) { fail(e); } };
  const generateVar = async () => {
    const j = variation();
    if (busy() || !j || !varCanGenerate()) return;
    setBusy(true); setError(''); cancelled = false;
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
        const take = await be().sketchVary(id, direction().trim(), options);
        if (disposed) return;
        setVarTakes(list => [...list, take]);
        if (varSel() == null || varSel() === 0) setVarSel(take.index);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); setPreparing(false); }
  };
  const auditionVar = async (index: number) => {
    if (switching() || S.transport.rec) return;
    setSwitching(true); setError('');
    try {
      setVarSel(index);
      if (varPlaying() === index) { await stopVar(); return; }
      if (playing() != null) await stopAudition();
      // the take plays alone: the song would play the original under it
      if (U.playing) await stop();
      await be().sketchVaryAudition(id, index);
      if (!disposed) setVarPlaying(index);
    } catch (e) { fail(e); }
    finally { setSwitching(false); }
  };
  const replace = async () => {
    const index = varSel();
    if (!index || switching() || busy()) return;
    setSwitching(true); setError('');
    try {
      await stopVar();
      const result = await be().sketchVaryReplace(id, index);
      setU('sel', [result.clipId]);
      close();
    } catch (e) {
      fail(e);
      // the engine dropped its takes only when the clip changed: the list goes too. Other
      // failures (a full disk, an edit in progress) keep the takes to try again
      if (String(e instanceof Error ? e.message : e).includes(VARY_CLIP_CHANGED)) { setOriginal(null); setVarTakes([]); setVarSel(null); }
    } finally { setSwitching(false); }
  };

  /** Shared first-time setup: the renderer and its three shared weight files. */
  const SetupPanel = () => <div class="gen-body">
    <Show when={setup()} fallback={<p class="gen-note"><span class="spin" aria-hidden="true" />{t('gen.checking')}</p>}>{info =>
      <Show when={info().root} fallback={<p class="gen-note">{t('sk.desktop')}</p>}>
        <Show when={info().installable} fallback={<div class="gen-line"><p class="gen-note">{t('sk.devSetup')}</p><button class="smallbtn" onClick={refresh}>{t('sk.recheck')}</button></div>}>
          <Show when={installing()} fallback={<div class="gen-line"><p class="gen-note">{t('sk.setup')}</p>
            <button class="smallbtn primary" onClick={install}>{t('sk.install')}</button></div>}>
            <Progress label={t('gen.installing')} done={progress().done} total={progress().total} cancel={cancel} />
          </Show>
        </Show>
      </Show>}
    </Show>
  </div>;

  const loopReady = () => !!setup()?.ready;
  const primaryLabel = () => busy() ? t('d.pitch.cancel')
    : (mode() === 'loop' ? takes().length : varTakes().length) ? t('sk.another') : t('gen.generate3');

  return <Portal mount={document.querySelector('.app') ?? document.body}><DialogBoundary name="Generate audio" close={close}>
    <div class="overlay" onPointerDown={close}><div class="dialog gendlg" ref={el => modal(el, { close })} role="dialog" aria-modal="true" aria-label={t('gen.title')}
      onPointerDown={e => e.stopPropagation()} onKeyDown={e => { if (e.key === 'Escape') { e.stopPropagation(); close(); } }}>
      <div class="gen-hd">
        <div class="seg2 gen-tabs" role="tablist" aria-label={t('gen.title')}>
          <For each={[['loop', 'gen.loop'], ['variation', 'gen.variation']] as const}>{([m, key]) =>
            <button type="button" role="tab" class={{ on: mode() === m }} aria-selected={mode() === m ? 'true' : 'false'} onClick={() => switchMode(m)}>{t(key)}</button>}</For>
        </div>
        <button class="stems-x" aria-label={t('d.stems.close')} onClick={close}>×</button>
      </div>

      <Show when={mode() === 'loop'}>
        <Show when={loopReady()} fallback={<SetupPanel />}>
          <Chips items={[range && t('gen.bars', { a: 1 + anchor / 4, b: 1 + anchor / 4 + length() }), S.project.bpm + ' BPM', projectKey() ?? t('sk.noKey'), harmony()]}>
            <Show when={!range}><span class="gen-bars">{t('sk.bars')}<div class="seg2 small"><For each={[1, 2, 4, 8]}>{n =>
              <button type="button" disabled={busy()} class={{ on: bars() === n }} aria-pressed={bars() === n ? 'true' : 'false'} onClick={() => setBars(n)}>{n}</button>}</For></div></span></Show>
          </Chips>
          <div class="gen-body">
            <input class="textin gen-prompt" ref={el => { loopInput = el; }} value={prompt()} maxlength={400} placeholder={t('sk.prompt')} aria-label={t('sk.prompt')} disabled={busy()}
              onInput={e => setPrompt(e.currentTarget.value)} onKeyDown={e => { if (e.key === 'Enter' && !e.isComposing) void generate(); }} />
            <div class="gen-hint">{t('gen.loopHint')}</div>
            <Show when={range && !validLength()}><div class="stems-box">{t('sk.lengthError')}</div></Show>
            <Show when={!supported()}><div class="stems-box">{t('sk.meter')}</div></Show>
            <Show when={takes().length > 0 || busy()}><div class="gen-takes">
              <For each={takes()}>{take =>
                <button type="button" class={['gen-take', { on: take.index === selected() }]} disabled={switching() || adjusting() || S.transport.rec}
                  onClick={() => audition(take.index)} aria-pressed={playing() === take.index ? 'true' : 'false'}>
                  <span class="gen-play" aria-hidden="true">{playing() === take.index ? 'Ⅱ' : '▶'}</span>
                  <span class="gen-take-name">{t('sk.take', { n: take.index + 1 })}</span>
                  <svg viewBox={`0 0 ${take.peaks.length} 36`} preserveAspectRatio="none" aria-hidden="true"><path d={waveform(take.peaks)} stroke="currentColor" /></svg>
                </button>}</For>
              <Show when={busy()}><div class="gen-take pending" role="status"><span class="spin" aria-hidden="true" /><span>{t('sk.rendering', { n: renderNumber() })}</span></div></Show>
              <Show when={picked()}>{current => <div class="gen-trim"><label for="gen-loop-start">{t('sk.start')}</label>
                <input id="gen-loop-start" type="range" min={0} max={current().maxStart} step={48} value={current().start} disabled={switching()}
                  onInput={e => void slip(+e.currentTarget.value)} />
                <output>{Math.round((current().start - current().autoStart) / 48)} ms</output>
                <button type="button" class="smallbtn" disabled={switching() || current().start === current().autoStart} onClick={() => slip(current().autoStart)}>{t('sk.reset')}</button>
              </div>}</Show>
            </div></Show>
          </div>
        </Show>
      </Show>

      <Show when={mode() === 'variation'}>
        <Show when={variation()} fallback={<div class="gen-body"><p class="gen-note">{t('gen.varEmpty')}</p></div>}>{j => <>
          <Chips items={[j().name, varRange(), S.project.bpm + ' BPM']} />
          <div class="gen-body">
            <input class="textin gen-prompt" ref={el => { varInput = el; }} value={direction()} maxlength={500} placeholder={t('gen.varPrompt')} aria-label={t('a.var.direction')}
              disabled={busy()} onInput={e => setDirection(e.currentTarget.value)} onKeyDown={e => { if (e.key === 'Enter' && !e.isComposing) void generateVar(); }} />
            <div class="gen-hint">{t('gen.varHint')}</div>
            <Show when={variationSetup.choices} fallback={<Show when={!variationSetup.error}><p class="gen-note"><span class="spin" aria-hidden="true" />{t('gen.checking')}</p></Show>}>{choices =>
              <Show when={choices().ready} fallback={<Show when={setup() && !setup()!.ready} fallback={<div class="gen-line"><p class="gen-note">{t('gen.noDevice')}</p>
                <button class="smallbtn" onClick={refreshVariationSetup}>{t('sk.recheck')}</button></div>}><SetupPanel /></Show>}>
                <Show when={selectedModel() && !selectedModel()!.installed}>
                  <Show when={variationSetup.downloading} fallback={<div class="gen-line"><p class="gen-note">{t('gen.needModel', { name: selectedModel()!.name })}</p>
                    <button class="smallbtn primary" onClick={() => void downloadSelectedModel()}>{t('a.var.download')} · {fmtBytes(selectedModel()!.bytes)}</button></div>}>
                    <Progress label={t('gen.downloading', { name: selectedModel()!.name })} done={variationSetup.done} total={variationSetup.total} cancel={cancelModelDownload} />
                  </Show>
                </Show>
              </Show>}
            </Show>
            <Show when={!original() && !busy() && variationSetup.choices?.ready && selectedModel() && MODEL_NOTE[selectedModel()!.name]}>{key =>
              <p class="gen-model"><strong>{selectedModel()!.name}</strong>{selectedModel()!.name === recommendedModel() ? <span class="gen-rec">{t('gen.rec')}</span> : null}{t(key())}</p>}</Show>
            <Show when={original() || busy()}><div class="gen-takes">
              <For each={[...(original() ? [original()!] : []), ...varTakes()]}>{take =>
                <button type="button" class={['gen-take', { on: take.index === varSel(), orig: take.index === 0 }]} disabled={switching() || S.transport.rec}
                  onClick={() => auditionVar(take.index)} aria-pressed={varPlaying() === take.index ? 'true' : 'false'}>
                  <span class="gen-play" aria-hidden="true">{varPlaying() === take.index ? 'Ⅱ' : '▶'}</span>
                  <span class="gen-take-name">{take.index ? t('gen.var', { n: take.index }) : t('gen.original')}</span>
                  <svg viewBox={`0 0 ${take.peaks.length} 36`} preserveAspectRatio="none" aria-hidden="true"><path d={waveform(take.peaks)} stroke="currentColor" /></svg>
                </button>}</For>
              <Show when={busy()}><div class="gen-take pending" role="status"><span class="spin" aria-hidden="true" />
                <span>{preparing() ? t('gen.preparing') : t('gen.varRendering', { n: renderNumber() })}</span></div></Show>
            </div></Show>
            <p class="gen-hint gen-fine">{t('gen.varNote')}</p>
            <Show when={variationSetup.error}><p class="stems-box err" role="alert">{variationSetup.error}</p></Show>
          </div>
        </>}</Show>
      </Show>

      <Show when={error()}><div class="stems-box err gen-err" role="alert">{error()}</div></Show>

      <div class="gen-foot">
        <Show when={mode() === 'loop' && loopReady()}>
          <label class="gen-check"><input type="checkbox" checked={withProject()} disabled={switching() || adjusting()} onChange={async e => {
            const value = e.currentTarget.checked; setWithProject(value);
            if (playing() != null) { try { await stopAudition(); } catch (err) { fail(err); } }
          }} />{t('gen.withSong')}</label>
        </Show>
        <Show when={mode() === 'variation' && variation() && variationSetup.choices?.ready}>
          <select class="sel gen-sel" aria-label={t('a.var.model')} disabled={!!variationSetup.downloading || busy()} onChange={e => setPref('variationModel', e.currentTarget.value)}>
            <For each={variationSetup.choices?.models}>{m => <option value={m.id} selected={prefs().variationModel === m.id}>{m.name}{m.name === recommendedModel() ? ' · ' + t('gen.rec') : ''}{m.installed ? '' : ' · ' + fmtBytes(m.bytes)}</option>}</For>
          </select>
          <select class="sel gen-sel" aria-label={t('a.var.device')} disabled={busy()} onChange={e => setPref('variationDevice', e.currentTarget.value)}>
            <option value="" selected={!prefs().variationDevice}>Auto</option>
            <For each={variationSetup.choices?.devices}>{d => <option value={d} selected={prefs().variationDevice === d}>{d}</option>}</For>
            <Show when={prefs().variationDevice && !variationSetup.choices?.devices.includes(prefs().variationDevice)}>
              <option selected disabled>{prefs().variationDevice} · {t('a.var.unavailable')}</option>
            </Show>
          </select>
        </Show>
        <span class="gen-spacer" />
        <Show when={mode() === 'loop' && loopReady()}>
          <button type="button" class={['smallbtn', { primary: !takes().length && !busy() }]} disabled={!busy() && !canGenerate()}
            onClick={() => busy() ? cancel() : generate()}>{primaryLabel()}</button>
          <Show when={takes().length > 0}>
            <button type="button" class="smallbtn primary" disabled={switching() || adjusting()} onClick={place}>{t('sk.add')}</button>
          </Show>
        </Show>
        <Show when={mode() === 'variation' && variation()}>
          <button type="button" class={['smallbtn', { primary: !varTakes().length && !busy() }]} disabled={!busy() && !varCanGenerate()}
            onClick={() => busy() ? cancel() : generateVar()}>{primaryLabel()}</button>
          <Show when={varTakes().length > 0}>
            <button type="button" class="smallbtn primary" disabled={!varSel() || switching() || busy()} title={t('gen.replaceTip')} onClick={replace}>{t('gen.replace')}</button>
          </Show>
        </Show>
      </div>
    </div></div>
  </DialogBoundary></Portal>;
}
