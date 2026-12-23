// The workspace background picker: a gallery of every style (scene thumbnails are drawn by the
// same renderers as the live backdrop, from the open project) and the look controls (colours,
// intensity, song info, react to music, photo). One component, used in Settings → Look and in the
// backdrop's own popover, so both stay the same feature.
import { For, Show } from 'solid-js';
import { effect, onCleanup, onMount } from '../lib/reactive';
import { t } from '../lib/i18n';
import { BACKDROP_INTENSITY, BACKDROP_SCENES, BACKDROP_STYLES, prefs, setPref, type BackdropStyle } from '../state/prefs';
import { backdropImage, pickBackdropImage, setBackdropImage } from '../state/backdropImage';
import { songKey } from '../state/songKey';
import { arrVersion, projVersion, rawOf, S } from '../state/store';
import { say } from '../state/ui';
import { DARK, T, theme, themeVersion } from '../ui/theme';
import { radioKeys } from '../ui/radioKeys';
import * as Sc from './backdropScenes';
import { STILL_STYLES, backdropLabel, isCalm, isScene, sceneOpts, sceneText, setCalm } from './backdropLook';

const VW = 480, VH = 270;

/** How an exported video draws a scene: on its dark background or its dimmed cover art, with its
 *  accent (and lighter highlight), in the project's colours or all in the accent. */
export interface VideoLook { accent: string; hi: string; project: boolean; cover?: HTMLImageElement | null }

let lookEpoch = 0;

/** The video's background under a thumbnail drawn in its look: as the renderer draws it, the
 *  cover art centre-cropped and dimmed, or its dark gradient. */
function videoBackground(g: CanvasRenderingContext2D, cover: HTMLImageElement | null | undefined) {
  if (cover && cover.naturalWidth) {
    const k = Math.max(VW / cover.naturalWidth, VH / cover.naturalHeight);
    const w = cover.naturalWidth * k, h = cover.naturalHeight * k;
    g.drawImage(cover, (VW - w) / 2, (VH - h) / 2, w, h);
    g.fillStyle = 'rgba(15,17,21,0.68)'; g.fillRect(0, 0, VW, VH);
    return;
  }
  const grad = g.createLinearGradient(0, 0, 0, VH);
  grad.addColorStop(0, '#0f1115'); grad.addColorStop(1, '#070809');
  g.fillStyle = grad; g.fillRect(0, 0, VW, VH);
}

/** A scene drawn once from the open project. With `look`, it is drawn the way the video export
 *  draws it (dark, in the video's accent) instead of in the app's theme and backdrop options. */
export function SceneThumb(p: { id: Sc.SceneId; look?: () => VideoLook }) {
  let cv: HTMLCanvasElement | undefined;
  const draw = () => {
    if (!cv) return;
    const look = p.look?.();
    // the scenes read the theme tokens at draw time: swap in the video's for this one draw
    // (and a unique epoch, so caches keyed on the theme never mix the two looks)
    const saved = look ? { ...T } : null;
    const { light, epoch } = theme;
    if (look) {
      Object.assign(T, DARK, { blue: look.accent, blueHi: look.hi }, look.project ? {} : { green: look.accent, amber: look.hi });
      theme.light = false; theme.epoch = --lookEpoch;
    }
    try { drawScene(look); } finally { if (saved) { Object.assign(T, saved); theme.light = light; theme.epoch = epoch; } }
  };
  const drawScene = (look: VideoLook | undefined) => {
    if (!cv) return;
    const proj = rawOf(S.project);
    const k = songKey();
    const key = { root: k.root, scale: k.scale, none: k.from === 'none' };
    const idx = Sc.buildSongIndex(proj);
    const L = Sc.previewLive(proj, idx, key);
    const s = new Sc.SceneState();
    const o = look ? { intensity: 1, trackColors: look.project, info: true } : sceneOpts();
    const ctx: Sc.SceneCtx = {
      hz: { bpm: proj.bpm, key: key.none ? '' : sceneText(key).keyName, sec: 20, total: idx.n ? Sc.secOf(idx, idx.len) : 0 },
      p: proj, idx, bands: Sc.insertBands(proj), key, s, L, o, tx: sceneText(key), phase: 1.2,
      sch: { bpm: `${Math.round(proj.bpm)} BPM`, pattern: 'P.01', time: 'T 0:20', tracks: `TRK ${String(proj.tracks.length).padStart(2, '0')}`, bar: String(Math.floor(L.beat / 4) + 1).padStart(2, '0') },
    };
    const W = Math.max(1, cv.clientWidth), H = Math.max(1, cv.clientHeight);
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    cv.width = Math.round(W * dpr); cv.height = Math.round(H * dpr);
    const g = cv.getContext('2d');
    if (!g) return;
    g.setTransform((W * dpr) / VW, 0, 0, (H * dpr) / VH, 0, 0);
    if (look) videoBackground(g, look.cover);
    if (Sc.HAS_STATIC.has(p.id)) Sc.drawStatic(p.id, g, VW, VH, ctx);
    if (p.id === 'keys') {
      // the keys light what really sounds at the preview's place (the sample chord when nothing does)
      const chord = L.notes.slice();
      Sc.sampleNotes(L, idx, [], [], undefined, s.active, true);
      if (!L.notes.some(v => v > 0)) L.notes.set(chord);
    }
        if (p.id === 'horizon') Sc.horizonPreview(s);
    if (p.id === 'glyphs') for (let i = 0; i < 8; i++) { L.beat += 0.25; Sc.glyphsFeed(s, idx, L, o); s.tick(0.03); }
    Sc.drawOverlay(p.id, g, VW, VH, ctx);
  };
  // redrawn when the project, the theme, the key or the look options change (never per frame)
  effect(() => { arrVersion(); projVersion(); themeVersion(); prefs(); songKey(); p.look?.(); draw(); });
  onMount(draw);
  return <canvas ref={cv} aria-hidden="true" />;
}

