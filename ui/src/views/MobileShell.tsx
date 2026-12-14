// The browser demo on a phone (state/mobile.ts): a bar (panel tabs, PAT / SONG, transport, tempo)
// over one panel at a time, sideways: the Channel Rack, the Playlist or the Mixer. They are the
// desktop panels, docked into the whole screen; the Piano roll, Browser, menus and windows stay out.
import { Match, Show, Switch } from 'solid-js';
import { effect } from '../lib/reactive';
import { t } from '../lib/i18n';
import * as A from '../state/actions';
import { commit } from '../state/edit';
import { curPat, newPattern, openRack, patMode } from '../state/pattern';
import { mobileTab, setMobileTab, type MobileTab } from '../state/mobile';
import { S } from '../state/store';
import { setU, U } from '../state/ui';
import { clamp } from '../lib/format';
import { PanelBoundary } from '../ui/PanelBoundary';
import { ChannelRack } from './ChannelRack';
import { MixDockPane } from './Mixer';
import { Playlist } from './Playlist';

const TABS: [MobileTab, 'a.mn.rack' | 'd.ui.pn.playlist' | 'a.mn.mixer'][] = [['rack', 'a.mn.rack'], ['list', 'd.ui.pn.playlist'], ['mix', 'a.mn.mixer']];

export function MobileShell() {
  // the rack is its tab: it comes back if anything closed it; the docked Mixer is never the collapsed bar
  effect(() => { if (mobileTab() === 'rack' && curPat() && !U.rackWin) openRack(); });
  effect(() => { if (mobileTab() === 'mix' && U.mixMin) setU('mixMin', false); });
  const bpm = (d: number) => void commit([{ op: 'setBpm', bpm: clamp(Math.round(S.project.bpm) + d, 20, 999) }], 'Tempo');
  return (
    <div class="mobshell" data-testid="mobile-shell">
      <div class="mobbar">
        <div class="mobtabs" role="tablist">
          {TABS.map(([id, label]) => (
            <button role="tab" class="mobtab" aria-selected={mobileTab() === id ? 'true' : 'false'} onClick={() => setMobileTab(id)}>{t(label)}</button>
          ))}
        </div>
        <div class="mobmode" title={t('a.tb.patSongTip')}>
          <button class={['pat', { on: patMode() }]} aria-pressed={patMode() ? 'true' : 'false'} onClick={() => A.switchMode(true)}>PAT</button>
          <button class={['song', { on: !patMode() }]} aria-pressed={!patMode() ? 'true' : 'false'} onClick={() => A.switchMode(false)}>SONG</button>
        </div>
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
        <Switch>
          <Match when={mobileTab() === 'rack'}>
            <Show when={curPat()} fallback={
              <div class="mobempty"><p>{t('b.dk.noPattern')}</p><button class="smallbtn primary" onClick={() => { newPattern(); openRack(); }}>{t('b.dk.newPattern')}</button></div>
            }>
              <ChannelRack z={0} docked />
            </Show>
          </Match>
          <Match when={mobileTab() === 'list'}><div class="workrow"><PanelBoundary name={t('d.ui.pn.playlist')}><Playlist /></PanelBoundary></div></Match>
          <Match when={mobileTab() === 'mix'}><div class="workrow"><PanelBoundary name={t('a.mn.mixer')}><MixDockPane /></PanelBoundary></div></Match>
        </Switch>
      </div>
      <div class="mobturn" role="status">{t('d.web.mobile.rotate')}</div>
    </div>
  );
}
