// Commands on several Playlist tracks, mixer inserts or Channel Rack channels at once. Each is one
// undo step; the menus are in views/bulkMenus.ts, the planning in lib/bulk.ts.
import type { Channel, Id, Insert, Op, Track } from '../api/types';
import { VOL_UNITY } from '../api/types';
import { planGroupTracks, unusedChannels, unusedInserts, unusedTracks } from '../lib/bulk';
import { t } from '../lib/i18n';
import { linkedNames, type Named } from '../lib/linkedNames';
import { rangeSelect, routeNewChannels, toggleSelect, trackInsertsOf } from '../lib/mixer';
import { canSend, sendsOf, toMaster } from '../lib/routing';
import { closePlug, insertOp, reorderTracks, selectedInserts, trackOp } from './actions';
import { commit } from './edit';
import { chanById, channels, chanOp, selectChannel, selectedChannels } from './pattern';
import { allocId, insName, mixerInserts, patchBus, publicChannels, rawOf, S } from './store';
import { say, setU, U } from './ui';

const real = (ops: (Op | null)[]) => ops.filter((o): o is Op => !!o);
const routedTo = (n: number, id: Id) => {
  const m = S.project.inserts.find(x => x.id === id);
  say(t('a.bk.routed', { n, to: m ? insName(m) : 'Master' }));
};

// ---------- Playlist tracks ----------
/** The selected tracks, as lane indices from the top. */
export function selectedTracks(): number[] {
  const sel = new Set(U.trackSel);
  return S.project.tracks.flatMap((x, i) => (sel.has(x.id) ? [i] : []));
}
/** A press on a track header: plain clears the selection, Shift takes the range, Ctrl adds or removes. True when it selected. */
export function pressTrack(id: Id, e: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }): boolean {
  const ids = S.project.tracks.map(x => x.id);
  const cur = U.trackSel.filter(x => ids.includes(x));
  if (e.shiftKey) {
    const from = [U.trackAnchor, cur[0]].find(x => x != null && ids.includes(x)) ?? id;
    setU({ trackSel: rangeSelect(ids, from, id), trackAnchor: from });
  } else if (e.ctrlKey || e.metaKey) setU({ trackSel: toggleSelect(cur, null, id), trackAnchor: id });
  else { setU('trackAnchor', id); if (U.trackSel.length) setU('trackSel', []); return false; }
  say(t('a.bk.sel', { n: U.trackSel.length }));
  return true;
}
const putTracks = (lanes: readonly number[], patch: (x: Track, k: number) => Partial<Track>, label: string) =>
  commit(real(lanes.map((i, k) => trackOp(i, patch(S.project.tracks[i], k)))), label);
export const colorTracks = (lanes: readonly number[], colors: readonly string[]) =>
  putTracks(lanes, (_, k) => ({ color: colors[k % colors.length] }), t('a.pl.trackColor'));
export const muteTracks = (lanes: readonly number[], muted: boolean) =>
  putTracks(lanes, () => (muted ? { muted, solo: false } : { muted }), 'Mute');
/** An Instrument track and its channel share one insert: they are routed together (engine `sync_instrument_tracks`). */
const linkedChannels = (lanes: readonly number[]) => lanes.flatMap(i => { const c = chanById(S.project.tracks[i].instrumentChannel ?? -1); return c ? [c] : []; });
const linkedLanes = (cs: readonly Channel[]) => S.project.tracks.flatMap((x, i) => (cs.some(c => c.id === x.instrumentChannel) ? [i] : []));
/** An instrument link needs a non-Master insert not claimed by another link. Recheck on
 *  commit as well as when opening the menu: routing the whole selection must be atomic. */
function allowedRoutes(linked: readonly number[]) {
  if (!linked.length) return (_id: Id) => true;
  const taken = new Set(S.project.tracks.flatMap((t, i) => t.instrumentChannel != null && i !== linked[0] ? [t.insert] : []));
  return (id: Id) => linked.length === 1 && id !== 0 && !taken.has(id);
}
export const trackRoutes = (lanes: readonly number[]) => allowedRoutes(lanes.filter(i => S.project.tracks[i].instrumentChannel != null));
export const channelRoutes = (cs: readonly Channel[]) => allowedRoutes(linkedLanes(cs));
/** Whether a track or channel already has an insert that carries nothing else. */
const ownsInsert = (what: Named) => !!linkedNames(rawOf(S.project), what).insert?.id;
/** What *Each to its own insert* did, and how many it left as they were. */
const sayOwn = (n: number, left: number) => say([n ? t('a.bk.ownDone', { n }) : '', left ? t('a.bk.ownLeft', { n: left }) : ''].filter(Boolean).join(' · '));
export function routeTracks(lanes: readonly number[], insert: Id) {
  if (!trackRoutes(lanes)(insert)) return say(t('a.bk.keepLink'));
  commit(real([...lanes.map(i => trackOp(i, { insert })), ...linkedChannels(lanes).map(c => chanOp(c, { insert }))]), 'Routing');
  routedTo(lanes.length, insert);
}
/** Every selected track into a mixer insert of its own (free ones first), playing on into what it played
 *  into before. One that already has an insert to itself (an Instrument track always does) keeps it. */
