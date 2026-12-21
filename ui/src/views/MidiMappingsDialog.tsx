// "MIDI mappings" (Ctrl+Alt+M, File menu): every hardware control link in one place.
// - Top: the ports (the keyboard, an optional separate control port) and a live "MIDI in"
//   strip — what the hardware is sending right now, so "my button isn't detected" can be
//   answered by looking (a button sending Program Change shows up as such).
// - Parameters: one row per link, project and app-wide, reading like a sentence: on/off, the
//   source (channel and CC), what the control is (knob, encoder, button), the target, its range,
//   formula, locate, invert, remove. Every project edit is one `setCcMaps` undo step; a global
//   one goes to the app-level list.
// - Buttons: the twelve app actions a hardware button can run, each with Learn / Remove.
import { For, Show, onCleanup } from 'solid-js';
import { createSignal, watch } from '../lib/reactive';
import { t } from '../lib/i18n';
import { resolveSelTarget, targetLabel } from '../lib/automation';
import {
  ENCODER_MODES, MAX_CC_SMOOTH_MS, MIDI_ACTIONS, type AutoTarget, type CcControl, type CcCurve, type MidiAction, type MidiDevice, type MidiMap,
} from '../api/types';
import { be } from '../api/backend';
import {
  buttonLabel, chLabel, controlLabel, encoderLabel, mapSourceLabel, monitorLabel, sourceLabel,
} from '../lib/midiSource';
import { detectAkaiControlPort, detectProfilePort, applyTransportProfile, transportProfiles } from '../lib/midiTransportProfiles';
import { editMap, mapsHearing, removeMap, shadowed, type MapScope } from '../state/midiMaps';
import { armActionLearn, cancelLearn, learnHint, learning } from '../state/midiLearn';
import {
  actionConfig, actionsBusy, actionsError, bindingOf, installProfile, removeActionBinding, selectControlInput,
} from '../state/midiActions';
import { monitorEntries, watchMidiMonitor } from '../state/midiMonitor';
import { midiStatus } from '../state/midi';
import { clearLocate, locateReq, pulseLocate } from '../state/locate';
import { openLocateSurface } from '../state/locateSurface';
import { findFx, S } from '../state/store';
import { U, openMenu, setU, type MenuItem } from '../state/ui';
import { NumField } from '../ui/Knob';
import { ChannelIcon } from '../ui/ChannelIcon';
import { McuSurfaceSection } from './McuSurfaceSection';
import { DeviceIcon, fxDevice } from '../ui/deviceIcons';
import { Icon, ICONS } from '../ui/icons';
import { DialogBoundary, savesOrUndoes } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';
import { DemoMessage } from '../ui/DownloadSynkopa';

const close = () => setU('midiMaps', false);

/** Save and undo stay the app's; Ctrl+Alt+M reaches the app's chain too — ONE owner for the
 *  toggle, so a keystroke can never both close the dialog and reopen it. */
const mmPassKeys = (e: KeyboardEvent) =>
  savesOrUndoes(e) || ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && e.code === 'KeyM');

const labelOf = (m: MidiMap) => targetLabel(S.project, S.catalog, m.target);
const kindOf = (m: MidiMap): CcControl => m.control ?? { kind: 'knob' };
const put = (m: MidiMap, scope: MapScope, f: (x: MidiMap) => MidiMap, key: Parameters<typeof t>[0]) =>
  editMap(m.id, scope, f, t(key, { label: labelOf(m) }));

// ---------------------------------------------------------------- row pieces

/** The source: "Ch 1 · CC 74". Its menu switches between the learned channel and any channel
 *  (a controller whose scenes send the same CCs on other channels). */
function SourceBtn(props: { m: MidiMap; scope: MapScope }) {
  const open = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuItem[] = [
      { t: 'title', label: t('d.mm.chMenu') },
      { t: 'item', label: t('d.mm.anyChLong'), checked: props.m.channel == null,
        act: () => put(props.m, props.scope, x => { const { channel: _c, ...rest } = x; return rest; }, 'a.au.ccChannel') },
      ...Array.from({ length: 16 }, (_, ch) => ({
        t: 'item' as const, label: chLabel(ch), checked: props.m.channel === ch,
        act: () => put(props.m, props.scope, x => ({ ...x, channel: ch }), 'a.au.ccChannel'),
      })),
    ];
    openMenu(r.left, r.bottom + 4, items, 200);
  };
  return (
    <button class="mm-src" data-mm-src title={t('d.mm.srcTip')} onClick={open}>{mapSourceLabel(props.m)}</button>
  );
}

