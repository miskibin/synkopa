// The Browser's Plugins tab (FL's Plugin database): Synkopa's own instruments and effects and every
// scanned plugin, to drag where they should play. An instrument dropped on the Playlist becomes a
// channel with a mixer insert and an empty pattern there; on the Channel Rack a new channel, or the
// row's instrument. An effect goes on a mixer strip, or on a rack row's insert. Double-click or
// Enter adds without dragging. What is listed, starred and counted is the pickers' (InstrumentPicker,
// FxPicker), so a favourite here is pinned there.
import { createMemo, For, Show } from 'solid-js';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { be, isWebDemo } from '../api/backend';
import type { Channel, CommunityDescriptor, Id, Op, PluginInfo } from '../api/types';
import { matchScore, type Prepared } from '../lib/fxSearch';
import { insertSound } from '../lib/fxSuggest';
import { t } from '../lib/i18n';
import { stepIndex } from '../lib/libraryView';
import { routeToFreeInsert, trackInsertsOf } from '../lib/mixer';
import { rackSampleDrop } from '../lib/rack';
import * as A from '../state/actions';
import { instrumentMemory, rememberInstrument } from '../state/instrumentUse';
import { addPicked, chanById, channels, chanOp, linkInstrument, placeInstrument, replaceChannel, type InstrumentPick } from '../state/pattern';
import { ensurePluginScan, pluginScan, runPluginScan } from '../state/pluginScan';
import { allocId, rawOf, S } from '../state/store';
import { openMenu, say, setU, U } from '../state/ui';
import { showChannelWindow } from './ChannelWindow';
import { dragGhost, markRow } from './browserDrag';
import { fxDoc, fxEntries, FxEntryIcon, fxMemory, type FxEntry } from './FxPicker';
import { instrumentDoc, instrumentEntries, InstrumentEntryIcon, instrumentKeys, type InstrumentEntry } from './InstrumentPicker';
import { addInstrument } from './patternShared';
import { barSpotAt } from './Playlist';

type Item = { id: string; name: string; note: string; why?: string } & ({ inst: InstrumentEntry; fx?: undefined } | { fx: FxEntry; inst?: undefined });
type Section = 'fav' | 'inst' | 'fx';
type Row = { y: number; h: number } & ({ head: Section; n: number; open: boolean; item?: undefined } | { item: Item; key: string; head?: undefined });

const HEAD_H = 26, ITEM_H = 24, OVERSCAN = 10;
const COLOR = { inst: '#9b7cf8', fx: '#47b8a8' };

const pickOf = (e: InstrumentEntry): InstrumentPick =>
  e.plugin ? { kind: 'plugin', plugin: e.plugin } : e.kind === 'synth' || e.kind === 'hybrid' ? { kind: e.kind, preset: null } : { kind: e.kind as 'keys' | 'musicbox' | 'resonator' };
const plugin = (i: Item): PluginInfo | undefined => (i.inst ?? i.fx).plugin;
const isFav = (i: Item) => (i.inst ? instrumentKeys(i.inst).some(k => instrumentMemory.pins().includes(k)) : fxMemory.pins().includes(i.fx.key));
const toggleFav = (i: Item) => (i.inst ? instrumentMemory.togglePin(instrumentKeys(i.inst), i.name) : fxMemory.togglePin(i.fx.key, i.name));

// ---------------------------------------------------------------- where a drop goes

type Target =
  | { to: 'replace' | 'before' | 'after'; channel: Channel; row: HTMLElement }
  | { to: 'channel' }
  | { to: 'header'; track: number; row: HTMLElement }
  | { to: 'playlist'; track: number; start: number; bar: number; len: number }
  | { to: 'insert'; id: Id; row: HTMLElement }
  | { to: 'chanInsert'; channel: Channel; id: Id | null; row: HTMLElement };

