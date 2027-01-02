import { AudibilityLight } from '../ui/AudibilityLight';
// Channel settings window (FL "Channel settings"): click a Channel Rack name to see what makes
// the sound — the synth, Synkopa Instruments or a hosted VST3 instrument (its editor and parameters) — plus level,
// pan, root key, mixer routing and a keyboard to play it.
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { createSignal, effect } from '../lib/reactive';
import { VOL_UNITY, type AutoTarget, type Channel, type Id } from '../api/types';
import { clamp, panText, volText } from '../lib/format';
import { GUITAR_RANGE, guitarSwitches } from '../lib/guitar';
import { t, type TranslationKey } from '../lib/i18n';
import { noteName } from '../lib/pitch';
import { autoDisplay, autoTweak, autoWheel, controlMenu, isAutomated, isOverridden, paramMenu, type Tweak } from '../state/automation';
import { locateMatches } from '../state/locate';
import { commit } from '../state/edit';
import { audition, chanAudible, chanById, chanOp, channels, selectChannel, toggleChanMute, toggleChanSolo } from '../state/pattern';
import { layerRank, removeWin, updateWin, win } from '../state/winOrder';
import { isMobile } from '../state/mobile';
import { docked, say, setU, tucked, U, type ChannelWin } from '../state/ui';
import { showInsert } from '../state/mixView';
import { ChannelIcon } from '../ui/ChannelIcon';
import { Knob, type KnobSize } from '../ui/Knob';
import { PianoKeys } from '../ui/PianoKeys';
import { InsertPicker } from '../ui/InsertPicker';
import { PluginBody } from './FxWindow';
import { KEYS_DEFAULT_INSTRUMENT } from '../api/types';
import { keysInstrument } from '../lib/keysCatalog';
import { KeysPanel, keysKeyboard } from './KeysPanel';
import { MusicBoxPanel } from './MusicBoxPanel';
import { ChoirPanel } from './ChoirPanel';
import { GuitarPanel } from './GuitarPanel';
import { FlutePanel } from './FlutePanel';
import { PianoPanel } from './PianoPanel';
import { ResonatorPanel } from './ResonatorPanel';
import { SynthPanel } from './SynthPanel';
import { HybridPanel } from './HybridPanel';
import { S } from '../state/store';
import { closeEditor, openSampleEditor } from '../state/actions';
import { showPlugin, togglePlugin } from '../state/pluginWindows';
import { canShowPlugin, flipToPlugin } from '../state/pluginHeader';
import { WindowBoundary } from '../ui/PanelBoundary';
import { FunctionsPage, funcActive, funcRange } from './ChannelFunc';
import { ChannelFrame } from './ChannelFrame';
import { ICONS } from '../ui/icons';
import { prefs, setPref } from '../state/prefs';

/** The insert a channel is heard on: its own, else the track of the first playlist clip of a pattern with its
 *  notes (rt.rs `ChanRt::heard`); null when it plays nowhere yet. */
export function chanHeardInsert(c: Channel): Id | null {
  if (c.func?.patchOwner != null && c.func.layer) return c.func.layer.bus;
  if (c.insert != null) return c.insert;
  const pats = new Set(S.project.patterns.filter(p => p.notes.some(n => n.ch === c.id)).map(p => p.id));
  const first = S.project.clips.filter(x => x.kind === 'pat' && pats.has(x.ref)).sort((a, b) => a.start - b.start)[0];
  return first ? S.project.tracks[first.track]?.insert ?? null : null;
}

/**
 * The gear in the header of an instrument with an interface of its own (the Synth, Synkopa Instruments,
 * a Music Box, a plugin), FL's wrench: the channel's Functions in the window's body, and the instrument
 * again on a second click. A dot on it says something there changes how the notes play. The Sampler has
 * pages of its own, so Functions is one of its tabs.
 */
