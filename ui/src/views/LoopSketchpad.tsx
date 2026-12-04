import { createMemo, For, Show } from 'solid-js';
import { Portal } from '@solidjs/web';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { sketchHarmony } from '../lib/chords';
import { songMode } from '../lib/loopFit';
import { songKey } from '../state/songKey';
import { S } from '../state/store';
import { play, stop } from '../state/actions';
import { setU, U } from '../state/ui';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';

type Take = { index: number; peaks: number[]; start:number; autoStart:number; maxStart:number; bars:number; anchor:number };
const NOTES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
function projectKey() {
  const k = songKey(), mode = songMode(k.root, k.scale, k.from !== 'none');
  return mode ? NOTES[mode.root] + (mode.minor ? ' minor' : ' major') : null;
}

function waveform(peaks: number[]) {
  return peaks.map((v, i) => {
    const h = Math.max(.4, 17 * v);
    return `M${i} ${18-h}v${2*h}`;
  }).join(' ');
}

export function LoopSketchpad(props: { close: () => void }) {
  const [setup, setSetup] = createSignal<{ready:boolean; root:string; installable:boolean} | null>(null);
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
  const [progress, setProgress] = createSignal(0);
  const [renderNumber, setRenderNumber] = createSignal(1);
  const [adjusting, setAdjusting] = createSignal(false);
  const id = crypto.randomUUID();
  let disposed = false, cancelled = false, ownsTransport = false;
  const range = S.project.loop ? { ...S.project.loop } : null;
  const anchor = Math.max(0, range?.a ?? U.start);
  const length = () => range ? (range.b - range.a) / 4 : bars();
  const validLength = () => Number.isInteger(length()) && length() >= 1 && length() <= 8;
  const picked = () => takes().find(t => t.index === selected());
  const canGenerate = () => prompt().trim() && supported() && validLength() && takes().length < 16 && !switching();
  const harmony = createMemo(() => sketchHarmony(S.project, anchor, length()));
  let input!: HTMLInputElement;
  const supported = () => !(S.project.tempoPoints?.length || S.project.sigPoints?.some(p => p.num !== 4 || p.den !== 4)) && S.project.bpm >= 30 && S.project.bpm <= 300;
  const fail = (err: unknown) => setError(String(err));
  const refresh = async () => {
    try {
      const current = id, info = await be().sketchOpen(current);
      if (disposed || current !== id) { await be().sketchClose(current); return; }
      setSetup(info); if (info.ready) input?.focus();
    } catch (e) { fail(e); }
  };
  onMount(() => { void refresh(); });
  onCleanup(() => {
    disposed = true; cancelled = true;
    void be().sketchClose(id).catch(() => {});
    if (ownsTransport) void stop();
  });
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
    setInstalling(true); setProgress(0); setError(''); cancelled = false;
    try {
      await be().sketchInstall(id, setProgress);
      if (!disposed) await refresh();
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
        setRenderNumber(takes().length+1);
        const take = await be().sketchGenerate(id, { ...base, seed: crypto.getRandomValues(new Uint32Array(1))[0] });
        if (!disposed) setTakes(prev => [...prev, { ...take, autoStart:take.start, bars:base.bars, anchor }]);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); }
  };
  const audition = async (index: number) => {
    if (switching() || adjusting() || S.transport.rec) return;
    setSwitching(true); setError('');
    try {
      if (playing() === index) { await stopAudition(); return; }
      const take = takes().find(t => t.index === index);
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
        setTakes(list => list.map(t => t.index === take.index ? { ...t, ...result } : t));
        if (playing() === take.index) await be().sketchAudition(id, take.index, withProject() && S.project.clips.length ? take.anchor : null);
      }
    } catch (e) { if (!disposed) fail(e); }
    finally { setAdjusting(false); }
  };
  const place = async () => {
    const take = picked();
    if (!take || switching() || adjusting()) return;
    const track = S.project.tracks.findIndex((_, i) => !S.project.clips.some(c => c.track === i && c.start < take.anchor + take.bars*4 && c.start+c.len > take.anchor));
    if (track < 0) { setError(t('d.act.noFreeTrack')); return; }
    setSwitching(true);
    try {
      await stopAudition();
      const result = await be().sketchPlace(id, take.index, track, take.anchor);
      setU('sel', result.clipIds);
      props.close();
    } catch (e) { fail(e); }
    finally { setSwitching(false); }
  };
  return <Portal mount={document.querySelector('.app') ?? document.body}><DialogBoundary name="Loop Sketchpad" close={props.close}>
    <div class="overlay" onPointerDown={props.close}><div class="dialog sketchdlg" ref={el => modal(el, { close: props.close })} role="dialog" aria-modal="true" aria-labelledby="sketch-title"
      onPointerDown={e => e.stopPropagation()} onKeyDown={e => { if (e.key === 'Escape') { e.stopPropagation(); props.close(); } }}>
      <div class="stems-hd"><strong class="stems-title" id="sketch-title">Loop Sketchpad</strong><button class="stems-x" aria-label={t('d.stems.close')} onClick={props.close}>×</button></div>
      <Show when={setup()?.ready} fallback={<div class="sk-setup">
        <Show when={setup()} fallback={<span>{t('d.br.loading')}</span>}>{info =>
          <Show when={info().root} fallback={<p>{t('sk.desktop')}</p>}>
            <Show when={info().installable} fallback={<><p>{t('sk.devSetup')}</p><button class="smallbtn" onClick={refresh}>{t('sk.recheck')}</button></>}>
              <p>{t('sk.setup')}</p>
              <button class="smallbtn primary" disabled={installing()} onClick={install}>{installing() ? Math.round(progress()*100)+'%' : t('sk.install')}</button>
              <Show when={installing()}><button class="smallbtn" onClick={cancel}>{t('d.pitch.cancel')}</button></Show>
            </Show>
          </Show>}</Show></div>}>
        <div class="sk-form"><input class="textin" ref={input} value={prompt()} maxlength={400} placeholder={t('sk.prompt')} aria-label={t('sk.prompt')} disabled={busy()}
          onInput={e => setPrompt(e.currentTarget.value)} onKeyDown={e => { if (e.key === 'Enter' && !e.isComposing) void generate(); }} />
          <button class="smallbtn" disabled={!busy() && !canGenerate()} onClick={() => busy() ? cancel() : generate()}>{busy() ? t('d.pitch.cancel') : (takes().length ? t('sk.another') : t('sk.generate'))}</button></div>
        <div class="sk-context"><span class="mono">{S.project.bpm} BPM · {projectKey() ?? t('sk.noKey')}</span>
          <Show when={range} fallback={<div class="sk-length">{t('sk.bars')}<div class="seg2 small"><For each={[1,2,4,8]}>{n => <button disabled={busy()} class={{ on: bars() === n }} aria-pressed={bars() === n ? 'true' : 'false'} onClick={() => setBars(n)}>{n}</button>}</For></div></div>}><span>{t('sk.selection', {a:1 + anchor / 4,b:1 + anchor / 4 + length()})}</span></Show></div>
        <Show when={range && !validLength()}><div class="stems-box">{t('sk.lengthError')}</div></Show>
        <Show when={harmony()}>{chords => <div class="sk-status mono">{chords()}</div>}</Show>
        <Show when={!supported()}><div class="stems-box">{t('sk.meter')}</div></Show>
        <Show when={takes().length > 0}><div class="sk-takes"><For each={takes()}>{take =>
          <button class={['sk-take', { on: take.index === selected() }]} disabled={switching() || adjusting() || S.transport.rec} onClick={() => audition(take.index)} aria-pressed={playing() === take.index ? 'true' : 'false'}>
            <span>{playing() === take.index ? 'Ⅱ' : '▶'}　{t('sk.take', { n: take.index+1 })}</span>
            <svg viewBox={`0 0 ${take.peaks.length} 36`} preserveAspectRatio="none" aria-hidden="true"><path d={waveform(take.peaks)} stroke="currentColor" /></svg>
          </button>}</For></div></Show>
        <Show when={picked()}>{current => <div class="sk-trim"><label for="sk-loop-start">{t('sk.start')}</label>
          <input id="sk-loop-start" type="range" min={0} max={current().maxStart} step={48} value={current().start} disabled={switching()}
            onInput={e => void slip(+e.currentTarget.value)} />
          <output>{Math.round((current().start-current().autoStart)/48)} ms</output>
          <button type="button" class="smallbtn" disabled={switching() || current().start === current().autoStart} onClick={() => slip(current().autoStart)}>{t('sk.reset')}</button>
        </div>}</Show>
        <Show when={busy()}><div class="sk-status" role="status"><span class="spin" />{t('sk.rendering', { n: renderNumber() })}</div></Show>
        <div class="stems-foot dlgfoot"><label class="sk-preview"><input type="checkbox" checked={withProject()} disabled={switching() || adjusting()} onChange={async e => {
          const value = e.currentTarget.checked; setWithProject(value);
          if (playing() != null) { try { await stopAudition(); } catch (err) { fail(err); } }
        }} />{t('sk.preview')}</label>
          <button class="smallbtn primary" disabled={!takes().length || switching() || adjusting()} onClick={place}>{t('sk.add')}</button></div>
      </Show>
      <Show when={error()}><div class="stems-box err" role="alert">{error()}</div></Show>
    </div></div></DialogBoundary></Portal>;
}
