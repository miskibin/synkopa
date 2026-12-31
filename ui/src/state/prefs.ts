// User preferences kept on this computer (localStorage), applied live. The theme lives in
// ui/theme.ts; audio and MIDI devices are saved by the engine.
import { createSignal } from '../lib/reactive';
import { parseLang, setLang, type Lang } from '../lib/i18n';
import { getBackend } from '../api/backend';
import * as A from './actions';
import { U } from './ui';
import { setFullscreen } from './fullscreen';
import { setAssistant } from './mixAssist';
import { parseOverrides, type KeyOverrides } from '../lib/keymap';
import { SCALE_MODES, type ScaleMode } from '../lib/scaleLock';
import type { StaffLayout } from '../api/types';
import { applyFont, cleanFont } from '../ui/font';
import { TUNINGS, type TuningId } from '../views/score/tab';

export const RACK_LABELS = { min: 200, initial: 248, max: 336 } as const;

export interface Prefs {
  /** interface language */
  lang: Lang;
  /** interface zoom, 0.8–1.5 */
  uiScale: number;
  /** the font of interface text: '' Geist, 'system-ui' the system's own, else the name of an installed one (ui/font.ts) */
  uiFont: string;
  /** instrument icons on playlist clips */
  clipIcons: boolean;
  /** the Piano roll shows the song's key (when one is known): rows out of it dimmed, its own lifted,
   *  and the same on the roll's keyboard */
  rollKeyHl: boolean;
  /** the Piano roll's scale mode (#736): show the key, lock edits to it, or fold the grid to it */
  rollScaleMode: ScaleMode;
  /** the Score view's staves: 'auto' = the engine picks what the notes fit */
  scoreLayout: StaffLayout | 'auto';
  /** the Tab view's tuning ('auto': a bass for low parts, else a guitar), and whether it shows the staff above the tab */
  tabTuning: TuningId | 'auto';
  tabStaff: boolean;
  /** play notes while drawing / dragging them in the piano roll (and the rack's key lane), and presets
   *  while browsing them; lighting a Channel Rack step is silent, as in FL */
  noteAudition: boolean;
  /** autosave interval in minutes (0 = off): a saved project is saved to its file, one that
   *  was never saved gets a crash-recovery copy (app/src/recovery.rs) */
  autosaveMin: number;
  /** show the tool hint in the toolbar's hint line */
  hints: boolean;
  /** FL's CPU meter (load + underrun count) in the toolbar's output block, beside the volume; on
   *  by default. The underrun count is always in Settings → Audio. */
  cpuMeter: boolean;
  /** open the app in full screen (F11 toggles it any time) */
  startFullscreen: boolean;
  /** room between the Channel Rack's step buttons (state/pattern.ts RACK_SPACINGS) */
  rackLabelWidth: number;
  rackSpacing: 'normal' | 'roomy' | 'wide';
  /** FL's Channel Rack "Auto resize: Minimum height": the rack is as tall as its channels need
   *  (floating, or alone in a bottom dock strip), up to the room there is */
  rackAutoH: boolean;
  /** each channel row shows its icon before its name (right-click the rack's title bar). Off: the
   *  name gets the icon's room — long plugin names fit — and is centred */
  rackIcons: boolean;
  /** the mix assistant: while playing, inserts covering each other get a badge on their strip */
  mixAssistant: boolean;
  /** contextual "Start for me" note/chord suggestions on empty bass and chord channels in the Piano roll */
  rollSuggestions: boolean;
  /** the Ask ChatGPT button in the toolbar (F1 and Help → Ask ChatGPT work either way) */
  askButton: boolean;
  /** the toolbar clock shows minutes:seconds:centiseconds instead of bar:beat:16th (FL: click the time display) */
  clockTime: boolean;
  /** FL's "Edit patterns in > Piano roll": double-click on a playlist pattern clip that plays
   *  through one channel opens the Piano roll on that channel; off (and patterns on several
   *  channels, or none): the Channel Rack always */
  dblPatternRoll: boolean;
  /** FL's auto routing: every new channel (a sampler, a synth or plugin) also lands
   *  on a mixer insert of its own — the first free one, else a new one after the last, named and
   *  coloured after the channel */
  routeFreeInsert: boolean;
  /** the same for the channels of a MIDI or MusicXML import, as last chosen in its dialog */
  importRoute: boolean;
  /** the keyboard at the bottom of an instrument's window (the Synth, Synkopa Instruments, a Music Box, a
   *  plugin's settings): hidden until the piano button in its title bar shows it, for every such window */
  chanKeys: boolean;
  /** how wide the Mixer's strips are (right-click the Mixer's title bar): compact leaves the
   *  strip EQ out, normal shows its curve, wide also a knob per band and filter */
  mixStrip: MixStrip;
  /** the strip EQ's editor under the selected insert's effects is open */
  mixEqOpen: boolean;
  /** what the Mixer's strips show (right-click the Mixer's title bar or a strip): the insert's
   *  effects as rows (off: the rack beside the strips is the one place for them, and the faders
   *  and meters take the room) */
  mixFxRows: boolean;
  /** the strip EQ on Normal and Wide strips (its curve; knobs too on Wide) */
  mixStripEq: boolean;
  /** the values under the pan and stereo knobs */
  mixKnobVals: boolean;
  /** the fader's dB readout at the foot of a strip */
  mixDbFoot: boolean;
  /** the routing cables, send dots and "M" buttons of the maximized Mixer */
  mixRouting: boolean;
  /** Display only. The audio graph always compensates for plugin latency. */
  showPdc: boolean;
  /** the Playlist's tempo lane above the ruler (Settings → Look, View → Tempo lane); off by
   *  default. A song with a tempo map shows the lane either way (lib/tempoLane tempoLaneShown) */
  tempoLane: boolean;
  /** third-party plugins drawn as a glyph of their category, or as their initials */
  pluginIcons: 'glyph' | 'letters';
  /** workspace background shown when the Playlist is hidden (Settings → Look or right-click backdrop) */
  backdrop: BackdropStyle;
  /** subtle music-reactive glow / animation on the hidden-Playlist backdrop (respects reduced motion) */
  backdropReact: boolean;
  /** how strongly the backdrop draws, BACKDROP_INTENSITY.min..max (1 = as designed) */
  backdropIntensity: number;
  /** the project's own colours (clips, inserts, channels) or the theme's accents */
  backdropColors: 'tracks' | 'theme';
  /** section, bar, key, tempo and labels on the scenes that have them */
  backdropInfo: boolean;
  /** the styles set to calm motion (slower, softer movement): each style remembers its own */
  backdropCalm: BackdropStyle[];
  /** shortcuts moved in Settings → Keyboard (#723): command id → key, null = no key (lib/keymap.ts) */
  keys: KeyOverrides;
  /** what a start of the app opens (#694): an empty project (as it always has), the default
   *  template, or the project used last. A project the launch itself opens (a double-clicked file)
   *  or a crash copy waiting to be restored comes first */
  startup: StartupChoice;
  /** what File → New project starts from (#694): '' empty, 'genre:<id>' a song sketch Synkopa
   *  ships (state/starter.ts), 'user:<name>' one of the user's own templates */
  defaultTemplate: string;
  /** how many numbered effect slots the Mixer's effect chain shows at least (#694); the empty ones
   *  add an effect. 0: the effects and one "Add effect" slot. A display choice only: an insert
   *  holds as many effects as before */
  mixSlots: number;
}