export function FuncGear(props: { open: () => boolean; active: () => boolean; toggle: () => void }) {
  return <button class={['iconbtn fngear', { on: props.open() }]} data-func-gear aria-pressed={props.open() ? 'true' : 'false'} aria-label={t('b.fn.tab')}
    title={t(props.active() ? 'b.fn.gearOn' : 'b.fn.gearOff')} onClick={props.toggle}>
    <svg width="15" height="15" viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS.gear} fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" /></svg>
    <Show when={props.active()}><i class="fndot" /></Show>
  </button>;
}

/** The sampler uses the sample editor. All other instruments have a window per channel. */
export function chanWin(id?: Id) {
  const ed = U.editor, w = win(id);
  if (ed?.kind === 'channel' && (id === ed.id || (id == null && (!w || (ed.z ?? 0) > w.z)))) return ed;
  return w;
}

function chanFront(w: ChannelWin) {
  if (w.z === U.zTop && !tucked(w.z)) return;
  const z = U.zTop + 1;
  setU('zTop', z);
  updateWin(w.id, { z });
}

/** The channel window's width for an instrument kind. */
function windowWidth(kind: Channel['kind']): number {
  const W = window.innerWidth - 20;
  return kind === 'hybrid' ? Math.min(1180, W) : kind === 'synth' ? Math.min(1060, W) : kind === 'keys' ? Math.min(850, W) : kind === 'resonator' ? 960 : kind === 'piano' || kind === 'choir' || kind === 'guitar' || kind === 'flute' ? Math.min(980, W) : kind === 'musicbox' ? 760 : kind === 'plugin' ? Math.min(640, W) : Math.min(620, W);
}

/**
 * Show the channel's instrument and never close it (FL's Replace opens the new instrument at once): a plugin its own
 * window (else Synkopa's), a sampler its editor, any other instrument the channel window, in front and on its
 * instrument page. `was`: the channel window before the edit (replacing a sampler closes its editor); one that showed
 * this channel keeps its place and takes the new instrument's width.
 */
export function showChannelWindow(id: Id, was = chanWin(id)) {
  const c = chanById(id); if (!c) return;
  if (c.kind === 'plugin') {
    closeChannelWindow(id);
    void showPlugin(id, () => toggleChannelWindow(id, true));
    return;
  }
  openChannelWindow(c, was);
}

/** A second click on a channel toggles only its own window. Settings always opens or raises it. */
export function toggleChannelWindow(id: Id, settings = false) {
  const c = chanById(id); if (!c) return;
  if (c.kind === 'plugin' && !settings) { togglePlugin(id, () => toggleChannelWindow(id, true)); return; }
  const was = chanWin(id);
  if (!settings && was && !tucked(was.z)) { closeChannelWindow(id); return; }
  openChannelWindow(c, was);
}

