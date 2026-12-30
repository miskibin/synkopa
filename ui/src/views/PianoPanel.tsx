// Synkopa Piano: the open grand with its moving strings over one quiet row of knobs, grouped as the
// sound travels: the hammer, the strings, the microphones, the room, the pedals. A knob shows its
// value in place of its name while the pointer is on it.
import { For, Show } from 'solid-js';
import { createSignal } from '../lib/reactive';
import type { Channel, PianoParam, PianoState } from '../api/types';
import { t, type TranslationKey } from '../lib/i18n';
import { PIANO_LABEL_KEY } from '../lib/automation';
import { PIANO_PRESETS, pianoDefault, pianoDenorm, pianoKnob, pianoNorm, pianoPreset, pianoText } from '../lib/piano';
import { autoDisplay, autoTweak, autoWheel, isAutomated, isOverridden, paramMenu, type Tweak } from '../state/automation';
import { commit } from '../state/edit';
import { locateMatches } from '../state/locate';
import { chanById, chanOp } from '../state/pattern';
import { say } from '../state/ui';
import { Knob } from '../ui/Knob';
import { GrandPianoView } from './GrandPianoView';

type PianoChannel = Extract<Channel, { kind: 'piano' }>;

const TIP: Record<PianoParam, TranslationKey> = {
  hammer: 'd.gp.hammerTip', dynamics: 'd.gp.dynamicsTip', unison: 'd.gp.unisonTip', sustain: 'd.gp.sustainTip', resonance: 'd.gp.resonanceTip', action: 'd.gp.actionTip',
  lid: 'd.gp.lidTip', distance: 'd.gp.distanceTip', width: 'd.gp.widthTip', space: 'd.gp.spaceTip', room: 'd.gp.roomTip', tune: 'd.gp.tuneTip', pedal: 'd.gp.pedalTip', soft: 'd.gp.softTip',
};
const GROUPS: { name: TranslationKey; params: PianoParam[] }[] = [
  { name: 'd.gp.gHammer', params: ['hammer', 'dynamics', 'action'] },
  { name: 'd.gp.gStrings', params: ['sustain', 'resonance', 'unison', 'tune'] },
  { name: 'd.gp.gMics', params: ['lid', 'distance', 'width'] },
  { name: 'd.gp.gRoom', params: ['space', 'room'] },
  { name: 'd.gp.gPedals', params: ['pedal', 'soft'] },
];

export function PianoPanel(props: { c: PianoChannel }) {
  const live = () => (chanById(props.c.id) ?? props.c) as PianoChannel;
  const base = () => live().piano;
  const [browsing, setBrowsing] = createSignal(false);
  const target = (param: PianoParam) => ({ kind: 'piano' as const, chanId: props.c.id, param });
  const val = (param: PianoParam) => (pianoKnob(param).live ? autoDisplay(target(param)) : null) ?? base()[param];
  const write = (next: PianoState) => [chanOp(live(), { piano: next } as Partial<Channel>)];
  const set = (param: PianoParam, x: number) => write({ ...base(), preset: null, [param]: param === 'sustain' ? Number(x.toFixed(1)) : Math.round(x) });

  const isInit = () => { const d = pianoDefault(), b = base(); return b.preset == null && (Object.keys(PIANO_LABEL_KEY) as PianoParam[]).every(p => b[p] === d[p]); };
  const load = (name: string) => {
    const next = pianoPreset(name); if (!next) return;
    commit(write(next), t('d.gp.presetUndo', { name }));
    say(t('d.gp.presetSay', { name }));
  };
  const step = (d: number) => {
    const i = PIANO_PRESETS.findIndex(p => p.name === (isInit() ? 'Concert Grand' : base().preset)), n = PIANO_PRESETS.length;
    load(PIANO_PRESETS[i < 0 ? (d > 0 ? 0 : n - 1) : (i + d + n) % n].name);
  };

  const knob = (param: PianoParam) => {
    const k = pianoKnob(param), gest = () => t('d.gp.gest', { name: t(PIANO_LABEL_KEY[param]) }), key = 'gp:' + param + ':' + props.c.id;
    const text = () => pianoText(param, val(param)), op = (v: number) => set(param, pianoDenorm(param, v));
    const reset = () => commit(set(param, k.def), gest());
    // only a live knob can be automated
    const auto = () => (k.live ? target(param) : null);
    let g: Tweak | null = null;
    return (
      <Knob key={key} label={t(PIANO_LABEL_KEY[param])} title={t('d.gp.knobTitle', { title: t(TIP[param]) })}
        t={() => pianoNorm(param, val(param))} zero={param === 'tune' ? () => 0.5 : undefined} text={text} color="var(--gp-brass)"
        automated={() => k.live && isAutomated(target(param))} overridden={() => k.live && isOverridden(target(param))} locate={() => locateMatches(target(param))}
        onMenu={k.live ? (x, y) => paramMenu(x, y, target(param), reset, props.c.color) : undefined}
        onStart={() => { g = autoTweak(auto(), gest(), op); }}
        onChange={v => { g?.move(v); say(props.c.name + ' · ' + t(PIANO_LABEL_KEY[param]).toLowerCase() + ' ' + text()); }}
        onEnd={() => { g?.end(); g = null; }}
        onReset={reset}
        onWheel={v => autoWheel(auto(), key, gest(), v, op)} />
    );
  };

  return (
    <div class="gp-panel">
      <div class="gp-stage">
        <GrandPianoView chan={props.c.id} lid={() => val('lid') / 100} pedal={() => val('pedal') / 100} />
        <div class="gp-over">
          <div class="syn-preset">
            <button class="arrow" title={t('b.sp.prev')} onClick={() => step(-1)}>‹</button>
            <button class={['name', { open: browsing() }]} onClick={() => setBrowsing(!browsing())} title={t('d.gp.choosePreset')} aria-expanded={browsing() ? 'true' : 'false'}>
              <span class="ell">{base().preset ?? (isInit() ? 'Concert Grand' : t('b.sp.custom'))}</span>
            </button>
            <button class="arrow" title={t('b.sp.next')} onClick={() => step(1)}>›</button>
          </div>
          <Show when={browsing()}>
            <div class="gp-presets">
              <For each={PIANO_PRESETS}>{p => (
                <button class={{ on: base().preset === p.name }} onClick={() => { load(p.name); setBrowsing(false); }}>{p.name}</button>
              )}</For>
            </div>
          </Show>
        </div>
        <div class="gp-legend" aria-hidden="true"><span class="own">{t('d.gp.legStruck')}</span><span class="along">{t('d.gp.legAlong')}</span></div>
      </div>
      <div class="gp-knobs">
        <For each={GROUPS}>{s => (
          <section class="gp-group" style={{ 'flex-grow': s.params.length }}>
            <header>{t(s.name)}</header>
            <div class="gp-row">{s.params.map(knob)}</div>
          </section>
        )}</For>
      </div>
    </div>
  );
}
