// A channel's Functions page (FL Studio's Channel settings ▸ Miscellaneous): what the channel does
// to its notes before they sound, the same for every kind of channel — the keys it plays, mono with
// glide, an arpeggiator, a note echo and its own swing. A sampler adds its cut group.
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { chanFuncDefault, RATES, type ChanFunc, type Channel } from '../api/types';
import { clamp } from '../lib/format';
import { t, type TranslationKey } from '../lib/i18n';
import { noteName } from '../lib/pitch';
import { commit, Gesture } from '../state/edit';
import { chanOp } from '../state/pattern';
import { say } from '../state/ui';
import { Knob } from '../ui/Knob';

/** The channel's functions, with the defaults filled in. */
export const funcOf = (c: Channel): ChanFunc => {
  const d = chanFuncDefault(), f = c.func;
  return f ? { ...d, ...f, arp: { ...d.arp, ...f.arp }, echo: { ...d.echo, ...f.echo } } : d;
};
/** Whether any function changes how the channel's notes play (the tab's light). */
export function funcActive(c: Channel): boolean {
  const f = funcOf(c);
  return f.keyLo > 0 || f.keyHi < 127 || f.mono || f.arp.mode > 0 || f.echo.on || f.swing > 0;
}
/** The key range for the keyboard, when the channel does not play every key. */
export const funcRange = (c: Channel): readonly [number, number] | undefined => {
  const f = funcOf(c);
  return f.keyLo > 0 || f.keyHi < 127 ? [f.keyLo, f.keyHi] : undefined;
};

const ARP_MODES: TranslationKey[] = ['b.fn.arpOff', 'b.fn.arpUp', 'b.fn.arpDown', 'b.fn.arpUpDown', 'b.fn.arpRandom'];
const KEYS = Array.from({ length: 128 }, (_, k) => k);