function openChannelWindow(c: Channel, was: ReturnType<typeof chanWin>) {
  const { id, kind } = c;
  const width = windowWidth(kind);
  const existing = win(id);
  if (existing && kind !== 'sample') {
    updateWin(id, { functions: false, w: kind === 'plugin' ? existing.w : width });
    chanFront(existing);
    return;
  }
  // beside the Channel Rack: the floating window, or the docked panel's place on screen
  const dk = docked('rack') ? document.querySelector('.rackwin')?.getBoundingClientRect() : undefined;
  const r = dk ? { x: dk.left, y: dk.top, w: dk.width } : U.rackWin, W = window.innerWidth;
  const center = Math.max(20, (W - width) / 2);
  // When the whole Rack won't fit alongside, leave its channel names accessible.
  let x = center, y = kind === 'synth' || kind === 'hybrid' ? 70 : 110;
  if (r && r.x + r.w + 8 + width <= W - 10) { x = r.x + r.w + 8; y = r.y; }
  else if (r && r.x - 8 - width >= 10) { x = r.x - 8 - width; y = r.y; }
  else {
    const names = document.querySelector(r ? '.rackwin .cname' : '[data-instrument-channel] .nm')?.getBoundingClientRect();
    if (names?.width && names.right > center && names.left < center + width) {
      x = Math.min(names.right + 8, Math.max(0, W - width - 10));
      // Leave the Rack's close button reachable when the windows overlap.
      if (r) y = Math.max(y, Math.min(r.y + 46, window.innerHeight - 200));
    }
  }
  // Stagger the headers so the previous window can still be grabbed.
  let pos = was ?? { x, y };
  if (!was && !isMobile()) {
    for (let i = 0; i < 8; i++) {
      pos = { x: clamp(x + i * 44, 0, Math.max(0, W - width)), y: Math.min(y + i * 44, Math.max(y, window.innerHeight - 200)) };
      if (!U.channelWins.some(w => Math.abs(w.x - pos.x) < 80 && Math.abs(w.y - pos.y) < 42)) break;
    }
  }
  if (kind === 'sample') {
    if (isMobile()) setU('channelWins', []);
    else if (existing) removeWin(id);
    openSampleEditor({ kind: 'channel', id }, pos);
    return;
  }
  if (U.editor?.kind === 'channel' && (U.editor.id === id || isMobile())) closeEditor();
  const z = U.zTop + 1;
  const w = { id, x: clamp(pos.x, 0, Math.max(0, W - width)), y: pos.y, w: width, z };
  setU({ zTop: z, channelWins: isMobile() ? [w] : [...U.channelWins, w] });
}

export function closeChannelWindow(id = chanWin()?.id) {
  if (id == null) return;
  if (U.editor?.kind === 'channel' && U.editor.id === id) closeEditor();
  if (win(id)) removeWin(id);
}

export function ChannelWindow() {
  return <For each={U.channelWins}>{w => <InstrumentWindow w={w} />}</For>;
}

function InstrumentWindow(props: { w: ChannelWin }) {
  const w = props.w;
  const front = () => {
    chanFront(w);
    if (chanById(w.id)?.func?.patchOwner == null) selectChannel(w.id);
  };
  const move = (x: number, y: number) => updateWin(w.id, { x, y });
  const close = () => removeWin(w.id);
  effect(() => {
    const c = chanById(w.id);
    if (c?.kind === 'sample') openSampleEditor({ kind: 'channel', id: c.id }, w);
    if (!c || c.kind === 'sample') close();
  });
  return (
    <div class={['tuck', { hidden: !isMobile() && tucked(w.z) }]}>
      <Show when={chanById(w.id)}>
        {c => (
          <WindowBoundary name={t('d.ui.pn.chan')} class="chanwin" geom={() => w} z={layerRank(w.z)}
            front={front} close={close} closeTip={t('b.cw.close')} move={move}>
            <Body w={w} c={c()} front={front} move={move} close={close} />
          </WindowBoundary>
        )}
      </Show>
    </div>
  );
}