export function routeTracksOwn(all: readonly number[]) {
  const lanes = all.filter(i => S.project.tracks[i].instrumentChannel == null && !ownsInsert({ kind: 'track', id: S.project.tracks[i].id }));
  const ts = lanes.map(i => S.project.tracks[i]), plan = routeNewChannels(rawOf(S.project), ts, allocId);
  commit(real([
    ...plan.inserts.map((insert, k): Op => ({ op: 'putInsert', insert: { ...insert, ...onward(ts[k].insert) } })),
    ...lanes.map((i, k) => trackOp(i, { insert: plan.ids[k] })),
  ]), 'Routing');
  sayOwn(lanes.length, all.length - lanes.length);
}
export function groupTracks(lanes: readonly number[]) {
  const ts = rawOf(S.project).tracks, plan = planGroupTracks(ts, lanes);
  if (plan) reorderTracks(plan, t('a.bk.grouped', { n: lanes.length, name: ts[Math.min(...lanes)].name }), t('a.pl.groupTrackOp'));
}
export function deleteTracks(lanes: readonly number[]) {
  if (lanes.length >= S.project.tracks.length) return say(t('a.bk.lastTrack'));
  commit(lanes.map(i => ({ op: 'removeTrack', id: S.project.tracks[i].id }) as Op), t('a.bk.delete', { n: lanes.length }));
  setU('trackSel', []);
  say(t('a.bk.deleted', { n: lanes.length }));
}
export const emptyTracks = () => unusedTracks(rawOf(S.project));
export function selectTracks(ids: Id[]) { setU('trackSel', ids); say(t('a.bk.sel', { n: ids.length })); }

// ---------- mixer inserts ----------
/** An insert's output: into `id` instead of the Master (`id` = Master: as a new insert is). */
const onward = (id: Id | null | undefined): Partial<Insert> =>
  (id && S.project.inserts.some(m => m.id === id) ? { master: false, sends: [{ to: id, gain: 1 }] } : {});
export const colorInserts = (ids: readonly Id[], color: string) => commit(real(ids.map(id => insertOp(id, { color }))), t('c.mix.undoColor'));
export const muteInserts = (ids: readonly Id[], muted: boolean) =>
  commit(real(ids.map(id => insertOp(id, muted ? { muted, solo: false } : { muted }))), 'Mute');
export const resetInserts = (ids: readonly Id[]) => commit(real(ids.map(id => insertOp(id, { vol: VOL_UNITY, pan: 0 }))), t('c.mix.undoReset'));
/** Those of `ids` that play into the Master: the ones whose output a bus takes over (one that already plays into another insert stays with it). */
const outputs = (ids: readonly Id[]) => S.project.inserts.filter(m => m.id !== 0 && ids.includes(m.id) && toMaster(m));
const into = (m: Insert, to: Id) => insertOp(m.id, { master: false, sends: [...sendsOf(m).filter(s => s.to !== to).map(s => ({ to: s.to, gain: s.gain })), { to, gain: 1 }] });
/** Whether the selected strips can play into `to` instead of the Master (no loop, and not one of them). */
export const canBus = (ids: readonly Id[], to: Id) => {
  const ms = outputs(ids);
  return !!ms.length && !ids.includes(to) && ms.every(m => canSend(S.project, m.id, to) || sendsOf(m).some(s => s.to === to));
};
export const hasOutputs = (ids: readonly Id[]) => outputs(ids).length > 0;
export function busInserts(ids: readonly Id[], to: Id) {
  const ms = outputs(ids);
  commit(real(ms.map(m => into(m, to))), t('c.rt.undoSend'));
  routedTo(ms.length, to);
}
/** The selected strips play into a new insert instead of the Master. */
export function newBus(ids: readonly Id[], name: string) {
  const ms = outputs(ids), id = allocId();
  commit([{ op: 'putInsert', insert: { id, name, color: ms[0].color, vol: VOL_UNITY, pan: 0, muted: false, solo: false, fx: [] } },
    ...real(ms.map(m => into(m, id)))], t('a.bk.newBus'));
  setU({ mixSel: id, fxSel: null, mixMulti: [] });
  routedTo(ms.length, id);
}
export function deleteInserts(ids: readonly Id[]) {
  const ms = S.project.inserts.filter(m => m.id !== 0 && ids.includes(m.id));
  for (const m of ms) for (const f of m.fx) closePlug(f.id);
  commit(ms.map(m => ({ op: 'removeInsert', id: m.id }) as Op), t('a.bk.delete', { n: ms.length }));
  setU({ mixSel: 0, fxSel: null, mixMulti: [] });
  say(t('a.bk.deleted', { n: ms.length }));
}
export function idleInserts(): Id[] {
  const shown = new Set(mixerInserts().map(m => m.id));
  return unusedInserts(rawOf(S.project)).filter(id => shown.has(id));
}
export function selectInserts(ids: Id[]) {
  setU({ mixSel: ids[0], fxSel: null, mixMulti: ids.length > 1 ? ids : [] });
  say(t('d.act.stripsSel', { n: selectedInserts().length }));
}