/** What the control is: knob, encoder (three encodings) or button (toggle / follow). A wrong
 *  guess of the learn is corrected here. */
function KindBtn(props: { m: MidiMap; scope: MapScope }) {
  const set = (c: CcControl) => put(props.m, props.scope, x => {
    const { control: _c, ...rest } = x;
    return c.kind === 'knob' ? rest : { ...rest, control: c };
  }, 'a.au.ccKind');
  const is = (c: CcControl) => JSON.stringify(kindOf(props.m)) === JSON.stringify(c);
  const open = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuItem[] = [
      { t: 'title', label: t('d.mm.kindMenu') },
      { t: 'item', label: t('d.mm.kind.knob'), title: t('d.mm.kindTip.knob'), checked: is({ kind: 'knob' }), act: () => set({ kind: 'knob' }) },
      { t: 'sec', label: t('d.mm.kind.encoder') },
      ...ENCODER_MODES.map(mode => ({
        t: 'item' as const, label: encoderLabel(mode), title: t(`d.mm.encTip.${mode}`), checked: is({ kind: 'encoder', mode }),
        act: () => set({ kind: 'encoder', mode }),
      })),
      { t: 'sec', label: t('d.mm.kind.button') },
      ...(['toggle', 'follow'] as const).map(mode => ({
        t: 'item' as const, label: buttonLabel(mode), title: t(`d.mm.btnTip.${mode}`), checked: is({ kind: 'button', mode }),
        act: () => set({ kind: 'button', mode }),
      })),
    ];
    openMenu(r.left, r.bottom + 4, items, 260);
  };
  return <button class="mm-kind" data-mm-kind title={t('d.mm.kindTipRow')} onClick={open}>{controlLabel(props.m.control)}</button>;
}

/** One glyph per formula preset: the shape of the travel→value curve (16×12, value up). */
const CURVE_PATHS: Record<CcCurve, string> = {
  linear: 'M1 11 L15 1',
  inverted: 'M1 1 L15 11',
  logScale: 'M1 11 Q1.5 2 15 1',
  invertedLog: 'M1 11 Q14.5 10 15 1',
  switch: 'M1 11 L8 11 L8 1 L15 1',
  steppy: 'M1 11 L5 11 L5 8 L9 8 L9 5 L13 5 L13 1 L15 1',
  firstHalf: 'M1 11 L15 6',
  lastHalf: 'M1 6 L15 1',
};
const CURVES: CcCurve[] = ['linear', 'inverted', 'logScale', 'invertedLog', 'switch', 'steppy', 'firstHalf', 'lastHalf'];

/** The formula button: the curve's glyph; its menu holds FL's eight presets and the smoothing time. */
function CurveBtn(props: { m: MidiMap; scope: MapScope }) {
  const curve = () => props.m.curve ?? 'linear';
  const open = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuItem[] = [
      { t: 'title', label: t('d.mm.curve') },
      ...CURVES.map(k => ({
        t: 'item' as const, label: t(`d.mm.curve.${k}`), title: t(`d.mm.curveTip.${k}`), checked: curve() === k,
        act: () => { if (curve() !== k) put(props.m, props.scope, x => ({ ...x, curve: k }), 'a.au.ccCurve'); },
      })),
      { t: 'sec', label: t('d.mm.smooth') },
      { t: 'rename', value: String(props.m.timeMs ?? 0), done: v => {
        const s = v.trim();
        if (!/^\d{1,4}$/.test(s) || Number(s) > MAX_CC_SMOOTH_MS) return;
        put(props.m, props.scope, x => ({ ...x, timeMs: Number(s) }), 'a.au.ccSmooth');
      } },
    ];
    openMenu(r.left, r.bottom + 4, items, 420);
  };
  return (
    <button class="mm-btn mm-curve" title={t('d.mm.curveTipRow')} aria-label={t('d.mm.curveTipRow')} onClick={open}>
      <svg width="16" height="12" viewBox="0 0 16 12" aria-hidden="true">
        <path d={CURVE_PATHS[curve()]} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
      </svg>
    </button>
  );
}