export function FunctionsPage(props: { channel: () => Channel; cut?: JSX.Element }) {
  const c = props.channel;
  const f = () => funcOf(c());
  const glides = () => c().kind !== 'plugin';
  const op = (patch: Partial<ChanFunc>) => chanOp(c(), { func: { ...f(), ...patch } });
  const set = (patch: Partial<ChanFunc>, label: TranslationKey, heard?: string) => {
    commit([op(patch)], t(label));
    if (heard) say(c().name + ' · ' + heard);
  };
  /** A knob over a function's value: one undo step per drag. */
  const knob = (o: { key: string; label: TranslationKey; position: () => number; text: () => string; patch: (v: number) => Partial<ChanFunc>; def: number; title?: TranslationKey }) => {
    let g: Gesture | null = null;
    return <Knob key={'fn' + o.key + c().id} size="sm" label={t(o.label)} title={o.title ? t(o.title) : undefined} t={o.position} text={o.text}
      onStart={() => { g = new Gesture(t(o.label)); }}
      onChange={v => { g?.update([op(o.patch(v))]); say(c().name + ' · ' + t(o.label) + ' ' + o.text()); }}
      onEnd={() => { g?.end(); g = null; }}
      onReset={() => commit([op(o.patch(o.def))], t(o.label))}
      onWheel={v => commit([op(o.patch(v))], t(o.label))} />;
  };
  const rateSelect = (value: () => number, pick: (i: number) => void, label: TranslationKey, disabled?: () => boolean) => (
    <label class={['chip fnsel', { dis: !!disabled?.() }]} title={t(label)}>
      {t(label)}
      <select value={String(value())} disabled={disabled?.()} onChange={e => pick(+e.currentTarget.value)}>
        <For each={RATES}>{(r, i) => <option value={String(i())}>{r.label}</option>}</For>
      </select>
    </label>
  );

  return (
    <div class="fnpage">
      <span class="fnl">{t('b.fn.keys')}</span>
      <div class="fnrow" title={t('b.fn.keysTip')}>
        <label class="chip fnsel">{t('b.fn.from')}
          <select value={String(f().keyLo)} onChange={e => { const lo = +e.currentTarget.value; set({ keyLo: lo, keyHi: Math.max(lo, f().keyHi) }, 'b.fn.keys', noteName(lo) + ' – ' + noteName(Math.max(lo, f().keyHi))); }}>
            <For each={KEYS}>{k => <option value={String(k)}>{noteName(k)}</option>}</For>
          </select>
        </label>
        <label class="chip fnsel">{t('b.fn.to')}
          <select value={String(f().keyHi)} onChange={e => { const hi = +e.currentTarget.value; set({ keyHi: hi, keyLo: Math.min(hi, f().keyLo) }, 'b.fn.keys', noteName(Math.min(hi, f().keyLo)) + ' – ' + noteName(hi)); }}>
            <For each={KEYS}>{k => <option value={String(k)}>{noteName(k)}</option>}</For>
          </select>
        </label>
        <Show when={f().keyLo > 0 || f().keyHi < 127}>
          <button class="smallbtn" onClick={() => set({ keyLo: 0, keyHi: 127 }, 'b.fn.keys', t('b.fn.allKeys'))}>{t('b.fn.allKeys')}</button>
        </Show>
      </div>

      <span class="fnl">{t('b.fn.notes')}</span>
      <div class="fnrow">
        <div class="seg" role="radiogroup" aria-label={t('b.fn.notes')}>
          <button role="radio" aria-checked={f().mono ? 'false' : 'true'} class={{ on: !f().mono }} title={t('b.fn.polyTip')} onClick={() => set({ mono: false }, 'b.fn.notes', t('b.fn.poly'))}>{t('b.fn.poly')}</button>
          <button role="radio" aria-checked={f().mono ? 'true' : 'false'} class={{ on: f().mono }} title={t(glides() ? 'b.fn.monoTip' : 'b.fn.monoTipPlugin')} onClick={() => set({ mono: true }, 'b.fn.notes', t('b.fn.mono'))}>{t('b.fn.mono')}</button>
        </div>
        <Show when={glides()} fallback={<span class="fnhint">{t('b.fn.noGlidePlugin')}</span>}>
          <div class={['fnknob', { dis: !f().mono }]} title={f().mono ? t('b.fn.glideTip') : t('b.fn.glideNeedsMono')}>
            {knob({ key: 'glide', label: 'b.fn.glide', position: () => Math.sqrt(f().glide / 2000), text: () => Math.round(f().glide) + ' ms',
              patch: v => ({ glide: Math.round(clamp(v, 0, 1) ** 2 * 2000) }), def: 0 })}
          </div>
        </Show>
      </div>

      <Show when={props.cut}>
        <span class="fnl">{t('b.sm.cut')}</span>
        <div class="fnrow">{props.cut}</div>
      </Show>

      <span class="fnl">{t('b.fn.arp')}</span>
      <div class="fnrow">
        <div class="seg" role="radiogroup" aria-label={t('b.fn.arp')}>
          <For each={ARP_MODES}>{(m, i) => (
            <button role="radio" aria-checked={f().arp.mode === i() ? 'true' : 'false'} class={{ on: f().arp.mode === i() }}
              onClick={() => set({ arp: { ...f().arp, mode: i() } }, 'b.fn.arp', t(m))}>{t(m)}</button>
          )}</For>
        </div>
        <span class={['fnsub', { dis: f().arp.mode === 0 }]}>
          {rateSelect(() => f().arp.rate, i => set({ arp: { ...f().arp, rate: i } }, 'b.fn.speed', RATES[i].label), 'b.fn.speed', () => f().arp.mode === 0)}
          <label class={['chip fnsel', { dis: f().arp.mode === 0 }]}>{t('b.fn.range')}
            <select value={String(f().arp.range)} disabled={f().arp.mode === 0} onChange={e => set({ arp: { ...f().arp, range: +e.currentTarget.value } }, 'b.fn.range')}>
              <For each={[1, 2, 3, 4]}>{n => <option value={String(n)}>{t(n === 1 ? 'b.fn.oct' : 'b.fn.octs', { n })}</option>}</For>
            </select>
          </label>
          {knob({ key: 'gate', label: 'b.fn.gate', position: () => (f().arp.gate - 0.05) / 0.95, text: () => Math.round(f().arp.gate * 100) + ' %',
            patch: v => ({ arp: { ...f().arp, gate: Math.round((0.05 + clamp(v, 0, 1) * 0.95) * 100) / 100 } }), def: (0.5 - 0.05) / 0.95 })}
        </span>
      </div>

      <span class="fnl">{t('b.fn.echo')}</span>
      <div class="fnrow">
        <button class={['smptog', { on: f().echo.on }]} aria-pressed={f().echo.on ? 'true' : 'false'} title={t('b.fn.echoTip')}
          onClick={() => set({ echo: { ...f().echo, on: !f().echo.on } }, 'b.fn.echo', t(f().echo.on ? 'b.fn.off' : 'b.fn.on'))}>{t('b.fn.echo')}</button>
        <span class={['fnsub', { dis: !f().echo.on }]}>
          <label class={['chip fnsel', { dis: !f().echo.on }]}>{t('b.fn.times')}
            <select value={String(f().echo.times)} disabled={!f().echo.on} onChange={e => set({ echo: { ...f().echo, times: +e.currentTarget.value } }, 'b.fn.times')}>
              <For each={[1, 2, 3, 4, 5, 6, 7, 8]}>{n => <option value={String(n)}>{n}</option>}</For>
            </select>
          </label>
          {rateSelect(() => f().echo.rate, i => set({ echo: { ...f().echo, rate: i } }, 'b.fn.every', RATES[i].label), 'b.fn.every', () => !f().echo.on)}
          {knob({ key: 'fade', label: 'b.fn.fade', title: 'b.fn.fadeTip', position: () => f().echo.fade, text: () => Math.round(f().echo.fade * 100) + ' %',
            patch: v => ({ echo: { ...f().echo, fade: Math.round(clamp(v, 0, 1) * 100) / 100 } }), def: 0.5 })}
        </span>
      </div>

      <span class="fnl">{t('b.fn.swing')}</span>
      <div class="fnrow">
        {knob({ key: 'swing', label: 'b.fn.swing', title: 'b.fn.swingTip', position: () => f().swing, text: () => Math.round(f().swing * 100) + ' %',
          patch: v => ({ swing: Math.round(clamp(v, 0, 1) * 100) / 100 }), def: 0 })}
        <span class="fnhint">{t('b.fn.swingTip')}</span>
      </div>
    </div>
  );
}
