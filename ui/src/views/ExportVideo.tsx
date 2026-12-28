import { countUsage } from '../state/usage';
import { DemoMessage } from '../ui/DownloadSynkopa';
import { FULL_PICTURE } from './backdropScenes';
import { settleSelection } from '../ui/editMotion';
// ExportVideo: the video export's own dialog — what to render (pattern, song or the ruler
// selection, drawn as a small overview with the tail), what the video shows (a gallery of the
// scenes, each drawn from the open project the way the video draws it: dark, in the chosen
// colours, over the cover art), and the file: the layout (16:9 or 9:16), the resolution, the
// frame rate, the container (WebM or MP4), the size-vs-quality stop and the tail. While it
// renders, the dialog shows the render, a possible one-time ffmpeg download and the encode, each
// with its own progress.
import { For, Show } from 'solid-js';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { baseName, fmtBytes } from '../lib/format';
import { defaultExportKind, exportRange, exportRemaining, exportSeconds, fmtExportLen, fmtMs, hasLoop, videoOverall, wavePath } from '../lib/export';
import { VIDEO_STYLES, type AutoTailResult, type ExportProgress, type ExportVideoOptions, type VideoStyle } from '../api/types';
import { S } from '../state/store';
import { say, setU, U } from '../state/ui';
import { cancelVideoExportOrClose } from '../state/actions';
import { modePattern, previewPattern } from '../state/pattern';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';
import { radioKeys } from '../ui/radioKeys';
import { RangeMap } from './exportRangeMap';
import { SceneThumb, type VideoLook } from './BackdropPicker';
import { backdropLabel } from './backdropLook';

type Accent = 'blue' | 'emerald' | 'amber' | 'mono';
type Quality = 'small' | 'balanced' | 'high';
type Container = 'webm' | 'mp4';
/** The tails a video can keep: Wrap writes WAV only, so it has no video button. */
type TailMode = 'cut' | 'auto';

const FKEY = 'wave.exportVideo';
const RATES = [48000, 44100] as const;

/** The accents: base and highlight, the values the renderer draws (wave-video `Accent::colors`). */
const ACCENTS: [Accent, string, string, 'a.ev.styleBlue' | 'a.ev.styleEmerald' | 'a.ev.styleAmber' | 'a.ev.styleMono'][] = [
  ['blue', '#4f8ef7', '#8fb6ff', 'a.ev.styleBlue'],
  ['emerald', '#4ec08a', '#93e6c0', 'a.ev.styleEmerald'],
  ['amber', '#e0a44a', '#f2cd92', 'a.ev.styleAmber'],
  ['mono', '#a8b0bb', '#eef1f5', 'a.ev.styleMono'],
];

type Saved = {
  portrait?: boolean; small?: boolean; fps?: number; accent?: string; quality?: string; container?: string;
  cover?: string; tailMode?: TailMode; rate?: number; style?: string; colors?: string;
};

/** `aria-checked` takes the strings. */
const ck = (on: boolean) => (on ? 'true' : 'false');

/** Exports are numbered at module scope: a completion from an earlier run — one whose dialog
 *  was closed and reopened meanwhile — must never touch the newer run's busy state. */
let exportRun = 0;

export function ExportVideo() {
  return <Show when={U.videoExportOpen}><DialogBoundary name={t('a.ev.title')} close={() => void cancelVideoExportOrClose()}><ExportVideoDialog /></DialogBoundary></Show>;
}