/** A glyph for what the link drives: the effect's or channel's own icon, a speaker or arrows. */
const VOL = 'M4 9h4l5-4v14l-5-4H4z M16.5 8.5a5 5 0 0 1 0 7';
const PAN = 'M3 12h18 M7 8l-4 4 4 4 M17 8l4 4-4 4';
function Glyph(props: { target: AutoTarget }) {
  return <>{glyphOf(props.target)}</>; // read in JSX: a target edit redraws it
}
function glyphOf(tg: AutoTarget) {
  if (tg.kind === 'fx' || tg.kind === 'plugin' || tg.kind === 'mix') {
    const fx = findFx(tg.fxId);
    return fx ? <DeviceIcon d={fxDevice(fx.f)} size={15} /> : <Icon d={ICONS.vst} />;
  }
  if (tg.kind === 'selChanVol' || tg.kind === 'selChanPan') return <Icon d={tg.kind === 'selChanPan' ? PAN : VOL} />;
  const chanId = 'chanId' in tg ? tg.chanId : tg.id;
  const ch = tg.kind === 'chanVol' || tg.kind === 'chanPan' || tg.kind === 'synth' || tg.kind === 'keys' || tg.kind === 'musicBox' || tg.kind === 'resonator' || tg.kind === 'pluginInst'
    ? S.project.channels?.find(c => c.id === chanId) : undefined;
  if (ch) return <ChannelIcon c={ch} size={13} deviceSize={13} />;
  const pan = tg.kind === 'insertPan' || tg.kind === 'clipPan' || tg.kind === 'insertWidth';
  return <Icon d={pan ? PAN : VOL} />;
}

/** The dual-handle travel: one visual for the pair of numbers beside it. An inverted map renders
 *  sorted handles; each end edits the field it stands for, so the slider never un-inverts a row.
 *  Handles take the arrows (Shift = 5) like the numbers. */
function RangeSlider(props: { m: MidiMap; scope: MapScope }) {
  const inverted = () => props.m.min > props.m.max;
  const [at, setAt] = createSignal<[number, number] | null>(null);
  let trackEl!: HTMLDivElement;
  const live = (): [number, number] => at() ?? [Math.round(Math.min(props.m.min, props.m.max) * 127), Math.round(Math.max(props.m.min, props.m.max) * 127)];
  const whichOf = (end: 'lo' | 'hi'): 'min' | 'max' => ((end === 'lo') === !inverted() ? 'min' : 'max');
  const ccAt = (clientX: number) => {
    const r = trackEl.getBoundingClientRect();
    return Math.max(0, Math.min(127, Math.round((clientX - r.left) / Math.max(1, r.width) * 127)));
  };
  const write = (end: 'lo' | 'hi', cc: number) => {
    const cur = live();
    setAt(end === 'lo' ? [Math.min(cc, cur[1]), cur[1]] : [cur[0], Math.max(cc, cur[0])]);
  };
  const commit = () => {
    const next = at();
    setAt(null);
    if (!next) return;
    put(props.m, props.scope, x => (x.min > x.max
      ? { ...x, min: next[1] / 127, max: next[0] / 127 }
      : { ...x, min: next[0] / 127, max: next[1] / 127 }), 'a.au.ccRange');
  };
  const start = (end: 'lo' | 'hi') => (e: PointerEvent) => {
    if (e.button !== 0) return; // a right-click is not an edit
    e.preventDefault(); e.stopPropagation();
    write(end, ccAt(e.clientX));
    const move = (ev: PointerEvent) => write(end, ccAt(ev.clientX));
    const off = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
    };
    const up = () => { off(); commit(); };
    const cancel = () => { off(); setAt(null); };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
  };
  /** The keyboard's step, queued as a delta: arrows while an edit flies accumulate. */
  const nudge = (end: 'lo' | 'hi', d: number) => {
    const which = whichOf(end);
    put(props.m, props.scope, x => ({ ...x, [which]: Math.max(0, Math.min(127, Math.round(x[which] * 127) + d)) / 127 }), 'a.au.ccRange');
  };
  const handle = (end: 'lo' | 'hi') => (
    <div class="mm-hdl" role="slider" tabindex={0} data-mm-hdl={end}
      aria-label={t(whichOf(end) === 'min' ? 'd.mm.min' : 'd.mm.max')} aria-valuemin={0} aria-valuemax={127} aria-valuenow={live()[end === 'lo' ? 0 : 1]}
      style={{ left: (live()[end === 'lo' ? 0 : 1] / 127) * 100 + '%' }}
      onPointerDown={start(end)}
      onKeyDown={e => {
        const step = e.shiftKey ? 5 : 1;
        if (e.key === 'ArrowLeft') { e.preventDefault(); nudge(end, -step); }
        if (e.key === 'ArrowRight') { e.preventDefault(); nudge(end, step); }
      }} />
  );
  return (
    <div class="mm-slider" data-mm-slider ref={trackEl}
      onPointerDown={e => { // a click on the track moves the nearest end
        const cc = ccAt(e.clientX);
        const [lo, hi] = live();
        start(Math.abs(cc - lo) <= Math.abs(cc - hi) ? 'lo' : 'hi')(e);
      }}>
      <div class="mm-track" />
      <div class="mm-fill" style={{ left: (live()[0] / 127) * 100 + '%', width: ((live()[1] - live()[0]) / 127) * 100 + '%' }} />
      {handle('lo')}
      {handle('hi')}
    </div>
  );
}