function Body(props: { w: ChannelWin; c: Channel; front: () => void; move: (x: number, y: number) => void; close: () => void }) {
  const c = () => chanById(props.c.id) ?? props.c;
  const live = () => chanById(props.c.id)!;
  const [toolbar, setToolbar] = createSignal<HTMLDivElement | undefined>(undefined);
  const inlineHybrid = () => c().kind === 'hybrid' && props.w.w >= 980 && !props.w.functions;
  const channelTitle = () => {
    const ch = c();
    if (ch.kind === 'keys') {
      const instrument = keysInstrument(ch.keys.instrument ?? KEYS_DEFAULT_INSTRUMENT)?.name;
      return instrument && ch.name !== instrument ? ch.name + ' · ' + instrument : ch.name;
    }
    return inlineHybrid() && ch.kind === 'hybrid' && ch.name === ch.hybrid.preset ? '' : ch.name;
  };
  const plugin = () => { const x = c(); return x.kind === 'plugin' ? x.plugin : undefined; };
  return (
    <ChannelFrame geom={() => props.w} front={props.front} move={props.move} close={props.close} closeTip={t('b.cw.close')} channelId={c().id}
      icon={<ChannelIcon c={c()} size={14} deviceSize={18} />} color={c().color} name={channelTitle()}
      toolbar={<Show when={inlineHybrid()}><div class="hyb-host" ref={el => { setToolbar(el); }} /></Show>}
      description={inlineHybrid() || c().kind === 'keys' ? '' : t(c().kind === 'synth' ? 'b.cw.kSynth' : c().kind === 'hybrid' ? 'b.cw.kHybrid' : c().kind === 'plugin' ? 'b.cw.kPlugin' : c().kind === 'musicbox' ? 'b.cw.kMusicBox' : c().kind === 'resonator' ? 'b.cw.kResonator' : c().kind === 'piano' ? 'd.gp.windowKind' : c().kind === 'choir' ? 'd.ch.windowKind' : c().kind === 'guitar' ? 'd.gt.windowKind' : c().kind === 'flute' ? 'd.fl.pick' : 'b.cw.kKeys')}
      showInsert={() => showInsert(chanHeardInsert(c()) ?? 0)}
      // first in the title bar, where FL has its wrench: the instrument fills the body, the gear swaps it for what the channel does to its notes
      lead={<FuncGear open={() => !!props.w.functions} active={() => funcActive(c())} toggle={() => updateWin(props.w.id, { functions: !props.w.functions })} />}
      // a plugin's and a Music Box's root (the pitch of their steps) has no other home while the
      // keyboard is hidden: a Root knob beside the levels, as the Synth's beside its panel
      strip={<ChannelHeadStrip channel={c} pitch={<Show when={c().kind === 'plugin' || c().kind === 'musicbox' || c().kind === 'resonator'}><ChannelRootKnob channel={c()} head /></Show>} insert={
        <Show when={c().func?.patchOwner == null} fallback={<button class="smallbtn" onClick={() => showInsert(chanHeardInsert(c()) ?? 0)}>Patcher</button>}>
        <InsertPicker value={c().insert} nullLabel={t('b.cw.likeClipTrack')} ops={id => [chanOp(live(), { insert: id })]} label={t('b.pe.mixCh')} free={{ name: c().name, color: c().color }}
          wheelKey={'cwroute' + props.c.id} title={t('b.cw.mixerTip')} /></Show>} />}
      // the keyboard under the instrument, off until asked for, for every instrument window (a tall synth wants the room)
      actions={<button class={['iconbtn cwkeys', { on: prefs().chanKeys }]} data-chan-keys aria-pressed={prefs().chanKeys ? 'true' : 'false'} aria-label={t('b.cw.keys')} title={t('b.cw.keysTip')}
        onClick={() => { const on = !prefs().chanKeys; setPref('chanKeys', on); say(t(on ? 'b.cw.keysOn' : 'b.cw.keysOff')); }}>
        <svg width="16" height="13" viewBox="0 0 16 13" aria-hidden="true"><rect x="1" y="1" width="14" height="11" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.3" /><path d="M5.7 7.5V12M10.3 7.5V12" stroke="currentColor" stroke-width="1.1" /><path d="M4.4 1h2.6v6.5H4.4zM9 1h2.6v6.5H9z" fill="currentColor" /></svg>
      </button>}
      preview={{ act: () => audition(c().id, undefined, 0.9, true) }}
      // the plugin's own window again, in this window's place (the reverse of its header's gear)
      after={<Show when={c().kind === 'plugin' && canShowPlugin(c().id)}>
        <button class="chip cwplug" title={t('b.cw.pluginTip')} onClick={() => void flipToPlugin(c().id, props.close)}>{t('b.cw.plugin')}</button>
      </Show>}
      // on a screen too short for the whole window, the body scrolls under a title bar that stays put
      boundary={t('d.ui.pn.chan')} scroll>
        <Show when={!!props.w.functions}><FunctionsPage channel={c} /></Show>
        <div style={{ display: !!props.w.functions ? 'none' : 'contents' }}>
        <Show when={c().kind === 'synth'}><SynthPanel c={c()} side={<ChannelRootKnob channel={c()} size="sm" />} /></Show>
        <Show when={c().kind === 'hybrid'}><HybridPanel c={c()} toolbar={inlineHybrid() ? toolbar() : undefined} side={<ChannelRootKnob channel={c()} head />} /></Show>
        <Show when={c().kind === 'keys' && c()}>{k => <KeysPanel c={k() as Extract<Channel, { kind: 'keys' }>} />}</Show>
        <Show when={c().kind === 'musicbox' && c()}>{k => <MusicBoxPanel c={k() as Extract<Channel, { kind: 'musicbox' }>} />}</Show>
        <Show when={c().kind === 'piano' && c()}>{k => <PianoPanel c={k() as Extract<Channel, { kind: 'piano' }>} />}</Show>
        <Show when={c().kind === 'choir' && c()}>{k => <ChoirPanel c={k() as Extract<Channel, { kind: 'choir' }>} />}</Show>
        <Show when={c().kind === 'guitar' && c()}>{k => <GuitarPanel c={k() as Extract<Channel, { kind: 'guitar' }>} />}</Show>
        <Show when={c().kind === 'flute' && c()}>{k => <FlutePanel c={k() as Extract<Channel, { kind: 'flute' }>} />}</Show>
        <Show when={c().kind === 'resonator' && c()}>{k => <ResonatorPanel c={k() as Extract<Channel, { kind: 'resonator' }>} />}</Show>
        {/* keyed by the plugin class: a replaced instrument gets a fresh list, an edit elsewhere keeps its editor open */}
        <Show when={plugin()?.cid} keyed>
          {_cid => <PluginBody id={c().id} plugin={plugin()} instrument />}
        </Show>
        </div>
        <Show when={prefs().chanKeys}>
          <Show when={c().kind === 'keys'} fallback={
            <PianoKeys player={{ ch: c().id }} lo={c().kind === 'musicbox' ? 48 : c().kind === 'piano' ? 21 : c().kind === 'guitar' ? 24 : 36} hi={c().kind === 'musicbox' || c().kind === 'piano' ? 108 : 96} root={c().root} range={funcRange(c()) ?? (c().kind === 'guitar' ? GUITAR_RANGE : undefined)} switches={c().kind === 'guitar' ? guitarSwitches() : undefined}
              onRoot={key => { commit([chanOp(live(), { root: key })], t('b.cw.rootCh')); say(t('b.pk.rootSay', { name: c().name, note: noteName(key) })); }} />
          }>
            {/* Synkopa Instruments plays every key at its own pitch (no root): the keyboard shows the instrument's range and keyswitches */}
            <PianoKeys player={{ ch: c().id }} lo={21} hi={108} range={funcRange(c()) ?? keysKeyboard(c() as Extract<Channel, { kind: 'keys' }>).range}
              switches={keysKeyboard(c() as Extract<Channel, { kind: 'keys' }>).switches} />
          </Show>
        </Show>
    </ChannelFrame>
  );
}