/** What is under the pointer for this item, or null where it cannot go. */
function targetAt(i: Item, x: number, y: number): Target | null {
  const el = document.elementFromPoint(x, y) as HTMLElement | null;
  const row = el?.closest<HTMLElement>('.rackwin [data-ch]') ?? undefined, channel = row ? chanById(Number(row.dataset.ch)) : undefined;
  const header = el?.closest<HTMLElement>('[data-track-header]');
  if (i.fx) {
    if (header) {
      const lane = S.project.tracks[Number(header.dataset.trackHeader)];
      return lane?.instrumentChannel != null ? { to: 'insert', id: lane.insert, row: header } : null;
    }
    const strip = el?.closest<HTMLElement>('[data-ins]');
    if (strip) return { to: 'insert', id: Number(strip.dataset.ins), row: strip };
    if (!row || !channel) return null;
    // a channel without an insert of its own gets one first: the effect is for this sound only
    return { to: 'chanInsert', channel, id: channel.insert || null, row };
  }
  if (row && channel) {
    const { top, height } = row.getBoundingClientRect();
    return { to: rackSampleDrop(y - top, height), channel, row };
  }
  if (el?.closest('.rackwin')) return { to: 'channel' };
  if (header) return { to: 'header', track: Number(header.dataset.trackHeader), row: header };
  // the grid itself, not a window floating over it
  const spot = el?.closest('.gridArea') ? barSpotAt(x, y) : null;
  return spot && { to: 'playlist', ...spot };
}
/** Where a channel without an insert of its own plays now: its new insert goes on into it, so the
 *  track's effects and sends stay. More than one: a single insert cannot stand for them. */
const throughOf = (c: Channel): Id[] => (c.insert === 0 ? [0] : trackInsertsOf(rawOf(S.project), c.id));
const insertName = (id: Id) => (id === 0 ? 'Master' : S.project.inserts.find(m => m.id === id)?.name ?? '');

/** The ghost's label: what letting go here does. */
function overLabel(i: Item, x: number, y: number): string | null {
  const d = targetAt(i, x, y);
  if (d && 'row' in d) markRow(d.row, d.to === 'before' || d.to === 'after' ? d.to : 'replace'); else markRow();
  if (!d) return null;
  switch (d.to) {
    case 'replace': return t('d.br.dropReplace', { name: d.channel.name });
    case 'before': return t('d.br.dropBefore', { name: d.channel.name });
    case 'after': return t('d.br.dropAfter', { name: d.channel.name });
    case 'channel': return t('d.br.pl.newCh', { name: i.name });
    case 'header': {
      const lane = S.project.tracks[d.track];
      return lane.instrumentChannel != null ? t('d.br.dropReplace', { name: lane.name }) : t('d.br.pl.link', { name: i.name });
    }
    case 'playlist': return t('d.br.pl.onTrack', { name: i.name, track: S.project.tracks[d.track]?.name ?? '', bar: d.bar + 1 });
    case 'insert': return t('d.br.pl.onInsert', { name: i.name, to: insertName(d.id) });
    case 'chanInsert': return d.id == null && throughOf(d.channel).length > 1 ? t('d.br.pl.manyInserts', { name: d.channel.name }) : d.id == null ? t('d.br.pl.onNewInsert', { name: i.name, to: d.channel.name }) : t('d.br.pl.onInsert', { name: i.name, to: insertName(d.id) });
  }
}

/** Puts the effect last on insert `id`, after `before` (what makes that insert), in one undo step. */
function addEffect(e: FxEntry, id: Id, before: Op[] = []) {
  if (e.builtin) A.addFx(id, e.builtin, undefined, before);
  else if (e.patcher) A.addPatcher(id, before);
  else if (e.community) A.addCommunityFx(id, e.community, before);
  else if (!e.plugin || !A.addPlugin(id, e.plugin, before)) return;
  fxMemory.remember(insertSound(S.project, id), e.key);
}

/** True when the plugin cannot run on this computer; says why. */
function refused(i: Item): boolean {
  const p = plugin(i);
  if (p?.unsupported) say(t('d.act.pluginUnsupported', { name: p.name, why: p.unsupported }));
  return !!p?.unsupported;
}