/** A keyboard edit's commit rebuilds the row twice (the optimistic copy, then the engine's
 *  reply), killing the field the focus was in; the chase puts the focus back — only while it
 *  fell to the body (a user who moved on is not dragged back). */
const chase = { id: -1, which: 'min' as 'min' | 'max', live: false };
function chaseFocusNow(): void {
  setTimeout(() => {
    if (!chase.live) return;
    const ae = document.activeElement;
    if (ae && ae !== document.body) return;
    const row = document.querySelector(`[data-mm-row][data-mm-id="${chase.id}"]`);
    const field = row?.querySelectorAll('.numf')[chase.which === 'min' ? 0 : 1] as HTMLElement | undefined;
    if (field) { field.focus(); chase.live = false; }
  }, 0);
}

function RangeField(props: { m: MidiMap; which: 'min' | 'max'; scope: MapScope }) {
  const [pending, setPending] = createSignal<number | null>(null);
  const cur = () => Math.round(props.m[props.which] * 127);
  return (
    <NumField label={t(props.which === 'min' ? 'd.mm.min' : 'd.mm.max')} width={30} title={t('d.mm.rangeTip')}
      value={() => pending() ?? cur()}
      text={v => String(Math.round(v))}
      parse={s => { const v = s.trim(); return /^\d{1,3}$/.test(v) && Number(v) <= 127 ? Number(v) : null; }}
      drag={(v, d) => Math.max(0, Math.min(127, Math.round(v + d / 2)))}
      apply={(v, mode) => {
        const cc = Math.max(0, Math.min(127, Math.round(v)));
        if (mode === 'begin' || mode === 'move') { setPending(cc); return; }
        setPending(null);
        const which = props.which;
        // the wheel's step is a DELTA against the value when the edit's turn comes: notches
        // while an earlier commit flies add up instead of proposing the same absolute twice
        const delta = cc - cur();
        if (mode === 'wheel') {
          if (delta) put(props.m, props.scope, x => ({ ...x, [which]: Math.max(0, Math.min(127, Math.round(x[which] * 127) + delta)) / 127 }), 'a.au.ccRange');
          return;
        }
        put(props.m, props.scope, x => ({ ...x, [which]: cc / 127 }), 'a.au.ccRange');
      }}
      onKeyboardEnd={() => { chase.id = props.m.id; chase.which = props.which; chase.live = true; chaseFocusNow(); }} />
  );
}

/** The row's Locate: open the control's window when one owns it, then pulse the control. */
function locateRow(target: AutoTarget): void {
  const tg = resolveSelTarget(S.project, target, U.selCh) ?? target;
  openLocateSurface({ ...tg });
  pulseLocate({ ...tg });
}

/** One parameter link, either scope. A global row whose key the project binds wears the
 *  shadowed mark: the project's link wins and this one waits (FL's rule). */