function CssThumb(p: { id: BackdropStyle }) {
  return (
    <div class="bdthumb-css">
      <div class={['pl-backdrop', 'bd-' + p.id]} style={{ '--bd-int': String(prefs().backdropIntensity) }}>
        <Show when={p.id === 'aurora'}><div class="pl-backdrop-aurora" /></Show>
        <Show when={p.id === 'image' && backdropImage()}>{url => <div class="pl-backdrop-img" style={{ 'background-image': `url("${url()}")` }} />}</Show>
      </div>
      <Show when={p.id === 'image' && !backdropImage()}><span class="bdthumb-add" aria-hidden="true">+</span></Show>
    </div>
  );
}

function Tile(p: { id: BackdropStyle }) {
  const on = () => prefs().backdrop === p.id;
  const label = () => (p.id === 'image' && !backdropImage() ? t('d.set.backdrop.pick') : backdropLabel(p.id));
  return (
    <button type="button" role="radio" class={['bdtile', { on: on() }]} aria-checked={on() ? 'true' : 'false'} tabindex={on() ? 0 : -1}
      data-backdrop-tile={p.id} title={label()}
      onClick={() => {
        if (p.id === 'image' && !backdropImage()) { pickBackdropImage(); return; }
        if (on()) return;
        setPref('backdrop', p.id);
        say(t('d.set.backdrop.say', { name: backdropLabel(p.id) }));
      }}>
      <span class="bdtile-im">{isScene(p.id) ? <SceneThumb id={p.id} /> : <CssThumb id={p.id} />}</span>
      <span class="bdtile-nm">{label()}</span>
    </button>
  );
}

