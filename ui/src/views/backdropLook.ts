// Labels, texts and options the backdrop scenes draw with, shared by the live backdrop and the picker.
import { t } from '../lib/i18n';
import { BACKDROP_SCENES, prefs, type BackdropStyle } from '../state/prefs';
import { keyName } from '../state/songKey';
import type * as Sc from './backdropScenes';

export function backdropLabel(style: BackdropStyle): string {
  return t(`d.set.backdrop.${style}`);
}

export const isScene = (s: BackdropStyle): s is Sc.SceneId => (BACKDROP_SCENES as readonly string[]).includes(s);

/** The texts scenes draw (resolved once per language / key change, never per frame). */
export function sceneText(key: { root: number; scale: number; none: boolean }): Sc.SceneText {
  return {
    bar: (n, total) => t('d.set.backdrop.bar', { n, total }),
    noKey: t('d.set.backdrop.noKey'),
    keyName: key.none ? '' : keyName(key),
    empty: t('d.set.backdrop.songmap.empty'),
    front: t('d.set.backdrop.stage.front'),
    back: t('d.set.backdrop.stage.back'),
  };
}

export function sceneOpts(): Sc.SceneOpts {
  const p = prefs();
  return { intensity: p.backdropIntensity, trackColors: p.backdropColors === 'tracks', info: p.backdropInfo };
}

export const fmtTime = (sec: number) => { const s = Math.max(0, Math.round(sec)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };

