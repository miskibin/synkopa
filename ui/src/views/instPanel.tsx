// What the panels of the computed instruments (Synkopa Piano, Synkopa Choir, Synkopa Guitar, Synkopa Flute) share: the preset bar
// and a row of quiet knobs that show their value in place of their name while the pointer is on them.
import { For, Show } from 'solid-js';
import { createSignal } from '../lib/reactive';
import type { AutoTarget, Channel, Op } from '../api/types';
import { t, type TranslationKey } from '../lib/i18n';
import type { KnobState, KnobTable } from '../lib/knobTable';
import { autoDisplay, autoTweak, autoWheel, isAutomated, isOverridden, paramMenu, type Tweak } from '../state/automation';
import { commit } from '../state/edit';
import { locateMatches } from '../state/locate';
import { say } from '../state/ui';
import { Knob } from '../ui/Knob';

export interface InstPanel<P extends string> {
  /** The instrument's name, for undo labels and the status line. */
  title: string;
  /** Its knobs' keys begin with this: instrument and channel. */
  keys: string;
  chan: () => Channel;
  state: () => KnobState<P>;
  table: KnobTable<P>;
  label: Record<P, TranslationKey>;
  tip: Partial<Record<P, TranslationKey>>;
  text: (id: P, x: number) => string;
  round: (id: P, x: number) => number;
  color: string;
  target: (id: P) => AutoTarget;
  write: (next: KnobState<P>) => Op[];
}

/** The value shown: the envelope's while a playlist clip moves the knob. */
export const shown = <P extends string>(p: InstPanel<P>, id: P) => (p.table.knob(id).live ? autoDisplay(p.target(id)) : null) ?? p.state()[id];
export const setOps = <P extends string>(p: InstPanel<P>, id: P, x: number) => p.write({ ...p.state(), preset: null, [id]: p.round(id, x) } as KnobState<P>);
export const gestName = <P extends string>(p: InstPanel<P>, id: P) => t('d.gp.gest', { name: t(p.label[id]), inst: p.title });

export function InstKnob<P extends string>(props: { p: InstPanel<P>; id: P; bipolar?: boolean }) {
  const { p, id } = props, k = p.table.knob(id), gest = () => gestName(p, id), key = p.keys + ':' + id;
  const text = () => p.text(id, shown(p, id)), op = (v: number) => setOps(p, id, p.table.denorm(id, v));
  const reset = () => commit(setOps(p, id, k.def), gest());
  const tip = p.tip[id];
  // only a live knob can be automated
  const auto = () => (k.live ? p.target(id) : null);
  let g: Tweak | null = null;
  return (
    <Knob key={key} label={t(p.label[id])} title={tip && t('d.gp.knobTitle', { title: t(tip) })}
      t={() => p.table.norm(id, shown(p, id))} zero={props.bipolar ? () => 0.5 : undefined} text={text} color={p.color}
      automated={() => k.live && isAutomated(p.target(id))} overridden={() => k.live && isOverridden(p.target(id))} locate={() => locateMatches(p.target(id))}
      onMenu={k.live ? (x, y) => paramMenu(x, y, p.target(id), reset, p.chan().color) : undefined}
      onStart={() => { g = autoTweak(auto(), gest(), op); }}
      onChange={v => { g?.move(v); say(p.chan().name + ' · ' + t(p.label[id]).toLowerCase() + ' ' + text()); }}
      onEnd={() => { g?.end(); g = null; }}
      onReset={reset}
      onWheel={v => autoWheel(auto(), key, gest(), v, op)} />
  );
}

export function KnobGroups<P extends string>(props: { p: InstPanel<P>; groups: { name: TranslationKey; params: P[] }[]; bipolar: P[] }) {
  return (
    <div class="gp-knobs">
      <For each={props.groups}>{s => (
        <section class="gp-group" style={{ 'flex-grow': s.params.length }}>
          <header>{t(s.name)}</header>
          <div class="gp-row">{s.params.map(id => <InstKnob p={props.p} id={id} bipolar={props.bipolar.includes(id)} />)}</div>
        </section>
      )}</For>
    </div>
  );
}

/** ‹ name › and the list the name opens. */
export function PresetBar<P extends string>(props: { p: InstPanel<P> }) {
  const p = props.p, all = p.table.presets;
  const [browsing, setBrowsing] = createSignal(false);
  const untouched = () => p.table.untouched(p.state());
  const load = (name: string) => {
    const next = p.table.preset(name); if (!next) return;
    commit(p.write(next), t('d.gp.presetUndo', { name, inst: p.title }));
    say(t('d.gp.presetSay', { name, inst: p.title }));
  };
  const step = (d: number) => {
    const i = all.findIndex(q => q.name === (untouched() ? all[0].name : p.state().preset)), n = all.length;
    load(all[i < 0 ? (d > 0 ? 0 : n - 1) : (i + d + n) % n].name);
  };
  return (
    <div class="gp-over">
      <div class="syn-preset">
        <button class="arrow" title={t('b.sp.prev')} onClick={() => step(-1)}>‹</button>
        <button class={['name', { open: browsing() }]} onClick={() => setBrowsing(!browsing())} title={t('d.gp.choosePreset')} aria-expanded={browsing() ? 'true' : 'false'}>
          <span class="ell">{p.state().preset ?? (untouched() ? all[0].name : t('b.sp.custom'))}</span>
        </button>
        <button class="arrow" title={t('b.sp.next')} onClick={() => step(1)}>›</button>
      </div>
      <Show when={browsing()}>
        <div class="gp-presets">
          <For each={all}>{q => (
            <button class={{ on: p.state().preset === q.name }} onClick={() => { load(q.name); setBrowsing(false); }}>{q.name}</button>
          )}</For>
        </div>
      </Show>
    </div>
  );
}
