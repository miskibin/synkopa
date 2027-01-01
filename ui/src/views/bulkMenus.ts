// The right-click menus of several selected Playlist tracks, mixer strips or Channel Rack channels
// (state/bulk.ts has the commands), and the "Select unused" row of the single-item menus.
import type { Channel, Id } from '../api/types';
import { t } from '../lib/i18n';
import { cleanGroup, rackGroups } from '../lib/rackGroups';
import { gradientInserts, selectedInserts } from '../state/actions';
import * as B from '../state/bulk';
import { channels, gradientChannels, selectedChannels } from '../state/pattern';
import { insName, mixerInserts, S } from '../state/store';
import { openGradient, openMenu, openRename, setU, U, type MenuItem } from '../state/ui';

const sep: MenuItem = { t: 'sep' };
const item = (label: string, act: () => void, more: Partial<Extract<MenuItem, { t: 'item' }>> = {}): MenuItem => ({ t: 'item', label, act, ...more });
const gradient = (x: number, y: number, colors: string[], put: (cols: string[]) => void) =>
  item(t('a.ui.gradient'), () => openGradient(x, y, colors[0] || '#4f8ef7', colors[colors.length - 1] || '#e05a8a', colors.length, put));
const muteItem = (allMuted: boolean, put: (muted: boolean) => void) => item(t(allMuted ? 'a.pl.unmute' : 'a.pl.mute'), () => put(!allMuted));
const del = (n: number, act: () => void, more = {}) => item(t('a.bk.delete', { n }), act, { danger: true, ...more });
/** "Select unused", greyed when everything is used. */
const unused = (ids: Id[], tip: string, pick: (ids: Id[]) => void) =>
  item(t('a.bk.unused'), () => pick(ids), { title: ids.length ? tip : t('a.bk.noneUnused'), disabled: !ids.length, kbd: ids.length ? String(ids.length) : undefined });

export const unusedTracksItem = () => unused(B.emptyTracks(), t('a.bk.unusedTracks'), B.selectTracks);
export const unusedInsertsItem = () => unused(B.idleInserts(), t('a.bk.unusedInserts'), B.selectInserts);
export const unusedChannelsItem = () => unused(B.idleChannels(), t('a.bk.unusedChannels'), B.selectChannels);

const routeItem = (label: string, act: () => void, checked: boolean, allowed: boolean) =>
  item(label, act, { checked, disabled: !allowed, title: allowed ? undefined : t('a.bk.keepLink') });

/** The menu for the selected tracks when track `i` is one of several; false = the track's own menu. */
export function tracksMenu(x: number, y: number, i: number): boolean {
  const sel = B.selectedTracks(), n = sel.length;
  if (n < 2 || !sel.includes(i)) return false;
  const allowed = B.trackRoutes(sel);
  const ts = sel.map(k => S.project.tracks[k]), all = n >= S.project.tracks.length;
  openMenu(x, y, [
    { t: 'title', label: t('a.bk.tracks', { n }) },
    { t: 'swatches', current: ts[0].color, pick: col => B.colorTracks(sel, [col]) },
    gradient(x, y, ts.map(v => v.color), cols => B.colorTracks(sel, cols)),
    sep,
    muteItem(ts.every(v => v.muted), m => B.muteTracks(sel, m)),
    { t: 'sub', label: t('a.pl.routeItem'), items: [
      item(t('a.bk.own'), () => B.routeTracksOwn(sel)), sep,
      ...mixerInserts().map(m => routeItem(insName(m), () => B.routeTracks(sel, m.id), ts.every(v => (v.insert ?? 0) === m.id), allowed(m.id))),
    ] },
    item(t('a.bk.group'), () => B.groupTracks(sel), { title: t('a.bk.groupTip') }),
    item(t('a.pl.selTrackClips'), () => setU('sel', S.project.clips.filter(c => sel.includes(c.track)).map(c => c.id))),
    sep,
    unusedTracksItem(),
    del(n, () => B.deleteTracks(sel), all ? { disabled: true, title: t('a.bk.lastTrack') } : {}),
  ], 330);
  return true;
}

/** The same for mixer strips. */
export function insertsMenu(x: number, y: number, id: Id): boolean {
  const ids = selectedInserts(), ms = mixerInserts().filter(m => ids.includes(m.id)), n = ms.length;
  if (n < 2 || !ids.includes(id)) return false;
  const order = ms.map(m => m.id), gone = ms.filter(m => m.id !== 0).length, out = B.hasOutputs(order);
  openMenu(x, y, [
    { t: 'title', label: t('a.bk.inserts', { n }) },
    { t: 'swatches', current: ms[0].color, pick: col => B.colorInserts(order, col) },
    gradient(x, y, ms.map(m => m.color), cols => gradientInserts(order, cols)),
    sep,
    muteItem(ms.every(m => m.muted), m => B.muteInserts(order, m)),
    item(t('c.mix.resetVolPan'), () => B.resetInserts(order)),
    { t: 'sub', label: t('a.bk.out'), items: [
      item(t('a.bk.newBus'), () => openRename(x, y, 'Bus', v => B.newBus(order, v.trim() || 'Bus'), t('a.bk.newBus')), { disabled: !out, title: t(out ? 'a.bk.busTip' : 'a.bk.noOut') }),
      sep,
      ...mixerInserts().filter(m => m.id !== 0 && !ids.includes(m.id)).map(m => item(insName(m), () => B.busInserts(order, m.id), { disabled: !B.canBus(order, m.id) })),
    ] },
    sep,
    unusedInsertsItem(),
    del(gone, () => B.deleteInserts(order)),
  ], 300);
  return true;
}

/** The same for Channel Rack channels. */
export function channelsMenu(x: number, y: number, c: Channel): boolean {
  const cs = selectedChannels(), n = cs.length;
  if (n < 2 || !cs.some(v => v.id === c.id)) return false;
  const allowed = B.channelRoutes(cs);
  const free = B.routable(cs), groups = rackGroups(channels());
  openMenu(x, y, [
    { t: 'title', label: t('a.bk.channels', { n }) },
    { t: 'swatches', current: cs[0].color, pick: col => B.colorChannels(cs, col) },
    gradient(x, y, cs.map(v => v.color), cols => gradientChannels(cs.map(v => v.id), cols)),
    sep,
    muteItem(cs.every(v => v.mute), m => B.muteChannels(cs, m)),
    ...(free ? [{ t: 'sub', label: t('a.pl.routeItem'), items: [
      item(t('a.bk.own'), () => B.routeChannelsOwn(cs)), sep,
      ...mixerInserts().map(m => routeItem(insName(m), () => B.routeChannels(cs, m.id), cs.every(v => v.insert === m.id), allowed(m.id))),
    ] } as MenuItem] : []),
    { t: 'sub', label: t('b.rk.groupMenu'), items: [
      ...groups.map(g => item(g.name, () => B.groupChannels(cs, g.name), { checked: cs.every(v => v.group === g.name) })),
      ...(groups.length ? [sep] : []),
      item(t('b.rk.groupNew'), () => openRename(x, y, '', v => { const g = cleanGroup(v); if (g) B.groupChannels(cs, g); }, t('b.rk.groupNewTitle'))),
      item(t('b.rk.groupClear'), () => B.groupChannels(cs, undefined), { disabled: !cs.some(v => v.group) }),
    ] },
    sep,
    unusedChannelsItem(),
    del(n, () => B.deleteChannels(cs)),
  ], 330);
  return true;
}

/** Whether a track header is drawn selected. */
export const trackSelected = (id: Id) => U.trackSel.includes(id);