export type StartupChoice = 'empty' | 'template' | 'last';
export const STARTUP_CHOICES: readonly StartupChoice[] = ['empty', 'template', 'last'];
/** the slot counts offered (Settings → General → Project); 10 is FL's mixer */
export const MIX_SLOT_CHOICES = [0, 4, 6, 8, 10] as const;

export type BackdropStyle = 'dots' | 'clean' | 'aurora' | 'songmap' | 'keys' | 'stage' | 'glyphs' | 'schematic' | 'train' | 'lighthouse' | 'horizon' | 'constellation' | 'harmony' | 'image';
export const BACKDROP_STYLES: readonly BackdropStyle[] = ['songmap', 'keys', 'stage', 'glyphs', 'schematic', 'train', 'lighthouse', 'horizon', 'constellation', 'harmony', 'aurora', 'dots', 'clean', 'image'];
/** The scenes drawn from the project (colours, song info and intensity apply to them). */
export const BACKDROP_SCENES: readonly BackdropStyle[] = ['songmap', 'keys', 'stage', 'glyphs', 'schematic', 'train', 'lighthouse', 'horizon', 'constellation', 'harmony'];
export const BACKDROP_INTENSITY = { min: 0.1, max: 1.6, step: 0.1 } as const;
/** Styles an older version saved that are gone now, and what replaced them. */
const BACKDROP_RENAMED: Record<string, BackdropStyle> = { pulse: 'horizon', spectrum: 'horizon' };

export type MixStrip = 'compact' | 'normal' | 'wide';
export const MIX_STRIPS: MixStrip[] = ['compact', 'normal', 'wide'];

