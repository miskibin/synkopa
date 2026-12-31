// The instrument side of the picker window (PickerDialog.tsx): "Plugin picker…" in + Channel, in a
// channel's Replace menu and in the Patcher's add menu, View → Plugin picker… and Shift+F6. Synkopa's
// own instruments and every scanned plugin instrument in one list by name; the column on the right has
// an instrument's presets, or a plugin's formats. Whoever opens it says what a choice does.
import { createMemo, Show } from 'solid-js';
import { PLUGIN_FORMAT_LABEL, type PluginInfo } from '../api/types';
import { matchScore, prepare, type Prepared } from '../lib/fxSearch';
import { decayed } from '../lib/fxSuggest';
import { t as tr, tName, type TranslationKey } from '../lib/i18n';
import { KEYS_CATALOG } from '../lib/keysCatalog';
import { pluginVariants, variantName } from '../lib/pluginVariants';
import { createSignal } from '../lib/reactive';
import { CHOIR_PRESETS } from '../lib/choir';
import { GUITAR_PRESETS } from '../lib/guitar';
import { FLUTE_PRESETS } from '../lib/flute';
import { PIANO_PRESETS } from '../lib/piano';
import { RES_PRESETS } from '../lib/resonator';
import { instrumentMemory, instrumentPluginKey, projectInstruments } from '../state/instrumentUse';
import { sounds } from '../state/instrumentPatch';
import type { InstrumentPick } from '../state/pattern';
import { pluginScan } from '../state/pluginScan';
import { S } from '../state/store';
import { say } from '../state/ui';
import { DeviceIcon, pluginDevice, type BuiltinInstrument } from '../ui/deviceIcons';
import { FxTile } from '../ui/icons';
import { DialogBoundary } from '../ui/PanelBoundary';
import { PickerDialog, type PickEntry, type PickPreset } from './PickerDialog';

type Sound = (typeof sounds)[number];

export interface InstrumentTarget {
  /** What the choice becomes, beside the search field: a new channel, a layer, or the channel it replaces. */
  to: 'channel' | 'patcher' | { replace: string };
  pick: (p: InstrumentPick) => void;
  /** Builds an Instrument Patcher (a ready sound, or an empty one); left out where one cannot go. */
  patch?: (sound?: Sound) => void;
  /** The control the menu was opened from: it gets the focus back. */
  opener?: HTMLElement | null;
}

const [target, setTarget] = createSignal<InstrumentTarget | null>(null);
export const openInstrumentPicker = (to: InstrumentTarget) => { setTarget(to); };
export const closeInstrumentPicker = () => { setTarget(null); };

export function InstrumentPickerHost() {
  return <Show when={target()}>{to => <DialogBoundary name={tr('c.ipick.title')} close={closeInstrumentPicker}><InstrumentPicker to={to()} /></DialogBoundary>}</Show>;
}

/** `base`: a preset row's instrument key (usage and pins belong to the instrument). */
type Entry = PickEntry & { base?: string; kind?: BuiltinInstrument; patcher?: true; builds?: PluginInfo[] };
/** A preset (or a plugin's build) with what choosing it does. */
type Preset = PickPreset & { pick?: InstrumentPick; patch?: { sound?: Sound }; plugin?: PluginInfo };

const memory = instrumentMemory;
const baseKey = (e: Entry) => e.base ?? e.key;
const pluginKey = instrumentPluginKey;

const STOCK: { kind: BuiltinInstrument; name: () => string; desc: TranslationKey }[] = [
  { kind: 'synth', name: () => tr('b.pe.menuSynth'), desc: 'c.ipick.synth' },
  { kind: 'hybrid', name: () => 'Hybrid', desc: 'c.ipick.hybrid' },
  { kind: 'resonator', name: () => tr('b.pe.menuResonatorShort'), desc: 'c.ipick.resonator' },
  { kind: 'piano', name: () => 'Synkopa Piano', desc: 'd.gp.pick' },
  { kind: 'choir', name: () => 'Synkopa Choir', desc: 'd.ch.pick' },
  { kind: 'guitar', name: () => 'Synkopa Guitar', desc: 'd.gt.pick' },
  { kind: 'flute', name: () => 'Synkopa Flute', desc: 'd.fl.pick' },
  { kind: 'keys', name: () => 'Synkopa Instruments', desc: 'c.ipick.keys' },
  { kind: 'musicbox', name: () => tr('b.pe.menuMusicBoxShort'), desc: 'c.ipick.musicbox' },
];
/** An instrument's sounds, its starting point first, then by category as its own menu lists them. */
function presetsOf(kind: BuiltinInstrument): Preset[] {
  if (kind === 'synth' || kind === 'hybrid') {
    const cat = S.catalog?.[kind];
    if (!cat) return [];
    return [{ name: tr(kind === 'synth' ? 'b.pe.menuSynthEmpty' : 'b.pe.menuHybridEmpty'), pick: { kind, preset: null } },
      ...cat.categories.flatMap(c => cat.presets.filter(p => p.category === c).map((p): Preset => ({ name: tName(p.name), group: tName(c), pick: { kind, preset: p.name } })))];
  }
  if (kind === 'keys') return KEYS_CATALOG.map(k => ({ name: k.name, pick: { kind, instrument: k.id } }));
  if (kind === 'piano' || kind === 'choir' || kind === 'guitar' || kind === 'flute') return { piano: PIANO_PRESETS, choir: CHOIR_PRESETS, guitar: GUITAR_PRESETS, flute: FLUTE_PRESETS }[kind].map(p => ({ name: p.name, pick: { kind, preset: p.name } }));
  if (kind === 'resonator') return RES_PRESETS.map(r => ({ name: r.name, pick: { kind, preset: r.name } }));
  return [];
}