function drop(i: Item, x: number, y: number, shift: boolean) {
  const d = targetAt(i, x, y);
  if (!d) return say(t(i.inst ? 'd.br.pl.whereInst' : 'd.br.pl.whereFx'));
  if (d.to === 'insert') return addEffect(i.fx!, d.id);
  if (d.to === 'chanInsert') {
    if (d.id != null) return addEffect(i.fx!, d.id);
    const c = d.channel, through = throughOf(c);
    if (through.length > 1) return say(t('d.br.pl.manyInserts', { name: c.name }));
    const plan = routeToFreeInsert(rawOf(S.project), c.name, c.color, allocId, insert => [chanOp(c, { insert })], through[0]);
    return addEffect(i.fx!, plan.insert.id, plan.ops);
  }
  const pick = pickOf(i.inst!);
  let id: Id | null;
  if (d.to === 'replace') id = replaceChannel(d.channel, pick) ? d.channel.id : null;
  else if (d.to === 'header') id = linkInstrument(pick, d.track);
  else if (d.to === 'playlist') {
    id = placeInstrument(pick, d.track, d.start, d.len);
    // the new clip is selected: the clip keys are the Playlist's again, not this list's
    (document.activeElement as HTMLElement | null)?.blur();
  }
  else {
    const at = d.to === 'channel' ? -1 : channels().findIndex(c => c.id === d.channel.id);
    id = addPicked(pick, at < 0 ? undefined : at + (d.to === 'after' ? 1 : 0));
  }
  if (id == null) return;
  rememberInstrument(pick);
  if (d.to !== 'header' || !shift) showChannelWindow(id);
}

/** Double-click, Enter: a new channel, or the effect on the selected mixer insert. */
function add(i: Item) {
  if (refused(i)) return;
  if (i.inst) return addInstrument(pickOf(i.inst));
  addEffect(i.fx, U.mixSel);
}

// ---------------------------------------------------------------- the tab

// kept while another tab is up
const [query, setQuery] = createSignal('');
const [show, setShow] = createSignal<'all' | 'inst' | 'fx'>('all');
const [sel, setSel] = createSignal<string | null>(null);
let scrolled = 0;

