// A sampler's Envelope page (FL Studio's Channel settings ▸ Instrument): one target at a time —
// Volume, Filter, Pitch, Pan — each with its envelope and a tempo-synced LFO; Filter adds the
// channel filter itself. The volume envelope keeps its own panel (its DAHDSR graph and curves).
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { createSignal } from '../lib/reactive';
import { lfoDefault, modEnvDefault, RATES, SAMPLER, type Lfo, type ModEnv, type Op, type SamplerState } from '../api/types';
import { clamp } from '../lib/format';
import { t, type TranslationKey } from '../lib/i18n';
import { attackFromT, attackToT, decayFromT, decayToT, holdFromT, holdToT, msText, releaseFromT, releaseToT } from '../lib/sampler';
import { commit, Gesture } from '../state/edit';
import { say } from '../state/ui';
import { Knob } from '../ui/Knob';

export type ModTarget = 'vol' | 'flt' | 'pit' | 'pan';
const TARGETS: { key: ModTarget; label: TranslationKey; color: string }[] = [
  { key: 'vol', label: 'b.mod.vol', color: 'var(--blue)' },
  { key: 'flt', label: 'b.mod.filter', color: 'var(--green)' },
  { key: 'pit', label: 'b.mod.pitch', color: 'var(--amber)' },
  { key: 'pan', label: 'b.mod.pan', color: 'var(--pan)' },
];
const ENV_KEY = { flt: 'filterEnv', pit: 'pitchEnv', pan: 'panEnv' } as const;
const LFO_KEY = { vol: 'volLfo', flt: 'filterLfo', pit: 'pitchLfo', pan: 'panLfo' } as const;
const FILTERS: TranslationKey[] = ['b.mod.fOff', 'b.mod.fLp', 'b.mod.fBp', 'b.mod.fHp'];
const SHAPES: { label: TranslationKey; path: string }[] = [
  { label: 'b.mod.sine', path: 'M1 5C3-1 6-1 8 5s5 6 7 0' },
  { label: 'b.mod.tri', path: 'M1 9 4.5 1 8 9 11.5 1 15 9' },
  { label: 'b.mod.saw', path: 'M1 1 8 9V1l7 8' },
  { label: 'b.mod.square', path: 'M1 9V1h7v8h7V1' },
];
/** What an amount of ±1 means for each target (engine `SamplerState`). */
const AMOUNT_TEXT = {
  flt: (v: number) => (v > 0 ? '+' : '') + Math.round(v * 60) + ' st',
  pit: (v: number) => (v > 0 ? '+' : '') + Math.round(v * 24 * 10) / 10 + ' st',
  pan: (v: number) => v === 0 ? 'C' : Math.round(Math.abs(v) * 100) + (v < 0 ? ' L' : ' R'),
};
const LFO_TEXT = {
  vol: (v: number) => Math.round(Math.abs(v) * 100) + ' %',
  flt: (v: number) => (v > 0 ? '+' : '') + Math.round(v * 48) + ' st',
  pit: (v: number) => (v > 0 ? '+' : '') + Math.round(v * 12 * 10) / 10 + ' st',
  pan: (v: number) => Math.round(Math.abs(v) * 100) + ' %',
};

const [target, setTarget] = createSignal<ModTarget>('vol');

export const envOf = (s: SamplerState, k: 'flt' | 'pit' | 'pan'): ModEnv => ({ ...modEnvDefault(), ...s[ENV_KEY[k]] });
export const lfoOf = (s: SamplerState, k: ModTarget): Lfo => ({ ...lfoDefault(), ...s[LFO_KEY[k]] });
/** Whether a target changes the sound (its tab's light). */
export function targetOn(s: SamplerState, k: ModTarget): boolean {
  if (k === 'vol') return s.env || lfoOf(s, 'vol').on;
  return envOf(s, k).on || lfoOf(s, k).on || (k === 'flt' && (s.filterType ?? 0) > 0);
}