// ---------- Channel Rack channels ----------
const putChans = (cs: readonly Channel[], patch: (c: Channel) => Partial<Channel>, label: string) => commit(cs.map(c => chanOp(c, patch(c))), label);
export const colorChannels = (cs: readonly Channel[], color: string) => putChans(cs, () => ({ color }), t('b.pe.chColor'));
export const muteChannels = (cs: readonly Channel[], mute: boolean) => putChans(cs, () => (mute ? { mute, solo: false } : { mute }), 'Mute');
export function groupChannels(cs: readonly Channel[], group: string | undefined) {
  putChans(cs, () => ({ group }), t('b.rk.groupSetGest'));
  const name = t('a.bk.channels', { n: cs.length });
  say(group ? t('b.rk.groupJoined', { name, group }) : t('b.rk.groupLeft', { name }));
}
/** A Patcher's inner instruments play into its bus: their routing is the Patcher's. */
export const routable = (cs: readonly Channel[]) => cs.every(c => patchBus(c) == null);
export function routeChannels(cs: readonly Channel[], insert: Id) {
  if (!channelRoutes(cs)(insert)) return say(t('a.bk.keepLink'));
  commit(real([...linkedLanes(cs).map(i => trackOp(i, { insert })), ...cs.map(c => chanOp(c, { insert }))]), t('c.mv.undoRoute'));
  routedTo(cs.length, insert);
}
/** Every channel into a mixer insert of its own (free ones first), playing on into what it played into before.
 *  One that already has an insert to itself keeps it; so does one heard through several tracks' inserts, which no single insert can stand for. */
export function routeChannelsOwn(all: readonly Channel[]) {
  const p = rawOf(S.project);
  const cs = all.filter(c => !linkedLanes([c]).length && !(c.insert != null && ownsInsert({ kind: 'channel', id: c.id }))
    && (c.insert != null || trackInsertsOf(p, c.id).length <= 1));
  const plan = routeNewChannels(p, cs, allocId), before = (c: Channel) => c.insert ?? trackInsertsOf(p, c.id)[0] ?? 0;
  commit([...plan.inserts.map((insert, k): Op => ({ op: 'putInsert', insert: { ...insert, ...onward(before(cs[k])) } })),
    ...cs.map((c, k) => chanOp(c, { insert: plan.ids[k] }))], t('c.mv.undoRoute'));
  sayOwn(cs.length, all.length - cs.length);
}
export function deleteChannels(cs: readonly Channel[]) {
  const n = cs.length;
  commit(cs.map(c => ({ op: 'removeChannel', id: c.id }) as Op), t('a.bk.delete', { n }));
  setU('chSel', []);
  if (U.selCh == null || !chanById(U.selCh)) setU('selCh', channels()[0]?.id ?? null);
  say(t('a.bk.deleted', { n }));
}
export const idleChannels = () => unusedChannels(rawOf(S.project), publicChannels());
export function selectChannels(ids: Id[]) {
  selectChannel(ids[0]);
  setU('chSel', ids.length > 1 ? ids : []);
  say(t('a.bk.sel', { n: selectedChannels().length }));
}
