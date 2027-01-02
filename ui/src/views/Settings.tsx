import { DemoMessage, DownloadSynkopaLink } from '../ui/DownloadSynkopa';
import { createMemo, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { createSignal, effect, onCleanup, onMount, watch } from '../lib/reactive';
import { kept } from '../ui/keptValue';
import { be, isWebDemo } from '../api/backend';
import { PLUGIN_FORMAT_LABEL, type AudioConfig, type AudioDevices, type AudioHost, type AudioStatus, type CliStatus, type MidiDevice, type PluginInfo, type PluginScan } from '../api/types';
import * as A from '../state/actions';
import { resetUnderruns, underruns } from '../state/underruns';
import { applyAudioConfig, audioApplyError, audioBusy, audioStatus, audioTabRequested, defaultAudioConfig, refreshAudioStatus, switchToWasapi, takeAudioTabRequest } from '../state/audioWatch';
import { DEFAULT_FIXED_VELOCITY, keyName, midiClockPorts, midiFlash, midiFollow, midiOutputs, midiStatus, refreshMidiOutputs, selectMidiDevice, setMidiClockPorts, setMidiFollow, setMidiTarget, setMidiVelocity } from '../state/midi';
import { S } from '../state/store';
import { say, setU, U } from '../state/ui';
import './Settings.css';
import { SettingsHeading } from './SettingsHeading';
import { KeyboardSection } from './SettingsKeys';
import { templates, refreshRecent } from '../state/recent';
import { STYLES } from '../state/starter';
import { MIX_SLOT_CHOICES, prefs, resetGeneralPrefs, setPref, STARTUP_CHOICES, UI_SCALES, type StartupChoice } from '../state/prefs';
import { BackdropPicker } from './BackdropPicker';
import { RACK_SPACINGS, type RackSpacing } from '../state/pattern';
import { importedThemes, importPalette, removePalette, setTheme, THEMES, themeMode, themeName, type ThemeDef } from '../ui/theme';
import { cleanFont, fontInstalled, installedFonts, SYSTEM_FONT } from '../ui/font';
import { mix } from '../lib/color';
import { parseLang, t } from '../lib/i18n';
import { UpdatesSettings } from './Updates';
import { requestPluginScan } from '../state/pluginScan';
import { PluginSettings } from './PluginSettings';
import { VelocityCurveRows } from './VelocityCurveEditor';
import type { TranslationKey } from '../lib/i18n';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

const RATES = [44100, 48000, 88200, 96000];
const BUFFERS = [32, 64, 128, 256, 512, 1024, 2048];

export function Settings() {
  return <Show when={U.settings}><DialogBoundary name={t('d.set.title')} close={() => setU('settings', false)}><SettingsDialog /></DialogBoundary></Show>;
}

function SettingsDialog() {
  const [hosts, setHosts] = createSignal<AudioHost[]>([]);
  const [devs, setDevs] = createSignal<AudioDevices>({ outputs: [], inputs: [] });
  const [cli, setCli] = createSignal<CliStatus | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  // the request itself is taken by the effect below (no write while rendering)
  // the browser demo has no devices, plugins or updates of its own: only its preferences
  const tabs = isWebDemo() ? TABS.filter(x => x.id === 'general' || x.id === 'look' || x.id === 'keys') : TABS;
  const shown = (x: Tab) => tabs.some(d => d.id === x);
  if (audioTabRequested() && shown('audio')) lastTab = 'audio';
  const [tab, setTab] = createSignal<Tab>(shown(lastTab) ? lastTab : 'general');
  const pickTab = (next: Tab) => { if (!shown(next)) return; lastTab = next; setTab(next); };
  // "Audio settings" on a notice while Settings is already open switches it to the Audio tab
  effect(() => { if (audioTabRequested() && takeAudioTabRequest()) pickTab('audio'); });
  const cur = () => tabs.find(x => x.id === tab()) ?? tabs[0];
  const st = audioStatus;
  // the measurement belongs to the setup it runs on: no changes under it
  const busy = () => audioBusy() || measuring();
  onMount(() => {
    if (isWebDemo()) return;
    void refreshAudioStatus();
    be().audioHosts().then(setHosts).catch(e => setErr(String(e)));
    be().cliStatus().then(setCli).catch(() => {});
  });
  const settingsHost = createMemo(() => tab() === 'audio' ? st()?.host : undefined);
  effect(() => {
    const host = settingsHost();
    if (host === undefined) return;
    let current = true;
    onCleanup(() => { current = false; });
    setDevs({ outputs: [], inputs: [] });
    setErr(null);
    be().audioDevices(host).then(devices => { if (current) setDevs(devices); })
      .catch(e => { if (current) setErr(String(e)); });
  });
  // Keep the selected option in one list: removing a temporary option when enumeration
  // finishes makes the browser select Default, even if the same name is about to be added.
  const outputs = createMemo(() => {
    const names = devs().outputs, selected = st()?.output;
    return selected && !names.includes(selected) ? [selected, ...names] : names;
  });
  const apply = async (patch: Partial<AudioConfig>) => {
    const s = st(); if (!s) return;
    if (patch.host === 'wasapi' && s.host === 'asio' && s.unavailableOutput) return switchToWasapi();
    // another driver: only its name, so the backend brings back the settings it had
    if (patch.host != null && patch.host !== s.host) return applyAudioConfig(defaultAudioConfig(patch.host));
    const cfg: AudioConfig = { host: s.host, output: s.output, input: s.input, sampleRate: s.sampleRate, bufferSize: s.bufferSize, inputChannel: s.inputChannel ?? null, ...patch };
    return applyAudioConfig(cfg);
  };
  const opt = (v: string | number | null) => v == null ? '' : String(v);
  let hostSel!: HTMLSelectElement, outSel!: HTMLSelectElement, inSel!: HTMLSelectElement, chanSel!: HTMLSelectElement, rateSel!: HTMLSelectElement, bufSel!: HTMLSelectElement;
  return (
    <div class="overlay" onPointerDown={() => setU('settings', false)}>
      <div class="dialog setdlg" aria-label={t('d.set.title')} ref={el => modal(el, { close: () => setU('settings', false) })} onPointerDown={e => e.stopPropagation()}>
        <nav class="settabs" role="tablist" aria-orientation="vertical" onKeyDown={e => {
          if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
          e.preventDefault();
          const i = tabs.findIndex(x => x.id === tab()), next = tabs[(i + (e.key === 'ArrowDown' ? 1 : tabs.length - 1)) % tabs.length];
          pickTab(next.id);
          (e.currentTarget.querySelector(`[data-tab="${next.id}"]`) as HTMLElement | null)?.focus();
        }}>
          <div class="settitle">{t('d.set.title')}</div>
          <For each={tabs}>{x => (
            <button role="tab" data-tab={x.id} aria-label={t(x.label)} aria-selected={tab() === x.id ? 'true' : 'false'} tabindex={tab() === x.id ? 0 : -1} data-autofocus={tab() === x.id || undefined} class={{ on: tab() === x.id }} onClick={() => pickTab(x.id)}>
              <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d={x.icon} /></svg>
              <span>{t(x.label)}</span>
            </button>
          )}</For>
          <Show when={isWebDemo()}><p class="setwebnote">{t('d.web.title')}. {t('d.web.settingsNote')} <DownloadSynkopaLink /> · <a href="https://synkopadaw.org/" target="_blank" rel="noopener">{t('d.web.website')}</a> · {t('d.web.sponsored')} <a href="https://www.simafri.com/en/managed-vps/" target="_blank" rel="noopener">Simafri</a> · <a href="privacy.html" target="_blank" rel="noopener">{t('d.web.privacy')}</a></p></Show>
        </nav>
        <div class="setmain">
          <header class="setph">
            <div class="setphtx"><h2>{t(cur().label)}</h2><p>{t(cur().desc)}</p></div>
            <button class="setx" aria-label={t('d.upd.btn.close')} title={t('d.upd.btn.close')} onClick={() => setU('settings', false)}>
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>
            </button>
          </header>
          {/* keyed: each tab gets its own scroll box, so it starts at the top even while the old one
              is still finishing a smooth End / Page Down scroll (resetting scrollTop does not stop that) */}
          <Show when={tab()} keyed>{_tab => <div class="setpane" role="tabpanel" aria-label={t(cur().label)} tabindex="0">
            <Show when={tab() === 'general'}><GeneralSection /></Show>
            <Show when={tab() === 'look'}><LookSection /></Show>
            <Show when={tab() === 'keys'}><KeyboardSection /></Show>
            <Show when={tab() === 'updates'}><UpdatesSettings OnOff={OnOff} /></Show>
            <Show when={tab() === 'audio'}>
        <Show when={st()} fallback={<span class="note"><DemoMessage text={err() ?? t('d.set.loading')} /></span>}>
          {s => (
            <>
            <SettingsHeading icon="device" label={t('d.set.sec.device')} />
            <div class="form">
              <label>{t('d.set.driver')}</label>
              <div class="row" style={{ gap: '8px' }}>
                <select aria-label={t('d.set.driver')} ref={hostSel} class="sel" value={kept(hostSel, s().host)} disabled={busy()} onChange={e => apply({ host: e.currentTarget.value })}>
                  <Show when={!hosts().some(h => h.id === s().host)}><option value={s().host}>{s().host || t('d.set.default')}</option></Show>
                  <For each={hosts()}>{h => <option value={h.id}>{h.name}</option>}</For>
                </select>
              </div>
              <Show when={!s().asioCompiled}><span /><span class="note warn">{t('d.set.noasio')}</span></Show>
              <label>{t('d.set.output')}</label>
              <div class="ctl"><select aria-label={t('d.set.output')} ref={outSel} class="sel" value={kept(outSel, opt(s().output))} disabled={busy()} onChange={e => apply({ output: e.currentTarget.value || null })}>
                <option value="">{t('d.set.default')}</option>
                <For each={outputs()}>{d => <option value={d} selected={d === s().output}>{d}</option>}</For>
              </select></div>
              <label>{t('d.set.input')}</label>
              <Show when={s().host !== 'asio'} fallback={<span class="note">{t('d.set.asio.sharedinput')}</span>}>
                <div class="ctl"><select aria-label={t('d.set.input')} ref={inSel} class="sel" value={kept(inSel, opt(s().input))} disabled={busy()} onChange={e => apply({ input: e.currentTarget.value || null })}>
                  <option value="">{t('d.set.defaultnone')}</option>
                  <For each={devs().inputs}>{d => <option value={d} selected={d === s().input}>{d}</option>}</For>
                </select></div>
              </Show>
              <label>{t('d.set.inchan')}</label>
              <div class="ctl"><select aria-label={t('d.set.inchan')} ref={chanSel} class="sel" value={kept(chanSel, String(s().inputChannel ?? 0))} disabled={busy() || s().inputChannels < 2}
                title={s().inputChannels ? t('d.set.inchan.tip') : t('d.set.inchan.tip0')}
                onChange={e => apply({ inputChannel: +e.currentTarget.value })}>
                <For each={Array.from({ length: Math.max(s().inputChannels, (s().inputChannel ?? 0) + 1) }, (_, i) => i)}>{i => <option value={String(i)}>{t('d.set.inmono', { n: i + 1 })}</option>}</For>
              </select></div>
              {/* is it working: right under what was chosen, with what went wrong */}
              <label>{t('d.set.state')}</label>
              <span class="note mono" style={{ color: s().running ? 'var(--green)' : 'var(--danger)' }}>
                {t('d.set.statline', { state: s().running ? t('d.set.running') : t('d.set.stopped'), rate: s().actualRate, buf: s().actualBuffer, ms: s().latencyMs.toFixed(1), ch: s().inputChannels })}
              </span>
              <Show when={s().unavailableOutput}>{device => <><span /><div class="audio-warning" role="status">
                <span>{t('d.audio.unavailable', { device: device() })}</span>
                <Show when={s().host === 'asio'}>
                  <button class="smallbtn primary" disabled={busy()} onClick={() => apply({ host: 'wasapi' })}>{t('d.audio.wasapi')}</button>
                  <button class="smallbtn" disabled={busy()} onClick={() => apply({})}>{t('d.audio.retry')}</button>
                </Show>
              </div></>}</Show>
              <Show when={s().error}><span /><span class="note err">{s().host === 'wasapi' && s().error === 'no output device'
                ? t('d.audio.wasapi.nooutput') : s().error}</span></Show>
              <Show when={s().inputError}>{e => <><span /><span class="note warn">{t('d.audio.inputLost', { err: e() })}</span></>}</Show>
              <Show when={s().note}><span /><span class="note">{s().note}</span></Show>
              <Show when={audioApplyError() ?? err()}>{error => <><span /><span class="note err"><DemoMessage text={error()} /></span></>}</Show>
            </div>
            <SettingsHeading icon="perf" label={t('d.set.sec.perf')} />
            <div class="form">
              <label>{t('d.set.rate')}</label>
              <div class="ctl"><select aria-label={t('d.set.rate')} ref={rateSel} class="sel" value={kept(rateSel, opt(s().sampleRate))} disabled={busy() || serverFixed(s().host)} title={serverFixed(s().host) ? t('d.set.serverfixed') : ''} onChange={e => apply({ sampleRate: e.currentTarget.value ? +e.currentTarget.value : null })}>
                <option value="">{t('d.set.auto')}</option>
                <For each={RATES}>{r => <option value={String(r)}>{r} Hz</option>}</For>
              </select></div>
              <label>{t('d.set.buffer')}</label>
              <div class="ctl"><select aria-label={t('d.set.buffer')} ref={bufSel} class="sel" value={kept(bufSel, opt(s().bufferSize))} disabled={busy() || serverFixed(s().host)} title={serverFixed(s().host) ? t('d.set.serverfixed') : ''} onChange={e => apply({ bufferSize: e.currentTarget.value ? +e.currentTarget.value : null })}>
                <option value="">{t('d.set.auto')}</option>
                <For each={BUFFERS}>{b => <option value={String(b)}>{t('d.set.samples', { n: b })}</option>}</For>
              </select></div>
              {/* FL's "Underruns" sits by the buffer length: a larger buffer is the cure */}
              <label title={t('d.set.underruns.tip')}>{t('d.set.underruns')}</label>
              <span class="note underruns" title={t('d.set.underruns.tip')}>
                <span class={{ warn: underruns() > 0 }}>{underruns() ? t('d.set.underruns.note', { n: underruns() }) : t('d.set.underruns.none')}</span>
                <Show when={underruns() > 0}>
                  <button class="smallbtn" onClick={resetUnderruns}>{t('d.set.underruns.reset')}</button>
                </Show>
              </span>
              <label title={t('d.set.cpumeter.tip')}>{t('d.set.cpumeter')}</label>
              <span class="ctl" title={t('d.set.cpumeter.tip')}><OnOff label={t('d.set.cpumeter')} on={() => prefs().cpuMeter} set={v => setPref('cpuMeter', v)} /></span>
            </div>
            <SettingsHeading icon="rec" label={t('d.set.sec.rec')} />
            <div class="form">
              <label>{t('d.set.recoffset')}</label>
              <RecCalib st={s()} apply={apply} busy={busy()} />
              <Show when={s().inputUnderruns || s().inputOverruns}>
                <label>{t('d.set.dropouts')}</label>
                <span class="note warn">{t('d.set.dropouts.note', { n: (s().inputUnderruns ?? 0) + (s().inputOverruns ?? 0) })}</span>
              </Show>
            </div>
            <SettingsHeading icon="cli" label={t('d.set.sec.cli')} />
            <div class="form">
              <label>{t('d.set.cli')}</label>
              <span class="note">
                <Show when={cli()} fallback="—">
                  {c => <span><span class="mono" style={{ color: 'var(--fg-hi)' }}>{c().command}</span> · {c().installed ? t('d.set.inpath', { path: c().path ? ' (' + c().path + ')' : '' }) : t('d.set.notinpath')}{c().note ? ' · ' + c().note : ''}</span>}
                </Show>
              </span>
            </div>
            </>
          )}
        </Show>
            </Show>
            <Show when={tab() === 'plugins'}><PluginSettings /></Show>
            <Show when={tab() === 'midi'}><MidiSection /></Show>
          </div>}</Show>
        </div>
      </div>
    </div>
  );
}

type Tab = 'general' | 'look' | 'keys' | 'audio' | 'midi' | 'updates' | 'plugins';
interface TabDef { id: Tab; label: TranslationKey; desc: TranslationKey; icon: string }
const TABS: TabDef[] = [
  { id: 'general', label: 'd.set.tab.general', desc: 'd.set.tab.general.desc', icon: 'M4 6h9 M17 6h3 M4 12h3 M11 12h9 M4 18h11 M19 18h1 M15 4v4 M9 10v4 M17 16v4' },
  { id: 'look', label: 'd.set.tab.look', desc: 'd.set.tab.look.desc', icon: 'M12 3a9 9 0 1 0 0 18c1.1 0 1.8-.8 1.8-1.8 0-.5-.2-.9-.5-1.2-.3-.3-.5-.8-.5-1.3 0-1 .8-1.8 1.8-1.8H17a4 4 0 0 0 4-4C21 6.6 17 3 12 3z M7.5 11.5h.01 M10 7.5h.01 M14.5 7.5h.01 M17 11h.01' },
  { id: 'audio', label: 'd.set.tab.audio', desc: 'd.set.tab.audio.desc', icon: 'M4 9h4l5-4v14l-5-4H4z M16.5 8.5a5 5 0 0 1 0 7 M19.5 5.5a9 9 0 0 1 0 13' },
  { id: 'midi', label: 'd.set.tab.midi', desc: 'd.set.tab.midi.desc', icon: 'M3 5h18v14H3z M8 5v8 M12 5v8 M16 5v8 M3 13h18' },
  { id: 'keys', label: 'd.set.tab.keys', desc: 'd.set.tab.keys.desc', icon: 'M3 6h18v12H3z M7 10h.01 M11 10h.01 M15 10h.01 M7 14h10' },
  { id: 'plugins', label: 'd.ps.tab', desc: 'd.ps.desc', icon: 'M8 3v5 M16 3v5 M6 8h12v3a6 6 0 0 1-12 0z M12 17v4' },
  { id: 'updates', label: 'd.upd.sec', desc: 'd.set.tab.updates.desc', icon: 'M20 12a8 8 0 1 1-2.35-5.65 M20 4v5h-5 M12 8v4l2.5 2.5' },
];
let lastTab: Tab = 'general';

/** One settings row: the label with an always-visible explanation, and its control. */
function Row(p: { label: string; desc?: string; children: JSX.Element }) {
  return (
    <>
      <div class="lab"><span>{p.label}</span><Show when={p.desc}><small>{p.desc}</small></Show></div>
      <div class="ctl">{p.children}</div>
    </>
  );
}

const OnOff = (p: { label: string; on: () => boolean; set: (v: boolean) => void; title?: string }) =>
  <button type="button" class="setswitch" role="switch" aria-label={p.label} aria-checked={p.on() ? 'true' : 'false'}
    title={p.title} onClick={() => p.set(!p.on())} />;

/** JACK (and PipeWire's JACK) runs every client at the server's rate and period. */
const serverFixed = (host: string) => host === 'jack';
const AUTOSAVE = [0, 1, 2, 5, 10];
const RACK_SPACING_KEYS = Object.keys(RACK_SPACINGS) as RackSpacing[];

function GeneralSection() {
  let language: HTMLSelectElement | undefined;
  let autosave: HTMLSelectElement | undefined;
  let clock: HTMLSelectElement | undefined;
  let startup: HTMLSelectElement | undefined, template: HTMLSelectElement | undefined, slots: HTMLSelectElement | undefined;
  // the user's templates, for the default template; one that was chosen and is gone is still shown, marked
  onMount(() => { if (!isWebDemo()) void refreshRecent(); });
  const goneTemplate = () => { const v = prefs().defaultTemplate; if (!v.startsWith('user:')) return null; const n = v.slice(5); return templates().some(r => r.name === n) ? null : n; };
  // off until the saved choice arrives; a failed save puts the switch back
  const [noCert, setNoCert] = createSignal(false);
  onMount(() => { if (!isWebDemo()) be().netIgnoreCertErrors().then(setNoCert).catch(() => {}); });
  const pickNoCert = (on: boolean) => {
    const was = noCert(); setNoCert(on);
    be().netSetIgnoreCertErrors(on).catch(e => { setNoCert(was); say(String(e)); });
  };
  return (
    <>
      <div class="form">
        <Row label={t('settings.language')}>
          <div class="language-field" data-flag={prefs().lang}><select class="sel setchoice setlanguage" aria-label={t('settings.language')} ref={language}
            value={kept(language, prefs().lang)} onChange={e => setPref('lang', parseLang(e.currentTarget.value))}>
            <option value="en">{t('settings.english')}</option>
            <option value="pl">{t('settings.polish')}</option>
            <option value="de">Deutsch</option>
            <option value="ru">Русский</option>
            <option value="es">Español</option>
            <option value="fr">Français</option>
            <option value="zh">简体中文</option>
          </select></div>
        </Row>
      </div>
      <SettingsHeading icon="project" label={t('d.set.sec.project')} />
      <div class="form">
        <Row label={t('d.set.autosave')} desc={t('d.set.autosave.tip')}>
          <select class="sel setchoice" aria-label={t('d.set.autosave')} ref={autosave}
            value={kept(autosave, String(prefs().autosaveMin))} onChange={e => setPref('autosaveMin', Number(e.currentTarget.value))}>
            <For each={AUTOSAVE}>{m => <option value={String(m)}>{m ? t('d.set.min', { n: m }) : t('d.set.off')}</option>}</For>
          </select>
        </Row>
        <Row label={t('d.set.startup')} desc={t('d.set.startup.tip')}>
          <select class="sel setchoice" aria-label={t('d.set.startup')} ref={startup}
            value={kept(startup, prefs().startup)} onChange={e => setPref('startup', e.currentTarget.value as StartupChoice)}>
            <For each={STARTUP_CHOICES}>{c => <option value={c}>{t(`d.set.startup.${c}`)}</option>}</For>
          </select>
        </Row>
        <Row label={t('d.set.template')} desc={t('d.set.template.tip')}>
          <select class="sel setchoice" aria-label={t('d.set.template')} ref={template}
            value={kept(template, prefs().defaultTemplate)} onChange={e => setPref('defaultTemplate', e.currentTarget.value)}>
            <option value="">{t('d.set.template.empty')}</option>
            <optgroup label={t('d.set.template.factory')}>
              <For each={STYLES}>{st => <option value={'genre:' + st.id}>{t(`d.starter.${st.id}`)}</option>}</For>
            </optgroup>
            <Show when={templates().length || goneTemplate()}>
              <optgroup label={t('d.set.template.mine')}>
                <For each={templates()}>{r => <option value={'user:' + r.name}>{r.name}</option>}</For>
                <Show when={goneTemplate()}>{n => <option value={'user:' + n()}>{t('d.set.template.gone', { name: n() })}</option>}</Show>
              </optgroup>
            </Show>
          </select>
        </Row>
        <Row label={t('d.set.mixSlots')} desc={t('d.set.mixSlots.tip')}>
          <select class="sel setchoice" aria-label={t('d.set.mixSlots')} ref={slots}
            value={kept(slots, String(prefs().mixSlots))} onChange={e => setPref('mixSlots', Number(e.currentTarget.value))}>
            <For each={MIX_SLOT_CHOICES}>{n => <option value={String(n)}>{n ? t('d.set.mixSlots.n', { n }) : t('d.set.mixSlots.auto')}</option>}</For>
          </select>
        </Row>
        <Row label={t('d.set.clockFormat')}>
          <select class="sel setchoice" aria-label={t('d.set.clockFormat')} ref={clock}
            value={kept(clock, prefs().clockTime ? 'time' : 'bars')} onChange={e => setPref('clockTime', e.currentTarget.value === 'time')}>
            <option value="bars">{t('d.set.clockBars')}</option>
            <option value="time">{t('d.set.clockTime')}</option>
          </select>
        </Row>
      </div>
      <SettingsHeading icon="edit" label={t('d.set.sec.edit')} />
      <div class="form">
        <Row label={t('d.set.audition')} desc={t('d.set.audition.tip')}><OnOff label={t('d.set.audition')} on={() => prefs().noteAudition} set={v => setPref('noteAudition', v)} /></Row>
        <Row label={t('d.set.dblRoll')} desc={t('d.set.dblRoll.tip')}><OnOff label={t('d.set.dblRoll')} on={() => prefs().dblPatternRoll} set={v => setPref('dblPatternRoll', v)} /></Row>
        <Row label={t('d.set.routeFree')} desc={t('d.set.routeFree.tip')}><OnOff label={t('d.set.routeFree')} on={() => prefs().routeFreeInsert} set={v => setPref('routeFreeInsert', v)} /></Row>
        <Row label={t('d.set.mixRoute')} desc={t('d.set.mixRoute.tip')}><OnOff label={t('d.set.mixRoute')} on={() => prefs().mixRouting} set={v => setPref('mixRouting', v)} /></Row>
        <Row label={t('c.mix.showPdc')} desc={t('c.mix.showPdcTip')}><OnOff label={t('c.mix.showPdc')} on={() => prefs().showPdc} set={v => setPref('showPdc', v)} /></Row>
        <Row label={t('d.set.hints')} desc={t('d.set.hints.tip')}><OnOff label={t('d.set.hints')} on={() => prefs().hints} set={v => setPref('hints', v)} /></Row>
        <Row label={t('d.set.askBtn')} desc={t('d.set.askBtn.tip')}><OnOff label={t('d.set.askBtn')} on={() => prefs().askButton} set={v => setPref('askButton', v)} /></Row>
      </div>
      <SettingsHeading icon="smart" label={t('d.set.sec.smart')} />
      <div class="form">
        <Row label={t('d.set.rollSuggest')} desc={t('d.set.rollSuggest.tip')}><OnOff label={t('d.set.rollSuggest')} on={() => prefs().rollSuggestions} set={v => setPref('rollSuggestions', v)} /></Row>
        <Row label={t('d.set.mixAssist')} desc={t('d.set.mixAssist.tip')}><OnOff label={t('d.set.mixAssist')} on={() => prefs().mixAssistant} set={v => setPref('mixAssistant', v)} /></Row>
      </div>
      <SettingsHeading icon="rec" label={t('d.set.sec.rec')} />
      <div class="form">
        <Row label={t('d.set.metro')}><OnOff label={t('d.set.metro')} on={() => S.transport.metro} set={v => void A.setTransportFlag('metro', v)} /></Row>
        <Row label={t('d.set.countin')} desc={t('d.set.countin.tip')}><OnOff label={t('d.set.countin')} on={() => S.transport.countIn} set={v => void A.setTransportFlag('countIn', v)} /></Row>
      </div>
      <Show when={!isWebDemo()}>
      <SettingsHeading icon="net" label={t('d.set.sec.net')} />
      <div class="form">
        <Row label={t('d.set.nocert')} desc={t('d.set.nocert.tip')}><OnOff label={t('d.set.nocert')} on={noCert} set={pickNoCert} /></Row>
      </div>
      </Show>
      <div class="setfoot">
        <span class="note">{t('d.set.reset.note')}</span>
        <button class="smallbtn" onClick={() => { resetGeneralPrefs(); setTheme('dark'); say(t('d.set.reset.say')); }}>{t('d.set.reset')}</button>
      </div>
    </>
  );
}

const pickTheme = (id: string, name: string) => { setTheme(id); say(t('d.set.say.theme', { name })); };

/** A theme as a miniature of the app in its own colours: toolbar, browser, playlist lanes with clips. */
function ThemeCard(p: { th: ThemeDef }) {
  const k = () => p.th.t;
  return (
    <button class={['themecard', { on: themeMode() === p.th.id }]} role="radio" aria-checked={themeMode() === p.th.id ? 'true' : 'false'}
      onClick={() => pickTheme(p.th.id, themeName(p.th))} title={themeName(p.th)}>
      <span class="tprev" style={{ background: k().bg1, 'border-color': k().line }}>
        <span class="tbar" style={{ background: k().bg5 }}><i style={{ background: k().blue }} /><i style={{ background: k().fg5 }} /><i style={{ background: k().fg5 }} /></span>
        <span class="tbody">
          <span class="tside" style={{ background: k().bg3 }}><i style={{ background: k().fg4 }} /><i style={{ background: k().fg5 }} /><i style={{ background: k().fg5 }} /></span>
          <span class="tlanes" style={{ background: k().grid }}>
            <i style={{ background: mix(k().blue, 55, k().clipBase), left: '6%', width: '40%' }} />
            <i style={{ background: mix(k().green, 55, k().clipBase), left: '30%', width: '34%' }} />
            <i style={{ background: mix(k().amber, 55, k().clipBase), left: '14%', width: '56%' }} />
            <b style={{ background: k().playhead }} />
          </span>
        </span>
      </span>
      <span class="nm">
        <span class="ell">{themeName(p.th)}</span>
        <Show when={themeMode() === p.th.id}><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7" /></svg></Show>
      </span>
    </button>
  );
}

/** The interface font: Geist, the system's, one of the well-known ones the computer has, or any other by name. */
function FontRow() {
  let sel: HTMLSelectElement | undefined;
  const OTHER = '?';
  const [typing, setTyping] = createSignal(false);
  const [missing, setMissing] = createSignal('');
  const listed = createMemo(() => {
    const own = prefs().uiFont, all = installedFonts();
    return own && own !== SYSTEM_FONT && !all.includes(own) ? [...all, own].sort((a, b) => a.localeCompare(b)) : all;
  });
  const pick = (v: string) => { setMissing(''); setTyping(v === OTHER); if (v !== OTHER) setPref('uiFont', v); };
  const enter = (raw: string) => {
    const name = cleanFont(raw);
    if (!name) return setMissing('');
    if (!fontInstalled(name)) return setMissing(name);
    pick(name);
  };
  return (
    <>
      <Row label={t('d.set.font')} desc={t('d.set.font.tip')}>
        <select class="sel setchoice" ref={sel} aria-label={t('d.set.font')}
          value={kept(sel, typing() ? OTHER : prefs().uiFont)} onChange={e => pick(e.currentTarget.value)}>
          <option value="">Geist</option>
          <option value={SYSTEM_FONT}>{t('d.set.font.system')}</option>
          <For each={listed()}>{f => <option value={f}>{f}</option>}</For>
          <option value={OTHER}>{t('d.set.font.other')}</option>
        </select>
      </Row>
      <Show when={typing()}>
        <div class="lab"><span>{t('d.set.font.name')}</span><small>{t('d.set.font.name.tip')}</small>
          <Show when={missing()}><small class="fontmiss" role="alert">{t('d.set.font.missing', { name: missing() })}</small></Show></div>
        <div class="ctl">
          <input class="sel setchoice fontname" type="text" maxlength="64" spellcheck={false} aria-label={t('d.set.font.name')} ref={el => queueMicrotask(() => el.focus())}
            onKeyDown={e => { if (e.key === 'Enter') { e.preventDefault(); enter(e.currentTarget.value); } }} onChange={e => enter(e.currentTarget.value)} />
        </div>
      </Show>
    </>
  );
}

function LookSection() {
  let picker!: HTMLInputElement;
  const [paletteError, setPaletteError] = createSignal(false);
  const loadPalette = async (input: HTMLInputElement) => {
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    setPaletteError(false);
    try { await importPalette(file); } catch { setPaletteError(true); }
  };
  let scale: HTMLSelectElement | undefined;
  let spacing: HTMLSelectElement | undefined;
  let plugIcons: HTMLSelectElement | undefined;
  const dark = THEMES.filter(x => !x.light), light = THEMES.filter(x => x.light);
  return (
    <>
      <div class="paletteHeading">
        <SettingsHeading icon="theme" label={t('d.set.sec.theme')} />
        <input hidden type="file" accept=".flstheme,.fltheme" ref={picker} onChange={e => void loadPalette(e.currentTarget)} />
        <button class="smallbtn" onClick={() => picker.click()}>{t('d.set.theme.import')}</button>
      </div>
      <Show when={paletteError()}><div role="alert">{t('d.set.theme.error')}</div></Show>
      <div class="themegroup" role="radiogroup" aria-label={t('d.set.sec.theme')}>
        <Show when={importedThemes().length}>
          <div class="tglab">{t('d.set.theme.imported')}</div>
          <div class="themegrid"><For each={importedThemes()}>{th => <div class="paletteItem">
            <ThemeCard th={th} />
            <button class="xbtn" title={t('d.set.theme.remove', { name: th.name })}
              onClick={() => { try { removePalette(th.id); setPaletteError(false); } catch { setPaletteError(true); } }}>×</button>
          </div>}</For></div>
        </Show>
        <div class="tglab">{t('d.set.theme.darkgrp')}</div>
        <div class="themegrid"><For each={dark}>{th => <ThemeCard th={th} />}</For></div>
        <div class="tglab">{t('d.set.theme.lightgrp')}</div>
        <div class="themegrid"><For each={light}>{th => <ThemeCard th={th} />}</For></div>
        <button class={['themesys', { on: themeMode() === 'system' }]} role="radio" aria-checked={themeMode() === 'system' ? 'true' : 'false'}
          onClick={() => { setTheme('system'); say(t('d.set.say.theme.sys')); }}>
          <span class="sw" />
          <span class="systx"><b>{t('d.set.theme.sys')}</b><small>{t('d.set.theme.sys.tip')}</small></span>
        </button>
      </div>
      <SettingsHeading icon="ui" label={t('d.set.sec.ui')} />
      <div class="form">
        <Row label={t('d.set.scale')} desc={t('d.set.scale.tip')}>
          <select class="sel setchoice" ref={scale} aria-label={t('d.set.scale')}
            value={kept(scale, String(prefs().uiScale))} onChange={e => setPref('uiScale', Number(e.currentTarget.value))}>
            <For each={UI_SCALES}>{z => <option value={String(z)}>{Math.round(z * 100)}%</option>}</For>
          </select>
        </Row>
        <FontRow />
        <Row label={t('d.set.rackspacing')} desc={t('d.set.rackspacing.tip')}>
          <select class="sel setchoice" ref={spacing} aria-label={t('d.set.rackspacing')}
            value={kept(spacing, prefs().rackSpacing)} onChange={e => setPref('rackSpacing', e.currentTarget.value as RackSpacing)}>
            <For each={RACK_SPACING_KEYS}>{k => <option value={k}>{t(`d.set.rackspacing.${k}`)}</option>}</For>
          </select>
        </Row>
        <Row label={t('d.set.pluginicons')} desc={t('d.set.pluginicons.tip')}>
          <select class="sel setchoice" ref={plugIcons} aria-label={t('d.set.pluginicons')}
            value={kept(plugIcons, prefs().pluginIcons)} onChange={e => setPref('pluginIcons', e.currentTarget.value === 'letters' ? 'letters' : 'glyph')}>
            <option value="glyph">{t('d.set.pluginicons.glyph')}</option>
            <option value="letters">{t('d.set.pluginicons.letters')}</option>
          </select>
        </Row>
        <Row label={t('d.set.clipicons')} desc={t('d.set.clipicons.tip')}><OnOff label={t('d.set.clipicons')} on={() => prefs().clipIcons} set={v => setPref('clipIcons', v)} /></Row>
        <Row label={t('d.set.tempoLane')} desc={t('d.set.tempoLane.tip')}><OnOff label={t('d.set.tempoLane')} on={() => prefs().tempoLane} set={v => setPref('tempoLane', v)} /></Row>
        <Row label={t('d.set.rollKeyHl')} desc={t('d.set.rollKeyHl.tip')}><OnOff label={t('d.set.rollKeyHl')} on={() => prefs().rollKeyHl} set={v => setPref('rollKeyHl', v)} /></Row>
        <Row label={t('d.set.fullscreen')} desc={t('d.set.fullscreen.tip')}><OnOff label={t('d.set.fullscreen')} on={() => prefs().startFullscreen} set={v => setPref('startFullscreen', v)} /></Row>
      </div>
      <SettingsHeading icon="theme" label={t('d.set.backdrop')} />
      <p class="bdset-tip">{t('d.set.backdrop.tip')}</p>
      <BackdropPicker />
    </>
  );
}

function MidiSection() {
  const [devs, setDevs] = createSignal<MidiDevice[]>([]);
  const [err, setErr] = createSignal<string | null>(null);
  const refresh = () => be().midiListDevices().then(setDevs).catch(e => setErr(String(e)));
  onMount(refresh);
  const run = (p: Promise<void>) => { setErr(null); p.catch(e => setErr(String(e))); };
  const st = midiStatus;
  /** The value "Fixed" comes back with after "From keyboard" (this visit). */
  let lastFixed = st()?.fixedVelocity ?? DEFAULT_FIXED_VELOCITY;
  const pitched = () => (S.project.channels ?? []);
  const targetVal = () => (midiFollow() ? 'follow' : String(st()?.target ?? ''));
  let devSel!: HTMLSelectElement, targetSel!: HTMLSelectElement, velSel!: HTMLSelectElement, velIn!: HTMLInputElement;
  const pickTarget = (v: string) => {
    if (v === 'follow') { setMidiFollow(true); const ch = U.selCh; if (ch != null) run(setMidiTarget(ch)); return; }
    setMidiFollow(false); run(setMidiTarget(v === '' ? null : +v));
  };
  return (
    <>
      <SettingsHeading icon="midi" label={t('d.set.sec.midi')} />
      <div class="form">
        <label>{t('d.set.device')}</label>
        <div class="row" style={{ gap: '8px' }}>
          <select aria-label={t('d.set.device')} ref={devSel} class="sel" style={{ flex: 1 }} value={kept(devSel, st()?.selected?.id ?? '')} onChange={e => run(selectMidiDevice(e.currentTarget.value || null))}>
            <option value="">{t('d.set.none')}</option>
            <Show when={st()?.selected && !devs().some(d => d.id === st()!.selected!.id)}>
              <option value={st()!.selected!.id}>{t('d.set.disconnected', { name: st()!.selected!.name })}</option>
            </Show>
            <For each={devs()}>{d => <option value={d.id}>{d.name}</option>}</For>
          </select>
          <button class="smallbtn" style={{ height: '26px' }} onClick={refresh} title={t('d.set.refresh.tip')}>{t('d.set.refresh')}</button>
        </div>
        <label>{t('d.set.outputs')}</label>
        <div class="row" style={{ gap: '8px' }} title={t('d.set.clockTip')}>
          <div style={{ flex: 1, display: 'grid', gap: '2px' }}>
            <Show when={midiOutputs().length} fallback={<span style={{ color: 'var(--fg4)' }}>{t('d.set.noout')}</span>}>
              <For each={midiOutputs()}>
                {d => (
                  <label class="row" style={{ gap: '6px', 'justify-content': 'flex-start' }}>
                    <input type="checkbox" checked={midiClockPorts().includes(d.name)} onChange={e => {
                      const names = e.currentTarget.checked ? [...midiClockPorts(), d.name] : midiClockPorts().filter(n => n !== d.name);
                      setMidiClockPorts(names);
                    }} />
                    <span>{d.name}</span>
                    <span class="note" style={{ color: 'var(--fg4)' }}>{t('d.set.clock')}</span>
                  </label>
                )}
              </For>
            </Show>
          </div>
          <button class="smallbtn" style={{ height: '26px' }} onClick={() => run(refreshMidiOutputs())} title={t('d.set.refresh.tip')}>{t('d.set.refresh')}</button>
        </div>
        <label>{t('d.set.playson')}</label>
        <div class="ctl"><select aria-label={t('d.set.playson')} ref={targetSel} class="sel" value={kept(targetSel, targetVal())} onChange={e => pickTarget(e.currentTarget.value)}
          title={t('d.set.playson.tip')}>
          <option value="follow">{t('d.set.follow')}</option>
          <option value="">{t('d.set.firstinst')}</option>
          <For each={pitched()}>{c => <option value={String(c.id)}>{c.name}</option>}</For>
        </select></div>
        <label>{t('d.set.vel')}</label>
        <div class="row" style={{ gap: '8px' }} title={t('d.set.vel.tip')}>
          <select aria-label={t('d.set.vel')} ref={velSel} class="sel" style={{ flex: 1 }} value={kept(velSel, st()?.fixedVelocity == null ? 'kbd' : 'fixed')}
            onChange={e => run(setMidiVelocity(e.currentTarget.value === 'fixed' ? lastFixed : null))}>
            <option value="kbd">{t('d.set.vel.kbd')}</option>
            <option value="fixed">{t('d.set.vel.fixed')}</option>
          </select>
          <Show when={st()?.fixedVelocity != null}>
            <input ref={velIn} class="textin" type="number" min="1" max="127" step="1" style={{ width: '64px' }} value={kept(velIn, st()!.fixedVelocity!)}
              aria-label={t('d.set.vel.fixed')}
              onChange={e => {
                const v = Math.round(+e.currentTarget.value);
                if (!Number.isFinite(v)) { e.currentTarget.value = String(st()!.fixedVelocity); return; }
                lastFixed = Math.min(127, Math.max(1, v)); e.currentTarget.value = String(lastFixed);
                run(setMidiVelocity(lastFixed));
              }} />
          </Show>
        </div>
        <Show when={st()?.fixedVelocity == null}><VelocityCurveRows run={run} /></Show>
        <label>{t('d.set.state')}</label>
        <span class="note mono row" style={{ gap: '6px' }}>
          <span class={['midiled', { on: !!st()?.connected, hit: midiFlash() }]} />
          <Show when={st()?.connected} fallback={<span style={{ color: 'var(--fg4)' }}>{st()?.selected ? t('d.set.waiting') : t('d.set.notchosen')}</span>}>
            {c => <span style={{ color: 'var(--green)' }}>{c().name}</span>}
          </Show>
          <Show when={st()?.lastNote}>{n => <span>{t('d.set.last', { key: keyName(n().key), vel: n().on ? ' v' + n().velocity : '' })}</span>}</Show>
        </span>
        <Show when={st()?.error || err()}><span /><span class="note err"><DemoMessage text={st()?.error ?? err()} /></span></Show>
      </div>
    </>
  );
}

/** "Add plugin…" from the add-effect menu: a searchable list of scanned plugins (VST3; LV2 on Linux), with a rescan. */
export function VstPicker() {
  return <Show when={U.vstPicker}>{v => <DialogBoundary name={t('d.set.vst.title')} close={() => setU('vstPicker', null)}><PluginPickerDialog insId={v().insId} /></DialogBoundary>}</Show>;
}
function PluginPickerDialog(props: { insId: number }) {
  const [res, setRes] = createSignal<PluginScan | null>(null);
  const [q, setQ] = createSignal('');
  const [err, setErr] = createSignal<string | null>(null);
  const scan = (rescan: boolean) => {
    setRes(null); setErr(null);
    requestPluginScan(rescan).then(setRes).catch(e => { setErr(String(e)); setRes({ plugins: [], unavailable: {} }); });
  };
  onMount(() => scan(false));
  let input!: HTMLInputElement;
  onMount(() => setTimeout(() => input?.focus(), 0));
  const shown = () => { const s = q().toLowerCase(); return (res()?.plugins ?? []).filter(p => !s || (p.name + ' ' + p.vendor + ' ' + p.category + ' ' + p.format).toLowerCase().includes(s)); };
  const close = () => setU('vstPicker', null);
  const pick = (p: PluginInfo) => { if (A.addPlugin(props.insId, p)) close(); };
  return (
    <div class="overlay" onPointerDown={close}>
      <div class="dialog" aria-label={t('d.set.vst.title')} ref={el => modal(el, { close })} style={{ width: 'min(480px,92vw)', display: 'flex', 'flex-direction': 'column', gap: '10px' }} onPointerDown={e => e.stopPropagation()}>
        <div class="hd" style={{ 'margin-bottom': 0 }}><span>{t('d.set.vst.title')}</span><button aria-label={t('d.upd.btn.close')} onClick={close}>×</button></div>
        <div class="row" style={{ gap: '8px' }}>
          <input ref={input} data-autofocus class="textin" style={{ flex: 1 }} placeholder={t('d.set.search')} value={q()} onInput={e => setQ(e.currentTarget.value)}
            onKeyDown={e => { const first = shown().find(p => !p.unsupported); if (e.key === 'Enter' && first) pick(first); }} />
          <button class="smallbtn" style={{ height: '26px' }} onClick={() => scan(true)} title={t('d.set.rescan.tip')}>{t('d.set.rescan')}</button>
        </div>
        <Show when={err()}><span class="note err"><DemoMessage text={err()} /></span></Show>
        <For each={Object.values(res()?.unavailable ?? {})}>{s => <span class="note" title={s}>{s}</span>}</For>
        <div class="plist" style={{ height: '300px' }}>
          <Show when={res()} fallback={<span class="note">{t('d.set.scanning')}</span>}>
            <For each={shown()} fallback={<span class="note">{t('d.set.novst')}</span>}>
              {p => (
                <div class="pi" onClick={() => pick(p)} style={p.unsupported ? { opacity: 0.55 } : undefined}
                  title={p.unsupported ? t('c.picker.unsupportedTip', { why: p.unsupported }) : p.path || p.cid}>
                  <span class="tile" style={{ width: '20px', height: '20px', background: '#9a8cf026' }}>
                    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M4 6h16v12H4z M8 10v4 M12 9v6 M16 11v2" /></svg>
                  </span>
                  <span class="ell" style={{ flex: 1, font: '500 12px var(--sans)', color: 'var(--fg-hi)' }}>{p.name}</span>
                  <span class="fxp-badge" style={{ flex: 'none' }}>{PLUGIN_FORMAT_LABEL[p.format]}</span>
                  <span class="ell" style={{ font: '11px var(--sans)', color: 'var(--fg4)', 'max-width': '140px' }}>{p.unsupported ? t('c.picker.unsupported') : p.vendor}</span>
                </div>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}

/** A latency measurement is running (kept here: Settings may be closed and opened meanwhile). */
const [measuring, setMeasuring] = createSignal(false);
/** Recording offset: measured with clicks through the speakers / headphones into the mic. */
function RecCalib(props: { st: AudioStatus; apply: (p: Partial<AudioConfig>) => Promise<void>; busy: boolean }) {
  const [msg, setMsg] = createSignal<string | null>(null);
  const off = () => props.st.recOffsetMs ?? 0;
  let offIn!: HTMLInputElement;
  const set = (v: number) => void props.apply({ recOffsetMs: Math.round(Math.max(-200, Math.min(200, v)) * 10) / 10 });
  const measure = async () => {
    if (measuring()) return;
    setMeasuring(true); setMsg(t('d.set.measuring'));
    try {
      const r = await be().audioMeasureLatency();
      if (r.confidence < 0.5) setMsg(t('d.set.unsure', { n: Math.round(r.confidence * 100) }));
      else { set(r.suggestedOffsetMs); setMsg(t('d.set.measured', { rt: r.roundTripMs.toFixed(1), rep: r.reportedMs.toFixed(1), off: r.suggestedOffsetMs.toFixed(1) })); }
    } catch (e) { setMsg(t('d.set.measfail', { err: String(e) })); }
    setMeasuring(false);
  };
  // a result speaks of the setup it was measured on
  const setup = createMemo(() => [props.st.host, props.st.output, props.st.input, props.st.sampleRate, props.st.bufferSize].join('|'));
  watch(setup, () => setMsg(null), { defer: true });
  return (
    <div class="reccalib">
      <div class="row" style={{ gap: '8px' }}>
        <input ref={offIn} class="textin" type="number" step="0.5" style={{ width: '80px' }} value={kept(offIn, off())} disabled={props.busy}
          title={t('d.set.offset.tip')}
          onChange={e => { const v = parseFloat(e.currentTarget.value); if (isFinite(v)) set(v); }} />
        <span class="note">ms</span>
        <button class="smallbtn primary" style={{ height: '26px' }} disabled={props.busy} onClick={measure}
          title={t('d.set.measure.tip')}>{measuring() ? t('d.set.measuring.btn') : t('d.set.measure')}</button>
        <Show when={off() !== 0}><button class="smallbtn" style={{ height: '26px' }} onClick={() => set(0)}>{t('d.set.zero')}</button></Show>
      </div>
      <Show when={msg()} fallback={<Show when={props.st.running && (props.st.recOffsetMs == null || props.st.recOffsetEstimated)}>
        <span class="note">{t(props.st.recOffsetEstimated ? 'd.set.offset.estimated' : 'd.set.offset.unknown')}</span>
      </Show>}><span class="note">{msg()}</span></Show>
    </div>
  );
}
