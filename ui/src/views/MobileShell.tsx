// The browser demo on a phone (state/mobile.ts): a transport bar and the Channel Rack filling
// the screen, sideways. The rack is the desktop one, docked; the other panels, windows and the
// menus' desktop-only commands stay out of this view.
import { Show } from 'solid-js';
import { effect } from '../lib/reactive';
import { t } from '../lib/i18n';
import * as A from '../state/actions';
import { commit } from '../state/edit';
import { curPat, newPattern, openRack } from '../state/pattern';
import { S } from '../state/store';
import { U } from '../state/ui';
import { clamp } from '../lib/format';
import { ChannelRack } from './ChannelRack';

export function MobileShell() {
  // the rack is the view: it comes back if anything closed it
  effect(() => { if (curPat() && !U.rackWin) openRack(); });
  const bpm = (d: number) => void commit([{ op: 'setBpm', bpm: clamp(Math.round(S.project.bpm) + d, 20, 999) }], 'Tempo');
  return (
    <div class="mobshell" data-testid="mobile-shell">
      <div class="mobbar">
        <button class={['mobbtn', { play: U.playing || U.patPlaying }]} data-act="play" aria-label={t('a.tb.playSong')} onClick={() => void A.togglePlay()}>
          <svg width="16" height="16" viewBox="0 0 14 14"><path d="M3 1.5v11l9-5.5z" fill="currentColor" /></svg>
        </button>
        <button class="mobbtn" aria-label={t('a.tb.stopTip')} onClick={() => void A.stop(!(U.playing || U.patPlaying))}>
          <svg width="14" height="14" viewBox="0 0 12 12"><rect x="1" y="1" width="10" height="10" rx="1" fill="currentColor" /></svg>
        </button>
        <div class="mobbpm">
          <button class="mobbtn" aria-label={t('d.web.mobile.slower')} onClick={() => bpm(-1)}>−</button>
          <span class="bpm" aria-label="BPM">{S.project.bpm.toFixed(0)}<small>BPM</small></span>
          <button class="mobbtn" aria-label={t('d.web.mobile.faster')} onClick={() => bpm(1)}>+</button>
        </div>
      </div>
      <div class="mobbody">
        <Show when={curPat()} fallback={
          <div class="mobempty"><p>{t('b.dk.noPattern')}</p><button class="smallbtn primary" onClick={() => { newPattern(); openRack(); }}>{t('b.dk.newPattern')}</button></div>
        }>
          <ChannelRack z={0} docked />
        </Show>
      </div>
      <div class="mobturn" role="status">{t('d.web.mobile.rotate')}</div>
    </div>
  );
}
