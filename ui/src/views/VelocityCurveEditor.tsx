import { Show } from 'solid-js';
import { createSignal } from '../lib/reactive';
import { kept } from '../ui/keptValue';
import type { VelocityCurve } from '../api/types';
import { curvePoints, curveWord, isLinear, LINEAR_CURVE, mapVelocity, sanitizeCurve } from '../lib/velocityCurve';
import { midiLastHit, midiStatus, setMidiVelocityCurve } from '../state/midi';
import { t } from '../lib/i18n';

const W = 120, H = 72;

/**
 * Settings → MIDI rows that shape the keyboard's own velocity (FL Studio's note-on velocity curve,
 * Ableton Velocity's Out Low / Out Hi): a soft↔hard touch slider, the output range, and a live
 * preview with the last struck key mapped through the curve being edited. Label/control pairs for
 * the MIDI page's `.form` grid. The slider previews while dragged and is saved when released.
 */
export function VelocityCurveRows(props: { run: (p: Promise<void>) => void }) {
  const saved = () => midiStatus()?.velocityCurve ?? LINEAR_CURVE;
  /** The curve while the slider is dragged or a save is in flight; null = the saved one. */
  const [draft, setDraft] = createSignal<VelocityCurve | null>(null);
  const cur = () => draft() ?? saved();
  /** The newest save: only its completion hands the display back to the saved status. */
  let seq = 0;
  const commit = (c: VelocityCurve) => {
    const s = sanitizeCurve(c), mine = ++seq;
    setDraft(s);
    props.run(setMidiVelocityCurve(s).finally(() => { if (mine === seq) setDraft(null); }));
  };
  const word = () => t(`d.set.vcurve.${curveWord(cur().curve)}`);
  const hit = () => midiLastHit();
  let slider!: HTMLInputElement, minIn!: HTMLInputElement, maxIn!: HTMLInputElement;
  const num = (el: HTMLInputElement, key: 'min' | 'max') => {
    const v = Math.round(+el.value);
    if (el.value === '' || !Number.isFinite(v)) { el.value = String(cur()[key]); return; }
    const next = sanitizeCurve({ ...cur(), [key]: v });
    el.value = String(next[key]);
    commit(next);
  };
  return (
    <>
      <label for="vcurve">{t('d.set.vcurve')}</label>
      <div class="row" style={{ gap: '6px' }} title={t('d.set.vcurve.tip')}>
        <span class="note">{t('d.set.vcurve.hard')}</span>
        <input id="vcurve" ref={slider} type="range" min="-100" max="100" step="1" style={{ flex: 1, 'min-width': 0 }}
          value={kept(slider, cur().curve)}
          aria-valuetext={cur().curve === 0 ? word() : `${word()} ${Math.abs(cur().curve)}`}
          onInput={e => {
            ++seq;
            setDraft({ ...cur(), curve: +e.currentTarget.value });
          }}
          onChange={e => commit({ ...cur(), curve: +e.currentTarget.value })}
          onDblClick={() => commit({ ...cur(), curve: 0 })} />
        <span class="note">{t('d.set.vcurve.soft')}</span>
        <span class="note mono" style={{ flex: 'none', width: '44px', 'text-align': 'right' }}>{cur().curve === 0 ? word() : `${cur().curve > 0 ? '+' : '−'}${Math.abs(cur().curve)}`}</span>
      </div>
      <label for="vrange-min">{t('d.set.vrange')}</label>
      <div class="row" style={{ gap: '6px' }} title={t('d.set.vrange.tip')}>
        <input id="vrange-min" ref={minIn} class="textin" type="number" min="1" max="127" step="1" style={{ width: '56px' }}
          aria-label={t('d.set.vrange.min')} value={kept(minIn, cur().min)} onChange={e => num(e.currentTarget, 'min')} />
        <span class="note">–</span>
        <input ref={maxIn} class="textin" type="number" min="1" max="127" step="1" style={{ width: '56px' }}
          aria-label={t('d.set.vrange.max')} value={kept(maxIn, cur().max)} onChange={e => num(e.currentTarget, 'max')} />
        <span style={{ flex: 1 }} />
        <Show when={!isLinear(cur())}>
          <button class="smallbtn" style={{ height: '24px' }} title={t('d.set.vcurve.reset.tip')} onClick={() => commit(LINEAR_CURVE)}>{t('d.set.vcurve.reset')}</button>
        </Show>
      </div>
      <span />
      <div class="row" style={{ gap: '10px', 'align-items': 'flex-end' }}>
        <svg width={W} height={H} viewBox={`-2 -2 ${W + 4} ${H + 4}`} role="img" aria-label={t('d.set.vcurve.preview')}>
          <rect x="0" y="0" width={W} height={H} fill="var(--bg1)" stroke="var(--bg5)" />
          <line x1="0" y1={H} x2={W} y2="0" stroke="var(--fg5)" stroke-dasharray="3 3" />
          <polyline points={curvePoints(cur(), W, H)} fill="none" stroke="var(--blue)" stroke-width="2" stroke-linejoin="round" />
          <Show when={hit()}>{v => {
            const out = () => mapVelocity(cur(), v());
            return <circle data-testid="vcurve-hit" cx={((v() - 1) / 126) * W} cy={H - ((out() - 1) / 126) * H} r="4" fill="var(--fg-hi)" stroke="var(--blue)" stroke-width="1.5" />;
          }}</Show>
        </svg>
        <span class="note mono" data-testid="vcurve-readout">
          {hit() != null ? t('d.set.vcurve.last', { in: hit()!, out: mapVelocity(cur(), hit()!) }) : t('d.set.vcurve.play')}
        </span>
      </div>
    </>
  );
}