function ParamRow(props: { m: MidiMap; scope: MapScope }) {
  const m = () => props.m;
  const kind = () => kindOf(m()).kind;
  const isShadowed = () => props.scope === 'global' && shadowed(m());
  return (
    <div class={['mm-row', { off: !m().enabled }]} data-mm-row data-mm-id={m().id} data-mm-cc={m().cc} data-mm-scope={props.scope} data-mm-kind={kind()}>
      <button class={['mm-switch', { on: m().enabled }]} role="switch" aria-checked={m().enabled ? 'true' : 'false'}
        aria-label={m().enabled ? t('d.mm.on') : t('d.mm.off')} title={t('d.mm.onTip')}
        onClick={() => put(m(), props.scope, x => ({ ...x, enabled: !x.enabled }), m().enabled ? 'a.au.ccOff' : 'a.au.ccOn')}><span class="mm-knob" /></button>
      <SourceBtn m={m()} scope={props.scope} />
      <KindBtn m={m()} scope={props.scope} />
      <span class="mm-ico"><Glyph target={m().target} /></span>
      <span class="mm-name ell" title={isShadowed() ? t('d.mm.shadowed') : labelOf(m())}>
        <Show when={isShadowed()}><span class="mm-shad">{t('d.mm.shadowedShort')}</span></Show>
        {labelOf(m())}
      </span>
      <span class="mm-range" title={kind() === 'button' ? t('d.mm.buttonRangeTip') : t('d.mm.rangeTip')}>
        <RangeField m={m()} which="min" scope={props.scope} /><span class="mm-dots">–</span><RangeField m={m()} which="max" scope={props.scope} />
      </span>
      <Show when={kind() !== 'button'} fallback={<span class="mm-slider mm-slider-none" />}>
        <RangeSlider m={m()} scope={props.scope} />
      </Show>
      <Show when={kind() === 'knob'} fallback={<span class="mm-btn mm-btn-none" />}>
        <CurveBtn m={m()} scope={props.scope} />
      </Show>
      <button class="mm-btn" data-mm-locate title={t('d.mm.locateTip')} aria-label={t('d.mm.locateTip')} onClick={() => locateRow(m().target)}>◎</button>
      <button class="mm-btn" title={t('d.mm.invertTip')} aria-label={t('d.mm.invertTip')}
        onClick={() => { if (Math.round(m().min * 127) !== Math.round(m().max * 127)) put(m(), props.scope, x => ({ ...x, min: x.max, max: x.min }), 'a.au.ccRange'); }}>⇄</button>
      <button class="mm-btn mm-del" title={t('d.mm.removeTip')} aria-label={t('d.mm.removeTip')}
        onClick={() => removeMap(m().id, props.scope, labelOf(m()))}>×</button>
    </div>
  );
}

// ---------------------------------------------------------------- actions

/** Whether a binding's device is the one driving actions right now (same port, or the only
 *  port of that name: ids move with the USB slot). */
function deviceLive(d: MidiDevice, ports: MidiDevice[]): boolean {
  const live = midiStatus()?.control?.connected;
  if (!live) return false;
  const keyboard = midiStatus()?.connected;
  const same = (x: MidiDevice | null | undefined) => !!x && (x.id === d.id || (x.name === d.name && ports.filter(p => p.name === d.name).length === 1));
  return same(live) || same(keyboard);
}

function ActionRow(props: { action: MidiAction; ports: MidiDevice[] }) {
  const b = () => bindingOf(props.action);
  const armed = () => { const l = learning(); return l?.kind === 'action' && l.action === props.action; };
  const canLearn = () => !!(midiStatus()?.connected || midiStatus()?.control?.connected) && !actionsBusy();
  const conflict = () => { const s = b()?.source; return !!s && s.kind === 'cc' && mapsHearing(s.channel, s.number).length > 0; };
  return (
    <div class="mm-row mt-row" data-mm-action={props.action}>
      <span class="mt-name">{t(`d.mm.act.${props.action}`)}</span>
      <span class="mt-binding">
        <Show when={!armed()} fallback={<span class="mt-press">{t('d.mm.act.press')}</span>}>
          <Show when={b()} fallback={<span class="mt-none">—</span>}>{x => <>
            <span class="mt-src">{sourceLabel(x().source)}</span> <span class="mt-dev">· {x().device.name}</span>
            <Show when={!deviceLive(x().device, props.ports)}><small>{t('d.mm.act.inactive')}</small></Show>
            <Show when={conflict()}><small class="mt-warn">{t('d.mm.act.conflict')}</small></Show>
          </>}</Show>
        </Show>
      </span>
      <button class="mm-done mt-btn" type="button" disabled={!armed() && !canLearn()}
        title={canLearn() ? '' : t('d.mm.act.noPort')}
        onClick={() => (armed() ? cancelLearn() : armActionLearn(props.action))}>
        {t(armed() ? 'd.mm.act.cancel' : b() ? 'd.mm.act.relearn' : 'd.mm.act.learn')}
      </button>
      <Show when={b() && !armed()}>
        <button class="mm-done mt-btn mt-remove" type="button" disabled={actionsBusy()} onClick={() => removeActionBinding(props.action)}>{t('d.mm.act.remove')}</button>
      </Show>
    </div>
  );
}