/** The channel's LED (FL), in its Channel Rack row and its window's header: lit = it plays. Click = on / off, Ctrl+click or right-click = solo. */
export function ChannelLed(props: { channel: () => Channel }) {
  const c = props.channel;
  const audible = () => chanAudible(c(), channels());
  return <AudibilityLight class="rkled" name={c().name} audible={audible()} muted={!!c().mute} solo={!!c().solo}
    onToggle={() => toggleChanMute(c())} onSolo={() => toggleChanSolo(c())} />;
}

/**
 * A channel window's header strip (FL's channel settings strip), the same for every kind of channel:
 * the LED, pan, volume, then `pitch` where the channel has one, and the mixer box.
 */
export function ChannelHeadStrip(props: { channel: () => Channel; pitch?: JSX.Element; insert: JSX.Element }) {
  return <>
    <ChannelLed channel={props.channel} />
    <ChannelLevelKnobs channel={props.channel()} head />
    {props.pitch}
    {props.insert}
  </>;
}

function ChannelKnob(props: { channel: Channel; lab: TranslationKey; undoLab: TranslationKey; position: () => number; text: () => string; patch: (v: number) => Partial<Channel>; def: number; zero?: number; target?: () => AutoTarget; color?: string; size?: KnobSize; headerValueChars?: number }) {
  const { lab, undoLab, position, text, patch, def, zero, target } = props;
  let g: Tweak | null = null;
  const staticOps = (v: number) => [chanOp(props.channel, patch(v))];
  const reset = () => commit([chanOp(props.channel, patch(def))], t(undoLab));
  return (
    <Knob key={'cw' + lab + props.channel.id} size={props.size} headerValueChars={props.headerValueChars} color={props.color} label={t(lab)} title={t('b.cw.knobTitle')} t={position} text={text}
      automated={() => !!target && isAutomated(target())}
      overridden={() => !!target && isOverridden(target())}
      locate={() => !!target && locateMatches(target())}
      onMenu={(x, y) => target ? paramMenu(x, y, target(), reset, props.channel.color) : controlMenu(x, y, props.channel.name + ' · ' + t(lab), reset, t('a.au.noRoot'))}
      zero={zero != null ? () => zero : undefined}
      onStart={() => { g = autoTweak(target?.() ?? null, t(undoLab), staticOps); }}
      onChange={v => { g?.move(v); say(props.channel.name + ' · ' + t(lab).toLowerCase() + ' ' + text()); }}
      onEnd={() => { g?.end(); g = null; }}
      onReset={reset}
      onWheel={v => autoWheel(target?.() ?? null, 'cw' + lab + props.channel.id, t(undoLab), v, staticOps)} />
  );
}