export function ModPage(props: { id: string; name: () => string; s: () => SamplerState; put: (patch: Partial<SamplerState>) => Op; volume: () => JSX.Element }) {
  const s = props.s;
  /** A knob over a sampler value: one undo step per drag. */
  const knob = (o: { key: string; label: TranslationKey; position: () => number; text: () => string; patch: (v: number) => Partial<SamplerState>; def: number; color?: string; zero?: number }) => {
    let g: Gesture | null = null;
    return <Knob key={props.id + o.key} size="sm" color={o.color} label={t(o.label)} t={o.position} text={o.text} zero={o.zero != null ? () => o.zero! : undefined}
      onStart={() => { g = new Gesture(t(o.label)); }}
      onChange={v => { g?.update([props.put(o.patch(v))]); say(props.name() + ' · ' + t(o.label) + ' ' + o.text()); }}
      onEnd={() => { g?.end(); g = null; }}
      onReset={() => commit([props.put(o.patch(o.def))], t(o.label))}
      onWheel={v => commit([props.put(o.patch(v))], t(o.label))} />;
  };
  const set = (patch: Partial<SamplerState>, label: TranslationKey, heard?: string) => {
    commit([props.put(patch)], t(label));
    if (heard) say(props.name() + ' · ' + heard);
  };
  const color = () => TARGETS.find(x => x.key === target())!.color;

  /** The envelope of the filter, the pitch or the pan: a switch, its shape, its stages and amount. */
  const envPanel = (k: 'flt' | 'pit' | 'pan') => {
    const e = () => envOf(s(), k);
    const putEnv = (p: Partial<ModEnv>): Partial<SamplerState> => ({ [ENV_KEY[k]]: { ...e(), ...p } });
    const stage = (key: 'attack' | 'hold' | 'decay' | 'release', label: TranslationKey, toT: (ms: number) => number, fromT: (t: number) => number, def: number) =>
      knob({ key: k + key, label, position: () => toT(e()[key]), text: () => msText(e()[key]), patch: v => putEnv({ [key]: fromT(clamp(v, 0, 1)) }), def: toT(def) });
    return (
      <div class={['modenv', { off: !e().on }]}>
        <div class="modhd">
          <button class={['smptog', { on: e().on }]} aria-pressed={e().on ? 'true' : 'false'} title={t('b.mod.envTip')}
            onClick={() => set(putEnv({ on: !e().on }), 'b.mod.env', t(e().on ? 'b.fn.off' : 'b.fn.on'))}>{t('b.mod.env')}</button>
          <EnvShape env={e()} color={color()} />
        </div>
        <div class="modknobs">
          {stage('attack', 'b.sm.attack', attackToT, attackFromT, 0)}
          {stage('hold', 'b.sm.hold', holdToT, holdFromT, 0)}
          {stage('decay', 'b.sm.decay', decayToT, decayFromT, 300)}
          {knob({ key: k + 'sus', label: 'b.sm.sustain', position: () => e().sustain, text: () => Math.round(e().sustain * 100) + ' %', patch: v => putEnv({ sustain: Math.round(clamp(v, 0, 1) * 100) / 100 }), def: 0 })}
          {stage('release', 'b.sm.release', releaseToT, releaseFromT, 100)}
          {knob({ key: k + 'amt', label: 'b.mod.amount', color: color(), zero: 0.5, position: () => (e().amount + 1) / 2, text: () => AMOUNT_TEXT[k](e().amount),
            patch: v => putEnv({ amount: Math.round((clamp(v, 0, 1) * 2 - 1) * 100) / 100 }), def: 0.75 })}
        </div>
      </div>
    );
  };

  /** A target's LFO: a switch, its shape, speed, amount and delay. */
  const lfoRow = (k: ModTarget) => {
    const l = () => lfoOf(s(), k);
    const putLfo = (p: Partial<Lfo>): Partial<SamplerState> => ({ [LFO_KEY[k]]: { ...l(), ...p } });
    return (
      <div class={['modlfo', { off: !l().on }]}>
        <button class={['smptog', { on: l().on }]} aria-pressed={l().on ? 'true' : 'false'} title={t('b.mod.lfoTip')}
          onClick={() => set(putLfo({ on: !l().on }), 'b.mod.lfo', t(l().on ? 'b.fn.off' : 'b.fn.on'))}>{t('b.mod.lfo')}</button>
        <div class="seg" role="radiogroup" aria-label={t('b.mod.shape')}>
          <For each={SHAPES}>{(sh, i) => (
            <button role="radio" aria-checked={l().shape === i() ? 'true' : 'false'} class={{ on: l().shape === i() }} title={t(sh.label)} aria-label={t(sh.label)}
              onClick={() => set(putLfo({ shape: i() }), 'b.mod.shape', t(sh.label))}>
              <svg width="16" height="10" viewBox="0 0 16 10" aria-hidden="true"><path d={sh.path} fill="none" stroke="currentColor" stroke-width="1.5" /></svg>
            </button>
          )}</For>
        </div>
        <label class="chip fnsel">{t('b.mod.speed')}
          <select value={String(l().rate)} onChange={e => set(putLfo({ rate: +e.currentTarget.value }), 'b.mod.speed', RATES[+e.currentTarget.value].label)}>
            <For each={RATES}>{(r, i) => <option value={String(i())}>{r.label}</option>}</For>
          </select>
        </label>
        {k === 'vol'
          ? knob({ key: k + 'lamt', label: 'b.mod.depth', color: color(), position: () => Math.abs(l().amount), text: () => LFO_TEXT.vol(l().amount), patch: v => putLfo({ amount: Math.round(clamp(v, 0, 1) * 100) / 100 }), def: 0.5 })
          : knob({ key: k + 'lamt', label: 'b.mod.amount', color: color(), zero: 0.5, position: () => (l().amount + 1) / 2, text: () => LFO_TEXT[k](l().amount),
            patch: v => putLfo({ amount: Math.round((clamp(v, 0, 1) * 2 - 1) * 100) / 100 }), def: 0.75 })}
        {knob({ key: k + 'ldel', label: 'b.sm.delay', position: () => attackToT(Math.min(SAMPLER.attack.max, l().delayMs)), text: () => msText(l().delayMs),
          patch: v => putLfo({ delayMs: attackFromT(clamp(v, 0, 1)) }), def: 0 })}
      </div>
    );
  };

  const filterRow = () => {
    const ft = () => s().filterType ?? 0, cut = () => s().cutoff ?? SAMPLER.cutoff.max, res = () => s().res ?? 0;
    const logT = (hz: number) => Math.log(hz / SAMPLER.cutoff.min) / Math.log(SAMPLER.cutoff.max / SAMPLER.cutoff.min);
    const hz = (v: number) => Math.round(SAMPLER.cutoff.min * (SAMPLER.cutoff.max / SAMPLER.cutoff.min) ** clamp(v, 0, 1));
    const hzText = (v: number) => v >= 1000 ? (v / 1000).toFixed(v >= 10000 ? 0 : 1) + ' kHz' : v + ' Hz';
    return (
      <div class="modfilter">
        <div class="seg" role="radiogroup" aria-label={t('b.mod.filter')}>
          <For each={FILTERS}>{(f, i) => (
            <button role="radio" aria-checked={ft() === i() ? 'true' : 'false'} class={{ on: ft() === i() }} onClick={() => set({ filterType: i() }, 'b.mod.filter', t(f))}>{t(f)}</button>
          )}</For>
        </div>
        <span class={['modknobs', { dis: ft() === 0 }]}>
          {knob({ key: 'cut', label: 'b.mod.cutoff', color: color(), position: () => logT(cut()), text: () => hzText(cut()), patch: v => ({ cutoff: hz(v) }), def: 1 })}
          {knob({ key: 'res', label: 'b.mod.res', color: color(), position: res, text: () => Math.round(res() * 100) + ' %', patch: v => ({ res: Math.round(clamp(v, 0, 1) * 100) / 100 }), def: 0 })}
        </span>
      </div>
    );
  };

  return (
    <div class="modpage">
      <div class="seg modtargets" role="tablist" aria-label={t('b.mod.target')}>
        <For each={TARGETS}>{tg => (
          <button role="tab" aria-selected={target() === tg.key ? 'true' : 'false'} class={{ on: target() === tg.key }} onClick={() => setTarget(tg.key)}>
            <i class="moddot" style={{ '--k': tg.color, background: targetOn(s(), tg.key) ? tg.color : 'transparent' }} />{t(tg.label)}
          </button>
        )}</For>
      </div>
      <Show when={target() === 'vol'}>{props.volume()}</Show>
      <Show when={target() === 'flt'}>{filterRow()}{envPanel('flt')}</Show>
      <Show when={target() === 'pit'}>{envPanel('pit')}</Show>
      <Show when={target() === 'pan'}>{envPanel('pan')}</Show>
      {/* keyed by the target: each LFO row is its own */}
      <Show when={target()} keyed>{k => lfoRow(k)}</Show>
    </div>
  );
}

/** A modulation envelope's shape, bipolar around the middle line by its amount (not to time scale beyond its stages). */
function EnvShape(props: { env: ModEnv; color: string }) {
  const W = 220, H = 44;
  const path = () => {
    const e = props.env, total = e.attack + e.hold + e.decay + 400 + e.release || 1, sx = (W - 4) / total;
    const mid = H / 2, y = (v: number) => mid - v * e.amount * (mid - 4);
    const xa = 2 + e.attack * sx, xh = xa + e.hold * sx, xd = xh + e.decay * sx, xs = xd + 400 * sx, xr = xs + e.release * sx;
    return `M2 ${mid}L${xa} ${y(1)}L${xh} ${y(1)}L${xd} ${y(e.sustain)}L${xs} ${y(e.sustain)}L${xr} ${mid}`;
  };
  return (
    <svg class="modshape" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
      <line x1="0" x2={W} y1={H / 2} y2={H / 2} class="modmid" />
      <path d={path()} fill="none" stroke={props.color} stroke-width="1.6" vector-effect="non-scaling-stroke" />
    </svg>
  );
}