/** What the instrument picker and the Browser's Plugins tab list. */
export type InstrumentEntry = Entry;
const stockEntries = (): Entry[] => STOCK.filter(s => (s.kind !== 'synth' && s.kind !== 'hybrid') || S.catalog?.[s.kind])
  .map(s => ({ key: s.kind, kind: s.kind, name: s.name(), desc: tr(s.desc) }));
const pluginEntries = (): Entry[] => pluginVariants(pluginScan()?.instruments ?? []).map(builds => ({
  key: pluginKey(builds[0]), plugin: builds[0], builds, name: builds[0].name,
  desc: builds[0].unsupported ? tr('c.picker.unsupported') : [builds[0].vendor, builds[0].category].filter(Boolean).join(' · '),
}));
/** Every instrument a channel can play, for the Browser. */
export const instrumentEntries = (): InstrumentEntry[] => [...stockEntries(), ...pluginEntries()];
/** An entry as the search reads it. */
export const instrumentDoc = (e: Entry): Prepared => prepare(
  e.plugin ? { name: e.name, vendor: e.plugin.vendor, category: e.plugin.category, keywords: 'vst3 clap plugin' }
    : { name: e.name, keywords: 'synkopa', desc: e.desc },
);
/** The keys an entry is pinned and counted under: a plugin's builds count together. */
export const instrumentKeys = (e: Entry): string[] => (e.builds ? e.builds.map(pluginKey) : [baseKey(e)]);
const keysOf = instrumentKeys;

/** Suggested: pins, then what is added most (recent counts more), then what this project plays, then Synkopa's own as a start. */
const SUGGESTED = 6;
/** Preset rows in the search results at most (the full list is in the preset column). */
const MAX_PRESET_HITS = 12;

/** One common list: nothing in category columns. */
const NO_GROUPS: { label: string; items: Entry[] }[] = [];