/** Pan then volume (`head`: the header's small knobs, FL's order). */
export function ChannelLevelKnobs(props: { channel: Channel; sample?: boolean; head?: boolean }) {
  const volT = () => ({ kind: 'chanVol' as const, id: props.channel.id });
  const panT = () => ({ kind: 'chanPan' as const, id: props.channel.id });
  const vol = () => autoDisplay(volT()) ?? props.channel.vol;
  const pan = () => autoDisplay(panT()) ?? props.channel.pan;
  const size = props.head ? 'hd' as const : undefined;
  return <>
    <ChannelKnob channel={props.channel} size={size} lab={props.sample || props.head ? 'd.smp.k.pan' : 'b.cw.pan'} undoLab="b.cw.panCh" position={() => (pan() + 1) / 2} text={() => panText(pan())}
      patch={t => ({ pan: Math.round(clamp(t * 2 - 1, -1, 1) * 100) / 100 })} def={0.5} zero={0.5} target={panT} color="var(--pan)" />
    <ChannelKnob channel={props.channel} size={size} headerValueChars={9} lab={props.sample || props.head ? 'd.smp.k.vol' : 'b.cw.vol'} undoLab="b.cw.volCh" position={vol} text={() => volText(vol())}
      patch={t => ({ vol: Math.round(clamp(t, 0, 1) * 10000) / 10000 })} def={VOL_UNITY} target={volT} />
  </>;
}

/** The channel's root note (`head`: the header's small knob, beside pan and volume). */
export function ChannelRootKnob(props: { channel: Channel; head?: boolean; size?: 'sm' | 'md' | 'hd' }) {
  const lo = 24, hi = 96;
  return <ChannelKnob channel={props.channel} size={props.size ?? (props.head ? 'hd' : undefined)} lab={props.head ? 'b.cw.rootHd' : 'b.cw.root'} undoLab="b.cw.rootCh" position={() => (props.channel.root - lo) / (hi - lo)}
    text={() => noteName(props.channel.root)} patch={t => ({ root: Math.round(lo + clamp(t, 0, 1) * (hi - lo)) })} def={(60 - lo) / (hi - lo)} />;
}
