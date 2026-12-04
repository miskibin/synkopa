import { For, Show } from 'solid-js';
import { Portal } from '@solidjs/web';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { songMode } from '../lib/loopFit';
import { songKey } from '../state/songKey';
import { S } from '../state/store';
import { play, stop } from '../state/actions';
import { setU, U } from '../state/ui';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';

type Take = { index: number; peaks: number[] };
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
  const [setup, setSetup] = createSignal<{ready:boolean; root:string} | null>(null);
  const [prompt, setPrompt] = createSignal('');
  const [bars, setBars] = createSignal(4);
  const [takes, setTakes] = createSignal<Take[]>([]);
  const [selected, select] = createSignal(0);
  const [playing, setPlaying] = createSignal<number | null>(null);
  const [withProject, setWithProject] = createSignal(true);
  const [busy, setBusy] = createSignal(false);
  const [switching, setSwitching] = createSignal(false);
  const [error, setError] = createSignal('');
  let id = crypto.randomUUID(), disposed = false, cancelled = false, ownsTransport = false;
  let anchor = Math.max(0, U.start), renderedBars = 4;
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
  const generate = async () => {
    if (busy() || switching() || !prompt().trim() || !supported()) return;
    setBusy(true); setError(''); cancelled = false;
    const base = { prompt: prompt().trim(), bpm: S.project.bpm, bars: bars(), key: projectKey() };
    try {
      await stopAudition();
      await be().sketchClose(id);
      if (disposed) return;
      id = crypto.randomUUID();
      const session = id, info = await be().sketchOpen(session);
      if (disposed) { await be().sketchClose(session); return; }
      setSetup(info); setTakes([]); select(0); renderedBars = base.bars;
      anchor = Math.max(0, U.start);
      if (!info.ready) return;
      for (let n = 0; n < 3 && !disposed && !cancelled; n++) {
        const take = await be().sketchGenerate(session, { ...base, seed: crypto.getRandomValues(new Uint32Array(1))[0] });
        if (!disposed && !cancelled) setTakes(prev => [...prev, take]);
      }
    } catch (e) { if (!cancelled && !disposed) fail(e); }
    finally { setBusy(false); }
  };
  const audition = async (index: number) => {
    if (switching() || S.transport.rec) return;
    setSwitching(true); setError('');
    try {
      if (playing() === index) { await stopAudition(); return; }
      select(index);
      const inSong = withProject() && S.project.clips.length > 0;
      if (inSong && !U.playing) {
        ownsTransport = true; await play(anchor);
        if (!U.playing) throw new Error(t('sk.transport'));
      } else if (!inSong && U.playing) {
        await stop(); ownsTransport = false;
      }
      if (!disposed) { await be().sketchAudition(id, index, inSong ? anchor : null); setPlaying(index); }
    } catch (e) { fail(e); if (ownsTransport) { ownsTransport = false; await stop(); } }
    finally { setSwitching(false); }
  };
  const place = async () => {
    if (!takes().length || switching()) return;
    const track = S.project.tracks.findIndex((_, i) => !S.project.clips.some(c => c.track === i && c.start < anchor + renderedBars*4 && c.start+c.len > anchor));
    if (track < 0) { setError(t('d.act.noFreeTrack')); return; }
    setSwitching(true);
    try {
      await stopAudition();
      const result = await be().sketchPlace(id, selected(), track, anchor);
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
            <p>{t('sk.setup')}</p><code>{info().root}</code>
            <p><code>python scripts/install-loop-sketchpad.py</code></p>
            <button class="smallbtn" onClick={refresh}>{t('sk.recheck')}</button>
          </Show>}</Show></div>}>
        <div class="sk-form"><input class="textin" ref={input} value={prompt()} maxlength={400} placeholder={t('sk.prompt')} aria-label={t('sk.prompt')} disabled={busy()}
          onInput={e => setPrompt(e.currentTarget.value)} onKeyDown={e => { if (e.key === 'Enter' && !e.isComposing) void generate(); }} />
          <button class="smallbtn" disabled={!busy() && (!prompt().trim() || !supported() || switching())} onClick={() => busy() ? cancel() : generate()}>{busy() ? t('d.pitch.cancel') : t('sk.generate')}</button></div>
        <div class="sk-context"><span class="mono">{S.project.bpm} BPM · {projectKey() ?? t('sk.noKey')}</span>
          <div class="sk-length">{t('sk.bars')}<div class="seg2 small"><For each={[1,2,4,8]}>{n => <button disabled={busy()} class={{ on: bars() === n }} aria-pressed={bars() === n ? 'true' : 'false'} onClick={() => setBars(n)}>{n}</button>}</For></div></div></div>
        <Show when={!supported()}><div class="stems-box">{t('sk.meter')}</div></Show>
        <Show when={takes().length > 0}><div class="sk-takes"><For each={takes()}>{take =>
          <button class={['sk-take', { on: take.index === selected() }]} disabled={switching() || S.transport.rec} onClick={() => audition(take.index)} aria-pressed={playing() === take.index ? 'true' : 'false'}>
            <span>{playing() === take.index ? 'Ⅱ' : '▶'}　{t('sk.take', { n: take.index+1 })}</span>
            <svg viewBox={`0 0 ${take.peaks.length} 36`} preserveAspectRatio="none" aria-hidden="true"><path d={waveform(take.peaks)} stroke="currentColor" /></svg>
          </button>}</For></div></Show>
        <Show when={busy()}><div class="sk-status" role="status"><span class="spin" />{t('sk.rendering', { n: Math.min(3,takes().length+1) })}</div></Show>
        <div class="stems-foot dlgfoot"><label class="sk-preview"><input type="checkbox" checked={withProject()} disabled={switching()} onChange={async e => {
          const value = e.currentTarget.checked; setWithProject(value);
          if (playing() != null) { try { await stopAudition(); } catch (err) { fail(err); } }
        }} />{t('sk.preview')}</label>
          <button class="smallbtn primary" disabled={!takes().length || switching()} onClick={place}>{t('sk.add')}</button></div>
      </Show>
      <Show when={error()}><div class="stems-box err" role="alert">{error()}</div></Show>
    </div></div></DialogBoundary></Portal>;
}
