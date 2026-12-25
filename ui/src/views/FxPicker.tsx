// Add-effect picker (issue #18): opens over the app, search-first and keyboard-complete.
// Empty search: "Suggested" (what this insert most likely needs next, from what it carries, the
// user's own habits and its chain; Alt+1…6 adds one), then every effect by name in category
// columns, then the hosted plugins. Typing: one ranked list of effects, plugins and presets that
// also finds our effects by the names of the plugins they stand in for ("grossbeat" → Warp) and
// forgives typos. A preset column follows the focused effect; anything can be dragged onto a
// mixer strip. Right-click pins an effect to Suggested.
import { createMemo, Show } from 'solid-js';
import { createSignal, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import { PLUGIN_FORMAT_LABEL, type BuiltinKind, type CommunityDescriptor, type Fx, type Id, type PluginInfo } from '../api/types';
import { t as tr, tName, type TranslationKey } from '../lib/i18n';
import { presetList } from '../lib/presets';
import { FX_ALIASES, matchScore, prepare, type Prepared } from '../lib/fxSearch';
import { decayed, insertSound, suggest, type Sound, type Why } from '../lib/fxSuggest';
import * as A from '../state/actions';
import { findFx, S } from '../state/store';
import { pluginScan } from '../state/pluginScan';
import { setU, U, type PickInto } from '../state/ui';
import { openNotebook } from '../state/notebook';
import { NOTEBOOK_ICON } from './Notebook';
import { FX_ORDER, FXMETA, FxTile, Icon } from '../ui/icons';
import { DeviceIcon, pluginDevice } from '../ui/deviceIcons';
import { pickMemory } from '../lib/pickMemory';
import { DialogBoundary } from '../ui/PanelBoundary';
import { PickerDialog } from './PickerDialog';
import { putIntoPatcher } from './fx/PatcherMap';

/** What each built-in effect is for, in one line (the tooltip of its row). */
const DESC: Record<BuiltinKind, TranslationKey> = {
  denoise: 'c.picker.desc.denoise', tune: 'c.picker.desc.tune', voice: 'c.picker.desc.voice', vocoder: 'c.picker.desc.vocoder', eq: 'c.picker.desc.eq',
  rider: 'c.picker.desc.rider', deess: 'c.picker.desc.deess', comp: 'c.picker.desc.comp', gate: 'c.picker.desc.gate',
  filter: 'c.picker.desc.filter', fet: 'c.picker.desc.fet', sat: 'c.picker.desc.sat', delay: 'c.picker.desc.delay',
  half: 'c.picker.desc.half', warp: 'c.picker.desc.warp', pump: 'c.picker.desc.pump', chorus: 'c.picker.desc.chorus', phaser: 'c.picker.desc.phaser',
  stereo: 'c.picker.desc.stereo', multiband: 'c.picker.desc.multiband', patina: 'c.picker.desc.patina', bloom: 'c.picker.desc.bloom',
  master: 'c.picker.desc.master', analyzer: 'c.picker.desc.analyzer', chords: 'c.picker.desc.chords', reverb: 'c.picker.desc.reverb', limit: 'c.picker.desc.limit',
};

/** Describing words people search by, translated (the plugin names they stand in for are `FX_ALIASES`). */
const KW: Record<BuiltinKind, TranslationKey> = {
  denoise: 'c.picker.kw.denoise', tune: 'c.picker.kw.tune', voice: 'c.picker.kw.voice', vocoder: 'c.picker.kw.vocoder',
  eq: 'c.picker.kw.eq', deess: 'c.picker.kw.deess', rider: 'c.picker.kw.rider', comp: 'c.picker.kw.comp', gate: 'c.picker.kw.gate', filter: 'c.picker.kw.filter',
  fet: 'c.picker.kw.fet', sat: 'c.picker.kw.sat', delay: 'c.picker.kw.delay', half: 'c.picker.kw.half', warp: 'c.picker.kw.warp', pump: 'c.picker.kw.pump',
  chorus: 'c.picker.kw.chorus', phaser: 'c.picker.kw.phaser',
  stereo: 'c.picker.kw.stereo', multiband: 'c.picker.kw.multiband', patina: 'c.picker.kw.patina', bloom: 'c.picker.kw.bloom', master: 'c.picker.kw.master', analyzer: 'c.picker.kw.analyzer', chords: 'c.picker.kw.chords',
  reverb: 'c.picker.kw.reverb', limit: 'c.picker.kw.limit',
};

/** "All effects": each built-in once, in category columns (the FET compressor lives inside Compressor). */
const GROUPS: { label: TranslationKey; types: BuiltinKind[] }[] = [
  { label: 'c.picker.cat.dyn', types: ['comp', 'gate', 'pump', 'multiband', 'limit', 'master'] },
  { label: 'c.picker.cat.tone', types: ['eq', 'filter', 'sat', 'patina'] },
  { label: 'c.picker.cat.space', types: ['reverb', 'delay', 'half', 'warp', 'bloom'] },
  { label: 'c.picker.cat.mod', types: ['chorus', 'phaser'] },
  { label: 'c.picker.cat.vocal', types: ['tune', 'voice', 'vocoder', 'deess', 'rider'] },
  { label: 'c.picker.cat.repair', types: ['denoise'] },
  { label: 'c.picker.cat.image', types: ['stereo', 'analyzer'] },
  { label: 'c.picker.cat.learn', types: ['chords'] },
];

const SOUND_LABEL: Record<Exclude<Sound, 'other'>, TranslationKey> = {
  vocal: 'c.picker.sound.vocal', drums: 'c.picker.sound.drums', bass: 'c.picker.sound.bass', piano: 'c.picker.sound.piano',
  guitar: 'c.picker.sound.guitar', synth: 'c.picker.sound.synth', fx: 'c.picker.sound.fx', sample: 'c.picker.sound.sample',
  bus: 'c.picker.sound.bus', master: 'c.picker.sound.master',
};
const soundLabel = (s: Sound) => (s === 'other' ? '' : tr(SOUND_LABEL[s]));

/** A row or tile: a built-in effect, a scanned plugin, a project tool, or (in search) one preset of a built-in. */
/** `base`: a preset row's effect key (usage and pins belong to the effect; plugin keys may hold any character, so it is never parsed out of `key`). */
type Entry = { key: string; base?: string; builtin?: BuiltinKind; plugin?: PluginInfo; community?: CommunityDescriptor; tool?: 'notebook'; patcher?: true; name: string; desc: string; preset?: number; presetName?: string };
/** The key usage and pins are kept under: the effect's, also for one of its preset rows. */
const effectKey = (e: Entry) => e.base ?? e.key;
/** What a list position holds: the entry, and under a suggestion, why it is there. */
type Item = { e: Entry; why?: Why };

const memory = pickMemory('wave.fxpicker');

/** Project tools that open their own window instead of adding an effect. */
const tools = (): Entry[] => [{ key: 'tool:notebook', tool: 'notebook', name: tr('c.picker.notebook'), desc: tr('c.picker.notebookDesc') }];
/** The Patcher (#679): effects on a map, side by side and in series, in one slot. */
const routing = (): Entry[] => [{ key: 'patcher', patcher: true, name: tr('c.picker.patcher'), desc: tr('c.picker.patcherDesc') }];

/** Usage/pin key of a plugin (VST3 keeps the key it had before LV2/CLAP support). */
const pluginKey = (p: { format: string; cid: string }) => (p.format === 'vst3' ? 'vst:' : p.format + ':') + p.cid;
/** Usage key of an effect on an insert ('fet' counts as the Compressor it is listed under). */
const fxKey = (f: Fx) => (f.type === 'plugin' ? (f.plugin ? pluginKey(f.plugin) : 'plugin') : f.type === 'fet' ? 'comp' : f.type);

/** A built-in's presets as the picker lists them: the Compressor also holds the FET (1176) ones. */
const presetsOf = (t: BuiltinKind) => {
  const one = (k: BuiltinKind) => presetList(S.catalog, k).map((p, i) => ({ name: tName(p.name), type: k, idx: i }));
  return t === 'comp' ? [...one('comp'), ...one('fet').map(p => ({ ...p, name: 'FET · ' + p.name }))] : one(t);
};

/** What the effect picker and the Browser's Plugins tab list. */
export type FxEntry = Entry;
export const fxMemory = memory;
const builtinEntries = (): Entry[] => FX_ORDER.filter(t => t !== 'fet' && S.catalog?.types[t]).map(t => ({
  key: t, builtin: t, name: t === 'comp' ? tr('c.picker.compressor') : tName(S.catalog!.types[t]!.name), desc: DESC[t] ? tr(DESC[t]) : tr(FXMETA[t].tag),
}));
/** Installed Community effects: newest compatible non-revoked version per ID for new slots. */
function communityEntries(descs: readonly CommunityDescriptor[]): Entry[] {
  const byId = new Map<string, CommunityDescriptor>();
  const sem = (v: string) => v.split('.').map(n => Number(n) || 0);
  const newer = (a: string, b: string) => { const pa = sem(a), pb = sem(b); for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] > pb[i]; return false; };
  for (const d of descs) {
    const prev = byId.get(d.manifest.id);
    if (!prev || newer(d.manifest.version, prev.manifest.version)) byId.set(d.manifest.id, d);
  }
  return [...byId.values()].map(d => ({
    key: 'comm:' + d.manifest.id, community: d, name: d.manifest.name,
    desc: d.manifest.description ?? `${d.manifest.author} · v${d.manifest.version}`,
  })).sort((a, b) => a.name.localeCompare(b.name));
}
const pluginEntries = (): Entry[] => (pluginScan()?.plugins ?? []).map(p => ({
  key: pluginKey(p), plugin: p, name: p.name,
  desc: p.unsupported ? tr('c.picker.unsupported') : [p.vendor, p.category].filter(Boolean).join(' · '),
})).sort((a, b) => a.name.localeCompare(b.name));
/** Every effect an insert can get, for the Browser. */
export const fxEntries = (community: readonly CommunityDescriptor[]): FxEntry[] => [...builtinEntries(), ...routing(), ...communityEntries(community), ...pluginEntries()];
/** An entry as the search reads it. */
export const fxDoc = (e: Entry): Prepared => prepare(
  e.builtin ? { name: e.name, category: tr(FXMETA[e.builtin].tag), keywords: tr(KW[e.builtin]) + (e.builtin === 'comp' ? ' ' + tr(KW.fet) : ''), aliases: e.builtin === 'comp' ? [...FX_ALIASES.comp, ...FX_ALIASES.fet] : FX_ALIASES[e.builtin], desc: e.desc }
    : e.community ? { name: e.name, vendor: e.community.manifest.author, category: 'community native', keywords: 'community native wasm', desc: e.desc }
      : e.plugin ? { name: e.name, vendor: e.plugin.vendor, category: e.plugin.category, keywords: tr('c.picker.kwVst') }
        : e.patcher ? { name: e.name, category: tr('c.picker.cat.routing'), keywords: tr('c.picker.kw.patcher'), desc: e.desc }
          : { name: e.name, keywords: tr('c.picker.kwTool'), desc: e.desc },
);