export function PluginsTab() {
  let list!: HTMLDivElement, search!: HTMLInputElement;
  const [community, setCommunity] = createSignal<CommunityDescriptor[]>([]);
  const [top, setTop] = createSignal(0), [height, setHeight] = createSignal(600);
  onMount(() => {
    ensurePluginScan();
    void be().communityList().then(setCommunity).catch(() => {});
    const ro = new ResizeObserver(() => setHeight(list.clientHeight || 600));
    ro.observe(list);
    list.scrollTop = scrolled; setTop(list.scrollTop);
    onCleanup(() => ro.disconnect());
  });
  const byName = (a: Item, b: Item) => a.name.localeCompare(b.name, undefined, { numeric: true });
  const insts = createMemo<Item[]>(() => instrumentEntries().map((e): Item => ({ id: 'i:' + e.key, inst: e, name: e.name, note: e.plugin?.vendor ?? 'Synkopa', why: e.plugin?.unsupported })).sort(byName));
  const effects = createMemo<Item[]>(() => fxEntries(community()).map((e): Item => ({ id: 'f:' + e.key, fx: e, name: e.name, note: e.plugin?.vendor ?? e.community?.manifest.author ?? 'Synkopa', why: e.plugin?.unsupported })).sort(byName));
  const docs = createMemo(() => new Map<string, Prepared>([...insts(), ...effects()].map(i => [i.id, i.inst ? instrumentDoc(i.inst) : fxDoc(i.fx)])));
  /** What the search keeps, best first; everything by name without one. */
  const found = (items: Item[]) => {
    const q = query().trim(); if (!q) return items;
    return items.map(i => [i, matchScore(q, docs().get(i.id)!)] as const).filter(x => x[1] >= 0).sort((a, b) => a[1] - b[1] || byName(a[0], b[0])).map(x => x[0]);
  };
  const shown = createMemo(() => ({ inst: show() === 'fx' ? [] : found(insts()), fx: show() === 'inst' ? [] : found(effects()) }));
  const open = (s: Section) => !!query().trim() || !U.browserSec[SEC[s]];
  const rows = createMemo<Row[]>(() => {
    const out: Row[] = [], { inst, fx } = shown(); let y = 0;
    const section = (head: Section, items: Item[]) => {
      if (!items.length) return;
      const on = open(head);
      out.push({ y, h: HEAD_H, head, n: items.length, open: on }); y += HEAD_H;
      if (on) for (const item of items) { out.push({ y, h: ITEM_H, item, key: head + '|' + item.id }); y += ITEM_H; }
    };
    if (!query().trim()) section('fav', [...inst, ...fx].filter(isFav).sort(byName));
    section('inst', inst); section('fx', fx);
    return out;
  });
  const total = () => { const r = rows().at(-1); return r ? r.y + r.h : 0; };
  /** Only the rows in view are built: a studio can have a thousand plugins. */
  const visible = createMemo(() => { const a = top() - OVERSCAN * ITEM_H, b = top() + height() + OVERSCAN * ITEM_H; return rows().filter(r => r.y + r.h > a && r.y < b); });
  const items = createMemo(() => rows().filter((r): r is Row & { item: Item; key: string } => !!r.item));

  const move = (to: number) => {
    const r = items()[to]; if (!r) return;
    setSel(r.key);
    if (r.y < list.scrollTop + HEAD_H) list.scrollTop = Math.max(0, r.y - HEAD_H);
    else if (r.y + r.h > list.scrollTop + list.clientHeight) list.scrollTop = r.y + r.h - list.clientHeight;
  };
  const cur = () => items().findIndex(r => r.key === sel());
  const onKey = (e: KeyboardEvent) => {
    // nothing here to delete or cut, and never the Playlist's selected clips
    if (e.key === 'Delete' || e.key === 'Backspace' || ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'x')) { e.preventDefault(); e.stopPropagation(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const page = Math.max(1, Math.floor(list.clientHeight / ITEM_H) - 1), n = items().length;
    const to = e.key === 'ArrowDown' ? stepIndex(n, cur(), 1) : e.key === 'ArrowUp' ? stepIndex(n, cur(), -1)
      : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : e.key === 'PageDown' ? Math.min(n - 1, cur() + page) : e.key === 'PageUp' ? Math.max(0, cur() - page) : null;
    if (to != null) { e.preventDefault(); e.stopPropagation(); return move(to); }
    if (e.key === 'Enter' && cur() >= 0) { e.preventDefault(); e.stopPropagation(); add(items()[cur()].item); }
  };
  const down = (e: PointerEvent, r: { item: Item; key: string }) => {
    if (e.button !== 0) return;
    e.preventDefault(); list.focus({ preventScroll: true });
    setSel(r.key);
    if (r.item.why) return; // it cannot play here: nothing to drag
    dragGhost(e, r.item.name, COLOR[r.item.inst ? 'inst' : 'fx'], () => {}, (x, y, _alt, shift) => drop(r.item, x, y, shift), (x, y) => overLabel(r.item, x, y));
  };
  const menu = (e: MouseEvent, r: { item: Item; key: string }) => {
    e.preventDefault(); setSel(r.key);
    const i = r.item;
    openMenu(e.clientX, e.clientY, [
      { t: 'title', label: i.name },
      { t: 'item', label: i.inst ? t('d.br.pl.addCh') : t('d.br.pl.addFx', { to: insertName(U.mixSel) }), kbd: 'Enter', disabled: !!i.why, act: () => add(i) },
      { t: 'item', label: t(isFav(i) ? 'd.br.pl.unfav' : 'd.br.pl.fav'), act: () => toggleFav(i) },
    ]);
  };
  const tip = (i: Item) => (i.why ? t('c.picker.unsupportedTip', { why: i.why }) : [(i.inst ?? i.fx).desc, t(i.inst ? 'd.br.pl.tipInst' : 'd.br.pl.tipFx')].filter(Boolean).join('\n'));
  const rescan = () => { say(t('b.pe.rescanning')); void runPluginScan(true); };
  return (
    <>
      <div class="bsearch">
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="M20 20l-3.6-3.6" /></svg>
        <input ref={search} type="text" spellcheck="false" autocomplete="off" value={query()} placeholder={t('d.br.pl.search')} aria-label={t('d.br.pl.search')}
          onInput={e => { setQuery(e.currentTarget.value); setSel(null); list.scrollTop = 0; }}
          onKeyDown={e => {
            if (e.key === 'Escape') { e.stopPropagation(); if (query()) setQuery(''); else e.currentTarget.blur(); }
            else if (e.key === 'ArrowDown') { e.preventDefault(); list.focus({ preventScroll: true }); move(0); }
            else if (e.key === 'Enter' && items().length) { e.preventDefault(); e.stopPropagation(); setSel(items()[0].key); add(items()[0].item); }
          }} />
        <Show when={query()}><button class="xbtn" title={t('d.br.search.clear')} aria-label={t('d.br.search.clear')} onClick={() => { setQuery(''); search.focus(); }}>×</button></Show>
        <Show when={!isWebDemo()}>
          <button type="button" class="bcollapse" title={t('b.pe.menuRescanTip')} aria-label={t('b.pe.menuRescan')} disabled={!pluginScan()} onClick={rescan}>
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 11a8 8 0 1 0-2.3 6.3M20 4v7h-7" /></svg>
          </button>
        </Show>
      </div>
      <div class="bfilter">
        <div class="seg" role="group" aria-label={t('d.br.pl.show')}>
          <For each={[['all', 'd.br.f.all'], ['inst', 'd.br.pl.inst'], ['fx', 'd.br.pl.fx']] as const}>
            {([k, label]) => <button type="button" class={{ on: show() === k }} aria-pressed={show() === k ? 'true' : 'false'} onClick={() => { setShow(k); list.scrollTop = 0; }}>{t(label)}</button>}
          </For>
        </div>
      </div>
      <div class="scroll plugtab" ref={list} tabindex={0} role="listbox" aria-label={t('d.br.pl.search')} onKeyDown={onKey} onScroll={() => { scrolled = list.scrollTop; setTop(scrolled); }}>
        <Show when={!pluginScan()}><div class="bnote" role="status">{t('b.pe.menuPluginsScanning')}</div></Show>
        <Show when={pluginScan() && !rows().length}><div class="bnote">{t('d.br.pl.nomatch', { q: query().trim() })}</div></Show>
        <div class="plugrows" style={{ height: total() + 'px' }}>
          <For each={visible()}>{r => r.item
            ? <div class={['fitem', { sel: sel() === r.key, off: !!r.item.why }]} role="option" aria-selected={sel() === r.key ? 'true' : 'false'} aria-disabled={r.item.why ? 'true' : undefined}
                data-plugin={r.item.name} style={{ top: r.y + 'px' }} title={tip(r.item)}
                onPointerDown={e => down(e, r)} onDblClick={() => add(r.item)} onContextMenu={e => menu(e, r)}>
                <span class="fico">{r.item.inst ? <InstrumentEntryIcon e={r.item.inst} size={14} /> : <FxEntryIcon e={r.item.fx!} size={14} />}</span>
                <span class="nm ell">{r.item.name}</span>
                <Show when={isFav(r.item)}><span class="fstar" aria-hidden="true">★</span></Show>
                <span class="pven ell">{r.item.note}</span>
              </div>
            : <div class="bhead tog" role="button" aria-expanded={r.open ? 'true' : 'false'} style={{ top: r.y + 'px' }}
                onClick={() => { if (!query().trim()) setU('browserSec', SEC[r.head!], r.open ? true : undefined); }}>
                <svg class={['chev', { open: r.open }]} width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 5l7 7-7 7" /></svg>
                <span class="ell">{t(r.head === 'fav' ? 'd.br.favs' : r.head === 'inst' ? 'd.br.pl.inst' : 'd.br.pl.fx')}</span>
                <span class="hmeta">{r.n}</span>
              </div>}</For>
        </div>
        <Show when={pluginScan() && !query().trim() && !(pluginScan()!.instruments?.length || pluginScan()!.plugins.length) && !isWebDemo()}>
          <div class="bnote">{t('d.br.pl.none')} <button class="linkbtn" onClick={rescan}>{t('b.pe.menuRescan')}</button></div>
        </Show>
      </div>
    </>
  );
}
const SEC = { fav: 'plugFav', inst: 'plugInst', fx: 'plugFx' } as const;