/** the interface scales offered (Settings → Look, View → Interface scale) */
export const UI_SCALES = [0.8, 0.9, 1, 1.1, 1.25, 1.5] as const;

const KEY = 'wave.prefs';
const DEFAULTS: Prefs = { lang: 'en', uiScale: 1, uiFont: '', clipIcons: true, rollKeyHl: true, rollScaleMode: 'highlight', scoreLayout: 'auto', tabTuning: 'auto', tabStaff: true, noteAudition: true, autosaveMin: 2, hints: true, cpuMeter: true, startFullscreen: false, rackLabelWidth: RACK_LABELS.initial, rackSpacing: 'normal', rackAutoH: true, rackIcons: true, mixAssistant: true, rollSuggestions: true, askButton: true, clockTime: false, dblPatternRoll: false, routeFreeInsert: false, importRoute: true, chanKeys: false, pluginIcons: 'glyph', mixStrip: 'normal', mixEqOpen: false, mixFxRows: true, mixStripEq: false, mixKnobVals: true, mixDbFoot: true, mixRouting: true, showPdc: false, tempoLane: false, backdrop: 'dots', backdropReact: true, backdropIntensity: 1, backdropColors: 'tracks', backdropInfo: true, backdropCalm: [], keys: {}, startup: 'empty', defaultTemplate: '', mixSlots: 0 };

function load(): Prefs {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    const rackLabelWidth = Number.isInteger(v.rackLabelWidth) && v.rackLabelWidth >= RACK_LABELS.min && v.rackLabelWidth <= RACK_LABELS.max
    ? v.rackLabelWidth : RACK_LABELS.initial;
    const backdrop: BackdropStyle = (BACKDROP_STYLES as readonly string[]).includes(v.backdrop) ? v.backdrop : BACKDROP_RENAMED[v.backdrop] ?? 'dots';
    const backdropReact = typeof v.backdropReact === 'boolean' ? v.backdropReact : true;
    const backdropIntensity = typeof v.backdropIntensity === 'number' && Number.isFinite(v.backdropIntensity)
      ? Math.min(BACKDROP_INTENSITY.max, Math.max(BACKDROP_INTENSITY.min, v.backdropIntensity)) : 1;
    const backdropColors = v.backdropColors === 'theme' ? 'theme' : 'tracks';
    const backdropInfo = typeof v.backdropInfo === 'boolean' ? v.backdropInfo : true;
    const backdropCalm = Array.isArray(v.backdropCalm)
      ? [...new Set((v.backdropCalm as unknown[]).map(x => (typeof x === 'string' ? BACKDROP_RENAMED[x] ?? x : '')).filter((x): x is BackdropStyle => (BACKDROP_STYLES as readonly string[]).includes(x)))]
      : [];
    const keys = parseOverrides(v.keys);
    const startup: StartupChoice = (STARTUP_CHOICES as readonly string[]).includes(v.startup) ? v.startup : 'empty';
    const defaultTemplate = typeof v.defaultTemplate === 'string' && /^(|genre:.+|user:.+)$/.test(v.defaultTemplate) ? v.defaultTemplate : '';
    const rollScaleMode: ScaleMode = (SCALE_MODES as readonly string[]).includes(v.rollScaleMode) ? v.rollScaleMode : 'highlight';
    const mixSlots = (MIX_SLOT_CHOICES as readonly number[]).includes(v.mixSlots) ? v.mixSlots : 0;
    // Older profiles saved the entire preferences object. Keep their visible readouts.
    const showPdc = typeof v.showPdc === 'boolean' ? v.showPdc : v.showPdc === undefined && typeof v.mixRouting === 'boolean';
    const scoreLayout: Prefs['scoreLayout'] = ['grand', 'treble', 'bass'].includes(v.scoreLayout) ? v.scoreLayout : 'auto';
    const tabTuning: Prefs['tabTuning'] = v.tabTuning in TUNINGS ? v.tabTuning : 'auto';
    return { ...DEFAULTS, ...v, showPdc, rollScaleMode, scoreLayout, tabTuning, tabStaff: v.tabStaff !== false, keys, startup, defaultTemplate, mixSlots, rackLabelWidth, backdrop, backdropReact, backdropIntensity, backdropColors, backdropInfo, backdropCalm, lang: parseLang(v.lang), uiFont: cleanFont(v.uiFont), uiScale: (UI_SCALES as readonly number[]).includes(v.uiScale) ? v.uiScale : DEFAULTS.uiScale, rackSpacing: ['roomy', 'wide'].includes(v.rackSpacing) ? v.rackSpacing : 'normal', pluginIcons: v.pluginIcons === 'letters' ? 'letters' : 'glyph', mixStrip: MIX_STRIPS.includes(v.mixStrip) ? v.mixStrip : 'normal' }; } catch { return { ...DEFAULTS }; }
}