/** Opens the picker for an insert, anchored at (x, y) — or centred when no point is given (F8). */
export function openFxPicker(insId: Id, x?: number, y?: number, into?: PickInto) {
  setU('fxPicker', { insId, x: x ?? -1, y: y ?? -1, into });
}

export function FxPickerHost() {
  return <Show when={U.fxPicker}>{p => <DialogBoundary name={tr('d.ui.pn.fxPicker')} close={() => setU('fxPicker', null)}><FxPicker insId={p().insId} into={p().into} /></DialogBoundary>}</Show>;
}

/** Presets shown in search results at most (the effect's full list is in the preset column). */
const MAX_PRESET_HITS = 8;

/** With `into`, the picker puts the chosen effect inside a Patcher (beside a box, on a cable or
 *  in a module's place); a Patcher, the notebook and the Chords tool are not offered there. */
function FxPicker(props: { insId: Id; into?: PickInto }) {
  const [commDescs, setCommDescs] = createSignal<CommunityDescriptor[]>([]);
  const close = () => setU('fxPicker', null);
  onMount(() => {
    void be().communityList().then(setCommDescs).catch(() => {});
  });

  const ins = () => S.project.inserts.find(i => i.id === props.insId);
  const insName = () => { const m = ins(); return m ? (m.id === 0 ? 'Master' : m.name) : ''; };
  const sound = createMemo(() => insertSound(S.project, props.insId));
  const replaced = () => { const id = props.into?.replace; const f = id != null ? findFx(id)?.f : undefined; return f ? A.fxName(f) : ''; };

  const builtins = createMemo<Entry[]>(() => builtinEntries().filter(e => !(props.into && e.builtin === 'chords')));
  const community = createMemo<Entry[]>(() => communityEntries(commDescs()));
  const plugins = createMemo<Entry[]>(pluginEntries);
  const routes = () => props.into ? [] : routing(), tooling = () => props.into ? [] : tools();
  const all = createMemo(() => [...builtins(), ...routes(), ...community(), ...plugins(), ...tooling()]);
  const byKey = createMemo(() => new Map(all().map(e => [e.key, e] as const)));

  // ---- empty search: Suggested, All effects, Community, Plugins
  const suggested = createMemo<Item[]>(() => {
    const avail = [...builtins().map(e => e.key), ...plugins().filter(e => !e.plugin!.unsupported).map(e => e.key)];
    return suggest({ sound: sound(), chain: (ins()?.fx ?? []).map(fxKey), available: avail, usage: memory.usage(), pins: memory.pins(), now: Date.now() })
      .map(s => ({ e: byKey().get(s.key)!, why: s.why })).filter(i => i.e);
  });
  const groups = createMemo(() => [
    ...GROUPS.map(g => ({ label: tr(g.label), items: g.types.map(t => byKey().get(t)).filter((e): e is Entry => !!e) })).filter(g => g.items.length),
    { label: tr('c.picker.cat.routing'), items: routes() },
    { label: tr('c.picker.cat.tools'), items: tooling() },
  ].filter(g => g.items.length));

  // ---- search: one ranked list of effects, community effects, plugins and matching presets
  const docs = createMemo(() => new Map<string, Prepared>(all().map(e => [e.key, fxDoc(e)] as const)));
  /** Each built-in's presets, built once per catalog and language (stable rows for the preset column). */
  const presetCache = createMemo(() => new Map(builtins().map(e => [e.builtin!, presetsOf(e.builtin!)] as const)));
  const presetDocs = createMemo(() => builtins().flatMap(e => presetCache().get(e.builtin!)!.map((p, i) => ({ e: { ...e, key: e.key + '#' + i, base: e.key, preset: i, presetName: p.name } as Entry, doc: prepare({ name: p.name }) }))));
  const useOf = (e: Entry) => decayed(memory.usage()['*']?.[effectKey(e)], Date.now());
  const results = (s: string): Entry[] => {
    const hits: [Entry, number][] = [];
    for (const e of all()) { const sc = matchScore(s, docs().get(e.key)!); if (sc >= 0) hits.push([e, sc]); }
    // presets by their own name only, never by a typo (there are hundreds); after an effect that matches as well
    const ph: [Entry, number][] = [];
    for (const p of presetDocs()) { const sc = matchScore(s, p.doc); if (sc >= 0 && sc < 3000) ph.push([p.e, sc + 0.5]); }
    ph.sort((a, b) => a[1] - b[1]);
    hits.push(...ph.slice(0, MAX_PRESET_HITS));
    return hits.sort((a, b) => a[1] - b[1] || useOf(b[0]) - useOf(a[0]) || Number(!!a[0].plugin) - Number(!!b[0].plugin) || a[0].name.localeCompare(b[0].name))
      .map(([e]) => e);
  };

  const add = (e: Entry, preset?: number, target?: Id) => {
    if (target != null && (e.tool || props.into)) return;
    const to = target ?? props.insId;
    if (e.tool === 'notebook') { openNotebook(); close(); return; }
    if (props.into) {
      const p = e.builtin && preset != null ? presetCache().get(e.builtin)?.[preset] : undefined;
      const fx = e.builtin ? A.builtinFx(p?.type ?? e.builtin, p?.idx) : e.community ? A.communityFx(e.community) : e.plugin ? A.pluginFx(e.plugin) : null;
      if (!fx || !putIntoPatcher(props.into, fx)) return;
      memory.remember(insertSound(S.project, to), e.builtin ?? e.key);
      close(); return;
    }
    if (e.builtin) { const p = preset != null ? presetCache().get(e.builtin)?.[preset] : undefined; A.addFx(to, p?.type ?? e.builtin, p?.idx); }
    else if (e.patcher) { A.addPatcher(to); }
    else if (e.community) { A.addCommunityFx(to, e.community); }
    else if (e.plugin) { if (!A.addPlugin(to, e.plugin)) return; }
    memory.remember(insertSound(S.project, to), e.builtin ?? e.key);
    close();
  };
  const whyText = (w: Why | undefined) => {
    if (!w) return '';
    const s = soundLabel(sound());
    switch (w.kind) {
      case 'pinned': return tr('c.picker.why.pinned');
      case 'sound': return tr('c.picker.why.sound', { n: w.n, sound: s });
      case 'often': return tr('c.picker.why.often', { n: w.n });
      case 'after': return tr('c.picker.why.after', { fx: byKey().get(w.key)?.name ?? '' });
      case 'common': return s ? tr('c.picker.why.common', { sound: s }) : tr('c.picker.why.start');
    }
  };
  const tip = (e: Entry) => e.plugin?.unsupported ? tr('c.picker.unsupportedTip', { why: e.plugin.unsupported })
    : (e.desc ? e.desc + '\n' : '') + (e.tool ? tr('c.picker.tipOpen') : tr('c.picker.tipAdd'));

  const insAt = (x: number, y: number): Id | null => {
    const el = document.elementFromPoint(x, y)?.closest('[data-ins]') as HTMLElement | null;
    return el ? Number(el.dataset.ins) : null;
  };
  return (
    <PickerDialog<Entry> label={tr('d.ui.pn.fxPicker')} search={tr('c.picker.search')} all={tr('c.picker.allFx')} noPlugins={tr('c.picker.noPlugins')}
      dest={props.into?.replace != null ? <>{tr('c.picker.replace')} <b>{replaced()}</b></> : props.into ? <>{tr('c.picker.to')} <b>{tr('c.picker.patcher')}</b> · {insName()}</> : <>{tr('c.picker.to')} <b>{insName()}</b></>}
      context={() => soundLabel(sound())}
      suggested={() => suggested().map(i => ({ e: i.e, why: whyText(i.why), pinned: i.why?.kind === 'pinned' }))}
      groups={groups} community={community} plugins={plugins} results={results}
      presets={e => (e.builtin ? presetCache().get(e.builtin) ?? [] : [])}
      icon={(e, size) => <FxEntryIcon e={e} size={size} />}
      tag={e => e.plugin ? [e.plugin.vendor, PLUGIN_FORMAT_LABEL[e.plugin.format]].filter(Boolean).join(' · ') : e.builtin ? tr(FXMETA[e.builtin].tag) : ''}
      pluginTag={e => e.plugin!.vendor}
      tip={tip}
      note={e => e.plugin?.unsupported ? tr('c.picker.unsupportedTip', { why: e.plugin.unsupported }) : e.plugin ? tr('c.picker.pluginPresets') : e.tool ? e.desc : tr('c.picker.noPresets')}
      uses={e => memory.uses(e.builtin ?? e.key)}
      pinned={e => memory.pins().includes(e.key)}
      pin={e => { if (!e.tool) memory.togglePin(effectKey(e), e.name); }}
      add={add} store="effect"
      drop={{ at: insAt, name: id => (id === 0 ? 'Master' : S.project.inserts.find(i => i.id === id)?.name ?? ''), can: () => true }}
      close={close} />
  );
}

/** A picker entry's icon: a built-in effect's artwork (the Patcher's too), a plugin's outline, the Notebook's tile. */
export function FxEntryIcon(p: { e: Entry; size: number }) {
  return (
    <Show when={p.e.builtin ?? (p.e.patcher ? 'patcher' as const : undefined)} fallback={
      <Show when={p.e.plugin} fallback={
        <span style={{ display: "inline-flex", color: "var(--blue-hi)" }}><Icon d={NOTEBOOK_ICON} size={p.size} /></span>
      }>{pl => <DeviceIcon d={pluginDevice(pl(), false)} size={p.size} />}</Show>
    }>{b => <FxTile type={b()} size={p.size} />}</Show>
  );
}