// ---------------------------------------------------------------- ports and monitor

function Ports(props: { ports: MidiDevice[]; refresh: () => void }) {
  const cfg = () => actionConfig();
  const input = () => cfg()?.input ?? null;
  const control = () => midiStatus()?.control;
  const keyboard = () => midiStatus()?.connected ?? null;
  const shown = () => (input() ? control()?.connected?.id ?? input()?.id ?? '' : '');
  const deviceFor = (id: string) => props.ports.find(d => d.id === id) ?? null;
  // moving the action buttons to another port would strand the learned ones: only while none
  // are learned, or to the port they already live on
  const moveAllowed = (d: MidiDevice) => !cfg()?.bindings.length || control()?.connected?.id === d.id;
  const akai = () => {
    const d = detectAkaiControlPort(props.ports);
    return d && d.id !== control()?.connected?.id && moveAllowed(d) ? d : null;
  };
  const presets = () => {
    const c = cfg();
    if (!c) return [];
    return transportProfiles.flatMap(profile => {
      const device = detectProfilePort(props.ports, profile);
      if (!device || !moveAllowed(device)) return [];
      const next = applyTransportProfile(c, profile, device, keyboard());
      return next.bindings.length > c.bindings.length ? [{ profile, device }] : [];
    });
  };
  return (
    <div class="mm-ports">
      <div class="mm-port"><span class="mm-port-l">{t('d.mm.keyboard')}</span>
        <span class="mm-port-v" data-mm-keyboard>{keyboard()?.name ?? t('d.mm.noKeyboard')}</span></div>
      <label class="mm-port"><span class="mm-port-l">{t('d.mm.input')}</span>
        <select class="sel mt-port" aria-label={t('d.mm.input')} value={shown()} disabled={!cfg() || actionsBusy()}
          onFocus={() => props.refresh()} onChange={e => selectControlInput(deviceFor(e.currentTarget.value))}>
          <option value="">{t('d.mm.sameAsKeyboard')}</option>
          <Show when={input() && !deviceFor(shown())}><option value={shown()}>{input()?.name}</option></Show>
          <For each={props.ports}>{d => <option value={d.id}>{d.name}</option>}</For>
        </select>
      </label>
      <Show when={control()?.error}>{err => <div class="mt-status" role="status"><DemoMessage text={err()} /></div>}</Show>
      <div class="mt-hint">{t('d.mm.inputHint')}</div>
      <Show when={akai()}>{device => <div class="mt-preset">
        <span>{t('d.mm.akaiPort')}</span>
        <button class="mm-done" type="button" disabled={actionsBusy()} onClick={() => selectControlInput(device())}>{t('d.mm.usePort')}</button>
      </div>}</Show>
      <For each={presets()}>{({ profile, device }) => <div class="mt-preset">
        <span><strong>{profile.name}</strong> · {t(`d.mm.${profile.id}Mode`)}</span>
        <button class="mm-done" type="button" disabled={actionsBusy()} onClick={() => installProfile(profile, device)}>{t('d.mm.applyPreset')}</button>
      </div>}</For>
    </div>
  );
}

/** The live "MIDI in" strip: the last messages, newest last. A button that only sends Program
 *  Change or notes is named as such, which answers "why does my button not link to a knob". */