const [prefs, setPrefsSig] = createSignal<Prefs>(DEFAULTS);
export { prefs };

export function setPref<K extends keyof Prefs>(k: K, v: Prefs[K]) {
  const next = { ...prefs(), [k]: v };
  setPrefsSig(next);
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* private window */ }
  applyPref(k, next);
}

/** Every preference back to its default (tests start from here). */
export function resetPrefs() { resetKeys(Object.keys(DEFAULTS) as (keyof Prefs)[]); }

/** Settings → General → Restore defaults: what that page sets, except the language. Moved shortcuts,
 *  the interface scale and the rest of the other pages are not what the button says it resets. */
const GENERAL_KEYS: (keyof Prefs)[] = ['autosaveMin', 'startup', 'defaultTemplate', 'mixSlots', 'clockTime', 'noteAudition', 'dblPatternRoll', 'routeFreeInsert', 'mixRouting', 'showPdc', 'hints', 'askButton', 'rollSuggestions', 'mixAssistant'];
export function resetGeneralPrefs() { resetKeys(GENERAL_KEYS); }

function resetKeys(keys: (keyof Prefs)[]) {
  const next = { ...prefs(), ...Object.fromEntries(keys.map(k => [k, DEFAULTS[k]])) } as Prefs;
  setPrefsSig(next);
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* private window */ }
  for (const k of keys) applyPref(k, next);
}

let timer: ReturnType<typeof setInterval> | null = null;

function applyPref(k: keyof Prefs, p: Prefs) {
  if (k === 'lang') setLang(p.lang);
  // off: no hint line under the menus, and no status / hint line at the bottom of the Channel
  // rack and the Piano roll either (styles.css `.nohints`)
  if (k === 'hints' && typeof document !== 'undefined') document.documentElement.classList.toggle('nohints', !p.hints);
  if (k === 'uiScale') void applyScale(p.uiScale);
  if (k === 'uiFont') applyFont(p.uiFont);
  // switching it on (or off) in Settings shows what it does now, not only at the next start
  if (k === 'startFullscreen') void setFullscreen(p.startFullscreen);
  if (k === 'mixAssistant') void setAssistant(p.mixAssistant);
  if (k === 'autosaveMin') {
    if (timer) clearInterval(timer);
    timer = null;
    // the autosave is a recovery snapshot (recovery.rs), saved project or not: it never writes
    // over the project's own file, so the last save stays as the user made it
    if (p.autosaveMin > 0) timer = setInterval(() => {
      if (U.openingProject) return;
      void A.recoveryTick(); // also drops a stale snapshot once nothing is unsaved
    }, p.autosaveMin * 60_000);
  }
}

async function applyScale(z: number) {
  // the webview's own zoom keeps text crisp; a browser (or a refusing webview) falls back to CSS zoom.
  // The saved scale is applied at startup, before the backend is up: wait for it (be() would throw
  // and the scale silently stayed at 100% on every launch).
  const b = await getBackend();
  if (await b.win?.setZoom(z) === true) {
    // the detached panels' windows are webviews of their own: they follow (and new ones open at it)
    await b.setDetachedZoom(z).catch(() => {});
    return;
  }
  // CSS zoom. 100vh is measured before the zoom, so the app would be z times the window's
  // height and its bottom (the mixer) cut off: --ui-zoom lets the layout divide it back out.
  const st = document.documentElement.style as CSSStyleDeclaration & { zoom: string };
  st.zoom = z === 1 ? '' : String(z);
  if (z === 1) st.removeProperty('--ui-zoom'); else st.setProperty('--ui-zoom', String(z));
}

/** Load and apply saved preferences. Call once at startup. */
export function initPrefs() {
  const p = load();
  setPrefsSig(p);
  setLang(p.lang);
  // full screen needs the window (the backend): main.tsx applies it once that is up
  for (const k of Object.keys(p) as (keyof Prefs)[]) if (k !== 'startFullscreen' && p[k] !== DEFAULTS[k]) applyPref(k, p);
  // autosave is a timer, not a value: it must start at the default interval too (it never ran
  // until the setting was changed once)
  if (p.autosaveMin === DEFAULTS.autosaveMin) applyPref('autosaveMin', p);
}