function ExportVideoDialog() {
  const saved: Saved = (() => { try { return (JSON.parse(localStorage.getItem(FKEY) ?? '{}') ?? {}) as Saved; } catch { return {}; } })();
  const loopOk = () => hasLoop(S.project.loop);
  const pat = () => { const id = previewPattern(); return S.project.patterns.find(p => p.id === id) ?? modePattern() ?? null; };
  const [kind, setKind] = createSignal<'pattern' | 'song' | 'loop'>(defaultExportKind(S.project, !!pat()));
  const rangeKind = () => kind() === 'pattern' ? (pat() ? 'pattern' : 'song') : kind() === 'loop' && !loopOk() ? 'song' : kind();
  const useLoop = () => rangeKind() === 'loop';
  const patId = () => rangeKind() === 'pattern' ? pat()!.id : null;
  const songEmpty = () => rangeKind() !== 'pattern' && !S.project.clips.length;
  const [portrait, setPortrait] = createSignal(saved.portrait === true);
  const [small, setSmall] = createSignal(saved.small === true);
  const [fps, setFps] = createSignal<30 | 60>(saved.fps === 60 ? 60 : 30);
  const [accent, setAccent] = createSignal<Accent>(ACCENTS.some(([a]) => a === saved.accent) ? saved.accent as Accent : 'blue');
  const [quality, setQuality] = createSignal<Quality>(saved.quality === 'small' || saved.quality === 'high' ? saved.quality : 'balanced');
  const [container, setContainer] = createSignal<Container>(saved.container === 'mp4' ? 'mp4' : 'webm');
  const [cover, setCover] = createSignal(saved.cover && typeof saved.cover === 'string' ? saved.cover : '');
  const [tailMode, setTailMode] = createSignal<TailMode>(saved.tailMode === 'auto' ? 'auto' : 'cut');
  const [rateI, setRateI] = createSignal(Math.max(0, RATES.indexOf((saved.rate ?? 48000) as 48000)));
  const [style, setStyle] = createSignal<VideoStyle>(VIDEO_STYLES.includes(saved.style as VideoStyle) ? saved.style as VideoStyle : 'horizon');
  const [projectColors, setProjectColors] = createSignal(saved.colors !== 'accent');
  const [more, setMore] = createSignal(false);
  const remember = () => {
    try {
      localStorage.setItem(FKEY, JSON.stringify({
        portrait: portrait(), small: small(), fps: fps(), accent: accent(), quality: quality(), container: container(),
        cover: cover(), tailMode: tailMode(), rate: RATES[rateI()], style: style(), colors: projectColors() ? 'project' : 'accent',
      } satisfies Saved));
    } catch { /* ignore */ }
  };

  // the cover's thumbnail: shown on the picker and, dimmed, behind the scene previews (as the
  // video draws it); an image the export could not read shows why and never rides along
  const [coverImg, setCoverImg] = createSignal<HTMLImageElement | null>(null);
  const [coverThumb, setCoverThumb] = createSignal<string | null>(null);
  const [coverErr, setCoverErr] = createSignal('');
  let coverSeq = 0;
  /** The latest cover read, settled either way: an export waits for it to know if the cover is readable. */
  let coverCheck: Promise<void> = Promise.resolve();
  const fetchCover = (path: string) => {
    const mine = ++coverSeq;
    if (!path) { coverCheck = Promise.resolve(); return; }
    coverCheck = be().coverThumb(path).then(
      url => {
        if (mine !== coverSeq) return;
        setCoverThumb(url);
        const im = new Image();
        im.onload = () => { if (mine === coverSeq) setCoverImg(im); };
        im.src = url;
      },
      e => { if (mine === coverSeq) setCoverErr(String(e).replace(/^Error: /, '')); },
    );
  };
  /** A new cover (or none): drop the old one's preview and error, then read the new one. */
  const loadCover = (path: string) => { setCoverThumb(null); setCoverImg(null); setCoverErr(''); fetchCover(path); };
  fetchCover(cover());
  const look = (): VideoLook => {
    const a = ACCENTS.find(([n]) => n === accent()) ?? ACCENTS[0];
    return { accent: a[1], hi: a[2], project: projectColors(), cover: coverImg() };
  };

  const size = () => portrait() ? (small() ? [720, 1280] : [1080, 1920]) : (small() ? [1280, 720] : [1920, 1080]);
  const vName = () => (S.path ? baseName(S.path).replace(/\.(synkopa|wave)$/i, '') : 'Song') + '.' + container();
  const pickCover = async () => {
    try { const p = await be().pickCoverArt(); if (p) { setCover(p); remember(); loadCover(p); } } catch (e) { say(String(e)); }
  };
  /** The scene paints the whole frame, so cover art would never be seen: the choice is kept for the others. */
  const fullPicture = () => FULL_PICTURE.has(style());
  const clearCover = () => { setCover(''); remember(); loadCover(''); };
  const coverName = () => cover().split(/[\\/]/).pop() ?? '';
  const range = () => exportRange(S.project, useLoop(), patId());
  // a pattern bounce plays at one constant tempo (the base BPM, like PAT mode); the song's
  // map would apply to pattern-local beats
  const seconds = () => exportSeconds(range().from, range().to, S.project.bpm, 0, patId() != null ? undefined : S.project.tempoPoints);
  /** Rough and honest: flat-color visualizer content at a constant-quality CRF, plus the
   *  192 kbps soundtrack. 720-class needs about half the pixels' bitrate of 1080-class. */
  const bytes = () => {
    const pixels = (size()[0] * size()[1]) / (1920 * 1080);
    const bitrate = pixels * (portrait() ? 1.2 : 2.0) * (fps() === 60 ? 1.3 : 1) * (quality() === 'small' ? 0.8 : quality() === 'high' ? 1.5 : 1);
    return seconds() * (bitrate * 1_000_000 / 8 + 192_000 / 8);
  };

  // ---- progress
  const [busy, setBusy] = createSignal(false);
  const [err, setErr] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<ExportProgress | null>(null);
  const [startedAt, setStartedAt] = createSignal(0);
  const [now, setNow] = createSignal(0);
  onMount(() => {
    const un = be().on('export-progress', p => {
      if (!busy()) return;
      if (!prog()) { setStartedAt(Date.now()); setNow(Date.now()); }
      setProg(p);
    });
    const tick = setInterval(() => { if (busy() && prog()) setNow(Date.now()); }, 250);
    onCleanup(() => { clearInterval(tick); void un.then(f => f()); });
  });
  const elapsed = () => Math.max(0, now() - startedAt());
  const overall = () => prog() ? videoOverall(prog()!) : 0;
  // no guess while ffmpeg downloads: that time says nothing about the encode
  const remaining = () => prog()?.stage === 'download' ? null : exportRemaining(elapsed(), overall());
  const peakDb = () => {
    const pk = prog()?.peak ?? 0;
    return pk < 1e-5 ? '-∞ dBFS' : (20 * Math.log10(pk)).toFixed(1) + ' dBFS';
  };
  const stageText = () => {
    const p = prog();
    if (!p) return t('a.ex.waitPick');
    if (p.stage === 'prepare') return t('a.ex.sPrepare');
    if (p.stage === 'load') return t('a.ex.sLoad');
    if (p.stage === 'download') return t('a.ev.sDownload');
    if (p.stage === 'write') return t('a.ev.sEncode');
    return t('a.ex.pMix', { name: p.name || vName() });
  };
  const tailText = (r: AutoTailResult & { tail: number }) =>
    !r.autoTail ? '' : r.tailLimited ? ' · ' + t('a.ex.tailLimited', { s: r.tail.toFixed(0) }) : r.tail > 0.05 ? ' · ' + t('a.ex.tailKept', { s: r.tail.toFixed(1) }) : '';
  const tookText = () => prog() ? ' · ' + t('a.ex.took', { t: fmtMs(Date.now() - startedAt()) }) : '';

  // closing the dialog disowns its in-flight completion: reopening builds a fresh instance,
  // so the token has to live at module scope (and die here, on dispose)
  onCleanup(() => { exportRun++; });
  const close = () => { if (!busy()) setU('videoExportOpen', false); };
  const cancel = () => {
    if (busy()) {
      void be().exportCancel().catch(() => {});
      return;
    }
    setU('videoExportOpen', false);
  };

  const start = async () => {
    if (busy() || songEmpty()) return;
    const mine = ++exportRun;
    setBusy(true); setU('videoExportBusy', true); setErr(null); setProg(null);
    try {
      // an unreadable cover is left out, not a failed export: wait until the latest read says which
      for (let c = coverCheck; ; c = coverCheck) { await c; if (c === coverCheck) break; }
      if (mine !== exportRun) return;
      const options: ExportVideoOptions = {
        useLoop: useLoop(), pattern: patId(), tail: 0, autoTail: tailMode() === 'auto', sampleRate: RATES[rateI()],
        container: container(), portrait: portrait(), resolution: small() ? 720 : 1080, fps: fps(),
        accent: accent(), quality: quality(), coverArt: cover() && !coverErr() && !fullPicture() ? cover() : undefined,
        style: style(), colors: projectColors() ? 'project' : 'accent',
      };
      const r = await be().exportVideo(options);
      if (!r.cancelled) countUsage('video');
      if (mine !== exportRun) return; // a newer export owns the dialog now
      setU('videoExportBusy', false);
      if (!U.videoExportOpen) return; // dialog was closed (Escape) while bouncing
      if (r.cancelled) {
        if (prog()) say(t('a.ex.cancelled'));
        setBusy(false); setProg(null);
        return;
      }
      const peak = r.stats.silent ? t('a.ex.silence') : r.stats.peakDbfs.toFixed(1) + ' dBFS';
      say(t('a.ev.doneVideo', { name: baseName(r.out), w: r.width, h: r.height, len: fmtExportLen(r.stats.seconds), peak }) + tailText(r) + tookText());
      setU('videoExportOpen', false);
    } catch (e) {
      if (mine !== exportRun) return; // a newer export owns the dialog now
      setU('videoExportBusy', false);
      if (!U.videoExportOpen) return;
      setErr(String(e));
      setBusy(false); setProg(null);
    }
  };

  return (
    <div class="overlay" onPointerDown={() => close()}>
      <div class="dialog exdlg evdlg" aria-label={t('a.ev.title')} ref={el => modal(el, { close: () => void cancelVideoExportOrClose() })} onPointerDown={e => e.stopPropagation()}
        onKeyDown={e => {
          if (e.key === 'Enter' && !e.repeat && !busy() && (e.target as HTMLElement).tagName !== 'BUTTON') { e.preventDefault(); void start(); }
        }}>
        <div class="hd"><span>{t('a.ev.title')}</span><button disabled={busy()} onClick={() => setU('videoExportOpen', false)} aria-label={t('a.ex.cancel')}>×</button></div>
        <Show when={!busy()} fallback={
          <div class="exprog" aria-live="polite">
            <div class="row exhead">
              <span class="exname" title={prog()?.name}>{stageText()}</span>
              <span class="mono">{Math.floor(overall() * 100)} %</span>
            </div>
            <div class={['exwave', { idle: !prog() || (prog()!.stage === 'prepare' || prog()!.stage === 'load') }]}>
              <svg viewBox="0 0 240 48" preserveAspectRatio="none" aria-hidden="true">
                <path d={wavePath(prog()?.wave ?? [], 240, 48)} />
                <Show when={prog()?.stage === 'render'}><rect class="head" x={Math.min(239.5, (prog()!.frac) * 240)} y="0" width="0.6" height="48" /></Show>
              </svg>
            </div>
            <div class={['prog', { busy: !prog() }]}><div style={prog() ? { width: (overall() * 100).toFixed(1) + '%' } : {}} /></div>
            <div class="exstats mono">
              <span>{t('a.ex.peak', { db: peakDb() })}</span>
              <span>{container().toUpperCase()} · {size()[0]}×{size()[1]} · {fps()} fps</span>
            </div>
            <div class="exstats mono">
              <span>{prog() ? t('a.ex.elapsed', { t: fmtMs(elapsed()) }) : ''}
                <Show when={remaining() != null}>{' · ' + t('a.ex.left', { t: fmtMs(remaining()!) })}</Show>
              </span>
            </div>
            <div class="dlgfoot">
              <button class="smallbtn" data-autofocus onClick={cancel}>{t('a.ex.cancel')}</button>
            </div>
          </div>
        }>
          <div class="exbody">
            <div class="exseg" role="radiogroup" aria-label={t('a.ex.range')}>
              <Show when={pat()}>
                <button role="radio" aria-checked={ck(rangeKind() === 'pattern')} class={{ on: rangeKind() === 'pattern' }} title={t('a.ex.patternTip', { name: pat()!.name })}
                  onClick={() => setKind('pattern')}>{t('a.ex.pattern')}</button>
              </Show>
              <button role="radio" aria-checked={ck(rangeKind() === 'song')} class={{ on: rangeKind() === 'song' }} title={t('a.ex.songTip')}
                onClick={() => setKind('song')}>{t('a.ex.song')}</button>
              <button role="radio" aria-checked={ck(rangeKind() === 'loop')} class={{ on: rangeKind() === 'loop' }} disabled={!loopOk()}
                title={loopOk() ? t('a.ex.selTip') : t('a.ex.selNone')} onClick={() => setKind('loop')}>{t('a.ex.selection')}</button>
            </div>
            <div class="exmap">
              <RangeMap project={S.project} pattern={patId()} loop={useLoop()} tail={tailMode()} />
              <span class="mono">{fmtExportLen(seconds())}</span>
            </div>

            <div class="evscenes" role="radiogroup" aria-label={t('a.ev.scene')} onKeyDown={radioKeys}>
              <For each={VIDEO_STYLES}>{id => (
                <button type="button" role="radio" class={['bdtile', { on: style() === id }]} aria-checked={ck(style() === id)} tabindex={style() === id ? 0 : -1}
                  data-video-style={id} title={t(`a.ev.sceneTip.${id}`)} onClick={() => { setStyle(id); remember(); }}>
                  <span class="bdtile-im"><SceneThumb id={id} look={look} /></span>
                  <span class="bdtile-nm">{backdropLabel(id)}</span>
                </button>
              )}</For>
            </div>

            <div class="evlook">
              <div class="exseg" role="radiogroup" aria-label={t('a.ev.colors')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(projectColors())} class={{ on: projectColors() }} title={t('a.ev.colProjectTip')}
                  onClick={() => { setProjectColors(true); remember(); }}>
                  <span class="evdots" aria-hidden="true"><i /><i /><i /></span>{t('a.ev.colProject')}
                </button>
                <button role="radio" aria-checked={ck(!projectColors())} class={{ on: !projectColors() }} title={t('a.ev.colAccentTip')}
                  onClick={() => { setProjectColors(false); remember(); }}>
                  <span class="evdots one" aria-hidden="true"><i /></span>{t('a.ev.colAccent')}
                </button>
              </div>
              <div class="exseg evaccent" role="radiogroup" aria-label={t('a.ev.style')} title={t('a.ev.styleTip')} onKeyDown={radioKeys}>
                {ACCENTS.map(([name, color, , label]) => (
                  <button role="radio" aria-checked={ck(accent() === name)} class={{ on: accent() === name }} title={t(label)} aria-label={t(label)}
                    onClick={() => { setAccent(name); remember(); }}>
                    <i style={{ background: color }} />
                  </button>
                ))}
              </div>
              <div class={['excov', { bad: !!coverErr() }]}>
                <button class="excov-pick" disabled={fullPicture()} title={fullPicture() ? t('a.ev.coverHidden') : coverErr() ? t('a.ex.coverBad', { err: coverErr() }) : cover() || t('a.ev.coverTip')} onClick={() => void pickCover()}>
                  <Show when={coverThumb()} fallback={<svg class="excov-ph" viewBox="0 0 20 20" aria-hidden="true"><rect x="2.5" y="3.5" width="15" height="13" rx="2" /><circle cx="13" cy="7.6" r="1.6" /><path d="M3 14.5l4.5-4.8 3.4 3.4 2-2 4.1 3.9" /></svg>}>{u => <img src={u()} alt="" />}</Show>
                  <span>{cover() ? coverName() : t('a.ev.coverPick')}</span>
                </button>
                <Show when={cover()}>
                  <button class="excov-x" aria-label={t('a.ev.coverClear')} title={t('a.ev.coverClear')} onClick={clearCover}>×</button>
                </Show>
              </div>
            </div>

            <div class="evfile">
              <div class="exseg tall" role="radiogroup" aria-label={t('a.ev.shape')} title={t('a.ev.shapeTip')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(!portrait())} class={{ on: !portrait() }} onClick={e => { if (portrait()) settleSelection(e.currentTarget.querySelector('svg')); setPortrait(false); remember(); }}>
                  <svg viewBox="0 0 30 14" aria-hidden="true"><rect x="4" y="3" width="22" height="8" rx="1.5" /></svg>16:9
                </button>
                <button role="radio" aria-checked={ck(portrait())} class={{ on: portrait() }} onClick={e => { if (!portrait()) settleSelection(e.currentTarget.querySelector('svg')); setPortrait(true); remember(); }}>
                  <svg viewBox="0 0 30 14" aria-hidden="true"><rect x="11" y="1" width="8" height="12" rx="1.5" /></svg>9:16
                </button>
              </div>
              <div class="exseg tall" role="radiogroup" aria-label={t('a.ev.size')} title={t('a.ev.sizeTip')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(!small())} class={{ on: !small() }} onClick={() => { setSmall(false); remember(); }}><b>1080</b><small>{portrait() ? '1080×1920' : '1920×1080'}</small></button>
                <button role="radio" aria-checked={ck(small())} class={{ on: small() }} onClick={() => { setSmall(true); remember(); }}><b>720</b><small>{portrait() ? '720×1280' : '1280×720'}</small></button>
              </div>
              <div class="exseg tall" role="radiogroup" aria-label={t('a.ev.fps')} title={t('a.ev.fpsTip')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(fps() === 30)} class={{ on: fps() === 30 }} onClick={() => { setFps(30); remember(); }}><b>30</b><small>fps</small></button>
                <button role="radio" aria-checked={ck(fps() === 60)} class={{ on: fps() === 60 }} onClick={() => { setFps(60); remember(); }}><b>60</b><small>fps</small></button>
              </div>
              <div class="exseg tall" role="radiogroup" aria-label={t('a.ev.vformat')} title={t('a.ev.formatTip')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(container() === 'webm')} class={{ on: container() === 'webm' }} title={t('a.ev.webmTip')} onClick={() => { setContainer('webm'); remember(); }}><b>WebM</b><small>VP9</small></button>
                <button role="radio" aria-checked={ck(container() === 'mp4')} class={{ on: container() === 'mp4' }} title={t('a.ev.mp4Tip')} onClick={() => { setContainer('mp4'); remember(); }}><b>MP4</b><small>H.264</small></button>
              </div>
            </div>

            <div class="expair evpair">
              <div class="exseg" role="radiogroup" aria-label={t('a.ev.quality')} title={t('a.ev.qualityTip')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(quality() === 'small')} class={{ on: quality() === 'small' }} onClick={() => { setQuality('small'); remember(); }}>{t('a.ev.qSmall')}</button>
                <button role="radio" aria-checked={ck(quality() === 'balanced')} class={{ on: quality() === 'balanced' }} onClick={() => { setQuality('balanced'); remember(); }}>{t('a.ev.qBalanced')}</button>
                <button role="radio" aria-checked={ck(quality() === 'high')} class={{ on: quality() === 'high' }} onClick={() => { setQuality('high'); remember(); }}>{t('a.ev.qHigh')}</button>
              </div>
              <div class="exseg" role="radiogroup" aria-label={t('a.ex.tail')} onKeyDown={radioKeys}>
                <button role="radio" aria-checked={ck(tailMode() === 'cut')} class={{ on: tailMode() === 'cut' }} title={t('a.ex.cutTip')}
                  onClick={() => { setTailMode('cut'); remember(); }}>{t('a.ex.cut')}</button>
                <button role="radio" aria-checked={ck(tailMode() === 'auto')} class={{ on: tailMode() === 'auto' }} title={t('a.ex.tailTip')}
                  onClick={() => { setTailMode('auto'); remember(); }}>{t('a.ex.auto')}</button>
              </div>
            </div>

            <button class={['exmore', { open: more() }]} aria-expanded={ck(more())} onClick={() => setMore(!more())}><i />{t('a.ex.more')}</button>
            <Show when={more()}>
              <div class="exmorebox">
                <div class="exseg" role="radiogroup" aria-label={t('a.ex.rate')} title={t('a.ex.rateTip')}>
                  {RATES.map((r, i) => (
                    <button role="radio" aria-checked={ck(rateI() === i)} class={{ on: rateI() === i }} onClick={() => { setRateI(i); remember(); }}>{r === 48000 ? '48 kHz' : '44.1 kHz'}</button>
                  ))}
                </div>
              </div>
            </Show>

            <Show when={songEmpty()}>
              <div class="note err row exnote">
                <span>{pat() ? t('a.ex.songEmpty') : t('a.ex.songEmptyNoPat')}</span>
                <Show when={pat()}><button class="smallbtn" onClick={() => setKind('pattern')}>{t('a.ex.usePattern', { name: pat()!.name })}</button></Show>
              </div>
            </Show>
            <Show when={err()}><div class="note err"><DemoMessage text={err()} /></div></Show>
          </div>
          <div class="dlgfoot exfoot">
            <span class="exfile mono" title={vName()}>{vName()}</span>
            <span class="mono exsize">≈ {fmtBytes(bytes())}</span>
            <button class="smallbtn" onClick={cancel}>{t('a.ex.cancel')}</button>
            <button class="smallbtn primary" data-autofocus disabled={songEmpty()} onClick={() => void start()}>{t('a.ex.go')}</button>
          </div>
        </Show>
      </div>
    </div>
  );
}