/** The gallery and the look controls. */
export function BackdropPicker() {
  const scene = () => isScene(prefs().backdrop);
  const still = () => STILL_STYLES.includes(prefs().backdrop);
  const presets = BACKDROP_STYLES.filter(s => !(BACKDROP_SCENES as readonly string[]).includes(s));
  return (
    <div class="bdpick">
      <div class="bdgroup" role="radiogroup" aria-label={t('d.set.backdrop')} onKeyDown={radioKeys}>
        <div class="bdglab">{t('d.set.backdrop.scenes')}</div>
        <div class="bdgrid"><For each={BACKDROP_SCENES}>{id => <Tile id={id} />}</For></div>
        <div class="bdglab">{t('d.set.backdrop.presets')}</div>
        <div class="bdgrid"><For each={presets}>{id => <Tile id={id} />}</For></div>
      </div>
      <div class="bdrows">
        <div class="bdrow" title={scene() ? t('d.set.backdrop.colors.tip') : t('d.set.backdrop.sceneOnly')}>
          <span>{t('d.set.backdrop.colors')}</span>
          <div class="seg2" role="radiogroup" aria-label={t('d.set.backdrop.colors')} onKeyDown={radioKeys}>
            <For each={['tracks', 'theme'] as const}>{c => (
              <button type="button" role="radio" disabled={!scene()} class={{ on: prefs().backdropColors === c }}
                aria-checked={prefs().backdropColors === c ? 'true' : 'false'}
                onClick={() => setPref('backdropColors', c)}>{t(`d.set.backdrop.colors.${c}`)}</button>
            )}</For>
          </div>
        </div>
        <label class="bdrow" title={t('d.set.backdrop.intensity.tip')}>
          <span>{t('d.set.backdrop.intensity')}</span>
          <input type="range" min={BACKDROP_INTENSITY.min} max={BACKDROP_INTENSITY.max} step={BACKDROP_INTENSITY.step}
            value={prefs().backdropIntensity} aria-valuetext={`${Math.round(prefs().backdropIntensity * 100)}%`}
            onInput={e => setPref('backdropIntensity', Math.round(+e.currentTarget.value * 10) / 10)} />
          <span class="bdval mono">{Math.round(prefs().backdropIntensity * 100)}%</span>
        </label>
        <div class="bdrow" title={scene() ? t('d.set.backdrop.info.tip') : t('d.set.backdrop.sceneOnly')}>
          <span>{t('d.set.backdrop.info')}</span>
          <button type="button" class="setswitch" role="switch" disabled={!scene() || Sc.FULL_PICTURE.has(prefs().backdrop)} aria-label={t('d.set.backdrop.info')}
            aria-checked={prefs().backdropInfo ? 'true' : 'false'} onClick={() => setPref('backdropInfo', !prefs().backdropInfo)} />
        </div>
        <div class="bdrow" title={still() ? t('d.set.backdrop.calm.still') : t('d.set.backdrop.calm.tip', { name: backdropLabel(prefs().backdrop) })}>
          <span>{t('d.set.backdrop.calm')}</span>
          <button type="button" class="setswitch" role="switch" disabled={still()} aria-label={t('d.set.backdrop.calm')}
            aria-checked={!still() && isCalm(prefs().backdrop) ? 'true' : 'false'} onClick={() => setCalm(prefs().backdrop, !isCalm(prefs().backdrop))} />
        </div>
        <div class="bdrow" title={t('d.set.backdropReact.tip')}>
          <span>{t('d.set.backdropReact')}</span>
          <button type="button" class="setswitch" role="switch" aria-label={t('d.set.backdropReact')}
            aria-checked={prefs().backdropReact ? 'true' : 'false'} onClick={() => setPref('backdropReact', !prefs().backdropReact)} />
        </div>
        <Show when={backdropImage()}>
          <div class="bdrow">
            <span>{t('d.set.backdrop.image')}</span>
            <span class="bdbtns">
              <button class="smallbtn" type="button" onClick={pickBackdropImage}>{t('d.set.backdrop.change')}</button>
              <button class="smallbtn" type="button" onClick={() => {
                setBackdropImage(null);
                if (prefs().backdrop === 'image') setPref('backdrop', 'dots');
                say(t('d.set.backdrop.cleared'));
              }}>{t('d.set.backdrop.clear')}</button>
            </span>
          </div>
        </Show>
      </div>
    </div>
  );
}

/** The picker floating over the backdrop: live preview behind it while you choose. */
export function BackdropPanel(p: { close: () => void }) {
  let el!: HTMLDivElement;
  onMount(() => {
    const away = (e: PointerEvent) => {
      const tgt = e.target as Element | null;
      if (!el.contains(tgt) && !tgt?.closest('.bd-gear')) p.close();
    };
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); p.close(); } };
    document.addEventListener('pointerdown', away, true);
    el.addEventListener('keydown', key);
    el.querySelector<HTMLElement>('.bdtile.on, .bdtile')?.focus();
    onCleanup(() => { document.removeEventListener('pointerdown', away, true); el.removeEventListener('keydown', key); });
  });
  return (
    <div ref={el} class="bdpanel" role="dialog" aria-label={t('d.set.backdrop')} onContextMenu={e => e.stopPropagation()}>
      <div class="bdpanel-hd">
        <span>{t('d.set.backdrop')}</span>
        <button type="button" aria-label={t('d.mm.close')} title={t('d.mm.close')} onClick={() => p.close()}>×</button>
      </div>
      <BackdropPicker />
    </div>
  );
}