function InstrumentPicker(props: { to: InstrumentTarget }) {
  const builtins = createMemo<Entry[]>(stockEntries);
  const patcher = createMemo<Entry[]>(() => (props.to.patch ? [{ key: 'patcher', patcher: true, name: 'Instrument Patcher', desc: tr('c.ipick.patchDesc') }] : []));
  const plugins = createMemo<Entry[]>(pluginEntries);
  /** Synkopa's own and the plugins, in one list by name. */
  const all = createMemo(() => [...builtins(), ...patcher(), ...plugins()].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true })));

  const uses = (e: Entry) => keysOf(e).reduce((n, k) => n + memory.uses(k), 0);
  const score = (e: Entry) => { const now = Date.now(); return keysOf(e).reduce((n, k) => n + decayed(memory.usage()['*']?.[k], now), 0); };
  /** The entry a remembered key names: a plugin's by any of its builds. */
  const named = (key: string) => all().find(e => e.key === key || e.builds?.some(b => pluginKey(b) === key));
  const suggested = createMemo(() => {
    const pinned = memory.pins().map(named).filter((e): e is Entry => !!e);
    const can = all().filter(e => !e.plugin?.unsupported);
    const used = can.filter(e => uses(e) > 0).sort((a, b) => score(b) - score(a));
    const here = projectInstruments(S.project.channels ?? []).map(named).filter((e): e is Entry => !!e && can.includes(e));
    return [...new Set([...pinned, ...used, ...here, ...builtins()])].slice(0, Math.max(SUGGESTED, pinned.length)).map(e => {
      const pin = pinned.includes(e), n = uses(e);
      return { e, pinned: pin, why: pin ? tr('c.picker.why.pinned') : n ? tr('c.picker.why.often', { n }) : here.includes(e) ? tr('c.ipick.inProject') : tr('c.picker.why.start') };
    });
  });

  const presetCache = createMemo(() => new Map(builtins().map(e => [e.kind!, presetsOf(e.kind!)] as const)));
  const patches = createMemo<Preset[]>(() => [
    { name: tr(typeof props.to.to === 'object' ? 'c.ipick.wrap' : 'c.ipick.newPatch'), patch: {} },
    ...sounds.map(s => ({ name: s.name, patch: { sound: s } })),
  ]);
  const builds = createMemo(() => new Map(plugins().filter(e => e.builds!.length > 1).map(e => [e.key, e.builds!.map((b): Preset => ({ name: variantName(b, e.builds!), plugin: b }))] as const)));
  const presets = (e: Entry): Preset[] => (e.kind ? presetCache().get(e.kind) ?? [] : e.patcher ? patches() : builds().get(e.key) ?? []);
  const docs = createMemo(() => new Map<string, Prepared>(all().map(e => [e.key, instrumentDoc(e)] as const)));
  // the category counts too ("bass" finds the synth's basses), after what matches by name
  const presetDocs = createMemo(() => [...builtins(), ...patcher()].flatMap(e => presets(e).map((p, i) => ({
    e: { ...e, key: e.key + '#' + i, base: e.key, preset: i, presetName: p.name } as Entry, doc: prepare({ name: p.name, category: p.group }),
  }))));
  const results = (q: string): Entry[] => {
    const hits: [Entry, number][] = [], found: [Entry, number][] = [];
    for (const e of all()) { const s = matchScore(q, docs().get(e.key)!); if (s >= 0) hits.push([e, s]); }
    // never by a typo: there are hundreds
    for (const p of presetDocs()) { const s = matchScore(q, p.doc); if (s >= 0 && s < 3000) found.push([p.e, s + 0.5]); }
    hits.push(...found.sort((a, b) => a[1] - b[1]).slice(0, MAX_PRESET_HITS));
    return hits.sort((a, b) => a[1] - b[1] || score(b[0]) - score(a[0]) || a[0].name.localeCompare(b[0].name)).map(([e]) => e);
  };

  const add = (e: Entry, preset?: number) => {
    const choice = preset != null ? presets(e)[preset] : undefined;
    const p = choice?.plugin ?? e.plugin, to = props.to;
    if (p?.unsupported) { say(tr('d.act.pluginUnsupported', { name: p.name, why: p.unsupported })); return; }
    // the picker goes first: the instrument's window opens on top, with the keyboard
    closeInstrumentPicker();
    if (p) to.pick({ kind: 'plugin', plugin: p });
    else if (e.patcher) to.patch!(choice?.patch?.sound);
    else to.pick(choice?.pick ?? (e.kind === 'synth' || e.kind === 'hybrid' ? { kind: e.kind, preset: null } : { kind: e.kind as 'keys' | 'musicbox' | 'resonator' | 'piano' | 'choir' | 'guitar' | 'flute' }));
  };
  const formats = (e: Entry) => [...new Set(e.builds!.map(b => PLUGIN_FORMAT_LABEL[b.format]))].join(' · ');

  return (
    <PickerDialog<Entry> label={tr('c.ipick.title')} search={tr('c.ipick.search')} all={tr('c.ipick.all')} noPlugins={tr('c.ipick.noPlugins')}
      dest={typeof props.to.to === 'object' ? <>{tr('c.picker.replace')} <b>{props.to.to.replace}</b></>
        : <>{tr('c.picker.to')} <b>{props.to.to === 'patcher' ? tr('c.picker.patcher') : tr('c.ipick.newChannel')}</b></>}
      suggested={suggested} groups={() => NO_GROUPS} plugins={all} results={results} presets={presets}
      icon={(e, size) => <InstrumentEntryIcon e={e} size={size} />}
      choices={e => (e.builds ? tr('c.ipick.format') : undefined)}
      tag={e => (e.plugin ? [e.plugin.vendor, formats(e)].filter(Boolean).join(' · ') : 'Synkopa')}
      pluginTag={e => e.plugin?.vendor ?? 'Synkopa'}
      tip={e => (e.plugin?.unsupported ? tr('c.picker.unsupportedTip', { why: e.plugin.unsupported }) : (e.desc ? e.desc + '\n' : '') + tr('c.ipick.tip'))}
      note={e => (e.plugin?.unsupported ? tr('c.picker.unsupportedTip', { why: e.plugin.unsupported }) : e.plugin ? tr('c.picker.pluginPresets') : e.desc)}
      uses={uses}
      pinned={e => keysOf(e).some(k => memory.pins().includes(k))}
      pin={e => memory.togglePin(keysOf(e), e.name)}
      add={add} store="instrument"
      opener={() => (props.to.opener?.isConnected ? props.to.opener : undefined)}
      close={closeInstrumentPicker} />
  );
}

export function InstrumentEntryIcon(p: { e: Entry; size: number }) {
  return (
    <Show when={p.e.plugin} fallback={
      <Show when={p.e.kind} fallback={<FxTile type="patcher" size={p.size} />}>{k => <DeviceIcon d={{ t: 'inst', kind: k() }} size={p.size} />}</Show>
    }>{pl => <DeviceIcon d={pluginDevice(pl(), true)} size={p.size} />}</Show>
  );
}