function Monitor() {
  return (
    <div class="mm-mon" data-mm-monitor title={t('d.mm.monitorTip')}>
      <span class="mm-mon-l">{t('d.mm.monitor')}</span>
      <Show when={monitorEntries().length} fallback={<span class="mm-mon-empty">{t('d.mm.monitorEmpty')}</span>}>
        {/* newest first, always in view beside the label: the older ones trail off to the right */}
        <span class="mm-mon-list">
          <For each={[...monitorEntries()].reverse()}>{(e, i) => (
            <span class={['mm-mon-e', { last: i() === 0 }]}>{monitorLabel(e)}</span>
          )}</For>
        </span>
      </Show>
    </div>
  );
}

// ---------------------------------------------------------------- the dialog

export function MidiMappingsDialog() {
  const byKey = (a: MidiMap, b: MidiMap) => a.cc - b.cc || (a.channel ?? -1) - (b.channel ?? -1);
  const maps = () => [...(S.project.ccMaps ?? [])].sort(byKey);
  const globals = () => [...(S.globalMaps ?? [])].sort(byKey);
  const [ports, setPorts] = createSignal<MidiDevice[]>([]);
  const refresh = () => void be().midiListDevices().then(setPorts).catch(() => {});
  // the pulse dies with the dialog (a pulse outliving it would ring a control with no list behind it);
  // an action learn dies with it too (its row is gone); the monitor polls only while it is open
  let stopMonitor: (() => void) | null = null;
  watch(() => !!U.midiMaps, open => {
    if (open) {
      refresh();
      stopMonitor ??= watchMidiMonitor();
      return;
    }
    stopMonitor?.();
    stopMonitor = null;
    clearLocate();
    if (learning()?.kind === 'action') cancelLearn();
  });
  onCleanup(() => stopMonitor?.());
  watch(() => S.revision, () => { if (chase.live) chaseFocusNow(); });
  const actionLearnHint = () => (learning()?.kind === 'action' ? learnHint() : '');
  return (
    <Show when={U.midiMaps}>
      <DialogBoundary name={t('d.mm.title')} close={close}>
        {/* while a Locate pulse is live the overlay steps aside so the ringing control can be grabbed */}
        <div class={['overlay', { 'mm-locating': !!locateReq() }]} onPointerDown={close}>
          <div class="dialog mmdlg" role="dialog" aria-labelledby="mm-title"
            ref={el => modal(el, { close: () => { if (learning()?.kind !== 'action' || !cancelLearn()) close(); }, passKeys: mmPassKeys })}
            onPointerDown={e => e.stopPropagation()} data-mm-dialog>
            <div class="stems-hd">
              <div class="stems-hd-txt">
                <span id="mm-title" class="stems-title">{t('d.mm.title')}</span>
                <span class="stems-sub">{t('d.mm.sub')}</span>
              </div>
              <button class="stems-x" onClick={close} title={t('d.mm.close')} aria-label={t('d.mm.close')}>×</button>
            </div>
            <div class="mt-scroll">
              <Ports ports={ports()} refresh={refresh} />
              <Monitor />
              <div class="mm-sec-hd">{t('d.mm.paramsHd')}</div>
              <Show when={maps().length || globals().length} fallback={<div class="mm-empty" data-mm-empty>{t('d.mm.empty')}</div>}>
                <div class="mm-list" data-mm-list>
                  <For each={maps()}>{m => <ParamRow m={m} scope="project" />}</For>
                  <Show when={globals().length}>
                    <div class="mm-glob-hd" title={t('d.mm.globalTip')}>{t('d.mm.globalHd')}</div>
                    <For each={globals()}>{m => <ParamRow m={m} scope="global" />}</For>
                  </Show>
                </div>
              </Show>
              <div class="mm-sec-hd" title={t('d.mm.actionsTip')}>{t('d.mm.actionsHd')}</div>
              <Show when={actionsError()}><div class="mt-error" role="alert">{actionsError()}</div></Show>
              <Show when={actionLearnHint()}><div class="mt-hint mt-learnhint" role="status">{actionLearnHint()}</div></Show>
              <div class="mm-list mm-actions">
                <For each={MIDI_ACTIONS}>{a => <ActionRow action={a} ports={ports()} />}</For>
              </div>
              <McuSurfaceSection />
            </div>
            <div class="mm-foot">
              <button class="mm-done" onClick={close}>{t('d.mm.done')}</button>
            </div>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
