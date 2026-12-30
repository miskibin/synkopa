import './TransitionDialog.css';
import { For, Show, untrack } from 'solid-js';
import { be, variationNames, type VariationKind, type VariationPlan, type VariationArgs } from '../api/backend';
import type { Clip, Note } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal, onCleanup } from '../lib/reactive';
import { channelSoloActive } from '../lib/audibility';
import { projectRevision, enqueue } from '../state/edit';
import { S, srcOf } from '../state/store';
import { modal } from '../ui/modal';
import { createAudition } from './SmartAudition';

export const variationStage = 'ALPHA';

const shapes = {
  answer: 'M2 9h12 M17 15h8 M28 9h8 M48 24h9 M60 18h10 M73 22h8',
  shadow: 'M3 9h16 M23 4h13 M40 12h16 M60 7h20 M3 23h16 M23 18h13 M40 26h16 M60 21h20',
  arpeggio: 'M2 26h6 M12 18h6 M22 10h6 M32 18h6 M44 22h6 M54 14h6 M64 6h6 M74 14h6',
};

function Sketch(props: { plan: VariationPlan; beats: number }) {
  const { motif, notes } = untrack(() => props.plan);
  const keys = [...motif, ...notes].map(n => n.p ?? 60);
  const lo = Math.min(...keys), hi = Math.max(...keys);
  const scale = 86 / Math.max(12, hi - lo);
  const x = (step: number) => step * 640 / (4 * props.beats);
  const lane = (data: Note[], style: string) => <g class={style}><For each={data}>{n =>
    <rect x={x(n.step)} y={57 - ((n.p ?? 60) - (lo+hi)/2) * scale} width={Math.max(2, x(n.len) - 1.5)} height="5" rx="1.5" />
  }</For></g>;
  return <svg class="var-sketch" viewBox="0 0 640 120" preserveAspectRatio="none" aria-hidden="true">
    <For each={Array.from({ length: Math.ceil(props.beats) }, (_, i) => i)}>{i =>
      <path d={'M' + x(i * 4) + ' 0v120'} stroke="currentColor" opacity={i % 4 === 0 ? 0.3 : 0.11} />
    }</For>
    <path d="M0 30H640 M0 60H640 M0 90H640" stroke="currentColor" opacity="0.08" />
    {lane(motif, 'var-origin')}{lane(notes, 'var-layer')}
  </svg>;
}

export function VariationDialog(props: { clip: Clip; close: () => void }) {
  const { clip, title, revision, sources, targets } = untrack(() => {
    const clip = props.clip, title = srcOf(clip)?.name ?? '';
    const p = S.project, channels = p.channels ?? [];
    const solo = channelSoloActive(channels, p.tracks);
    const available = channels.filter(ch => !ch.mute && (!solo || ch.solo));
    const pat = clip.kind === 'pat' ? p.patterns.find(p => p.id === clip.ref) : null;
    const ids = new Set(pat?.notes.filter(n => !n.muted).map(n => n.ch));
    const sources = available.filter(x => ids.has(x.id));
    const targets = available.filter(x => !x.frozen && !x.midiOut && x.kind !== 'sample');
    return { clip, title, revision: projectRevision(), sources, targets };
  });
  const [kind, setKind] = createSignal<VariationKind>('answer');
  const [octave, setOctave] = createSignal(0);
  const [target, setTarget] = createSignal<number | null>(null);
  const [source, setSource] = createSignal<number | null>(null);
  const [plan, setPlan] = createSignal<VariationPlan | null>(null);
  const [problem, setProblem] = createSignal('');
  const args = (mode: VariationArgs['mode']): VariationArgs =>
    ({ clipId: clip.id, revision, sourceChannel: source(), target: target(), kind: kind(), octave: octave(), mode });
  const { silence, busy, error, close, Actions } = createAudition(props.close, () => !!plan(), async mode => {
    const reply = await be().smartVariation(args(mode));
    if ('notes' in reply) throw new Error('Unexpected variation plan');
    return reply;
  });
  let generation = 0;
  let disposed = false;
  onCleanup(() => { disposed = true; generation++; });
  async function refresh() {
    if (disposed) return;
    silence();
    const id = ++generation;
    setPlan(null);
    setProblem('');
    try {
      const request = args('plan');
      // after the edits made so far, but not ahead of the next ones: a long clip takes a while to analyse
      await enqueue(() => Promise.resolve());
      const r = id === generation ? await be().smartVariation(request) : null;
      if (id !== generation) return;
      if (r && 'notes' in r) setPlan(r);
      else setProblem(t('b.tr.invalid'));
    } catch (e) { if (id === generation) setProblem(String(e)); }
  }
  queueMicrotask(() => void refresh());
  function choose(k: VariationKind) {
    setKind(k);
    setOctave(k === 'shadow' ? -1 : 0);
    void refresh();
  }
  return <div class="overlay" onClick={e => { if (e.target === e.currentTarget) close(); }}>
    <div class="dialog transition-dlg var-dlg" role="dialog" aria-modal="true" aria-labelledby="smart-variations-title"
      ref={el => { modal(el, { close }, document.activeElement as HTMLElement); }}>
      <div class="hd"><strong id="smart-variations-title">Smart Variations <span class="choice-badge">{variationStage}</span></strong><span title={title}>{title}</span>
        <button aria-label={t('b.cw.close')} onClick={close}>×</button></div>
      <div class="var-routing">
        <label>{t('b.var.from')}<select value={source() ?? ''} disabled={busy() || !sources.length}
          onChange={e => { setSource(Number(e.currentTarget.value) || null); void refresh(); }}>
          <option value="">{title}</option>
          <For each={sources}>{ch => <option value={ch.id}>{ch.name}</option>}</For>
        </select></label>
        <span aria-hidden="true">→</span>
        <label>{t('b.var.to')}<select value={target() ?? ''} disabled={busy()}
          onChange={e => { setTarget(Number(e.currentTarget.value) || null); void refresh(); }}>
          <option value="">＋ {clip.kind === 'audio' && kind() === 'answer' ? 'Loop tone' : 'Velvet Rhodes'}</option>
          <For each={targets}>{ch => <option value={ch.id}>{ch.name}</option>}</For>
        </select></label>
      </div>
      <div class="tr-options">
        <For each={Object.keys(shapes) as VariationKind[]}>{k =>
          <button aria-pressed={kind() === k ? 'true' : 'false'} disabled={busy()} onClick={() => choose(k)}>
            <svg viewBox="0 0 84 32" aria-hidden="true"><path d={shapes[k]} /></svg>{variationNames[k]}
          </button>}
        </For>
      </div>
      <div class="var-meta">
        <span class="var-dot">{t('d.clean.original')}</span><span class="var-dot var-new">{variationNames[kind()]} {plan() ? '(' + plan()!.notes.length + ')' : ''}</span>
        <label>{t('b.pe.octave')}</label>
        <div class="seg"><For each={[-1,0,1]}>{o =>
          <button class={octave() === o ? 'on' : ''} disabled={busy()} aria-pressed={octave() === o ? 'true' : 'false'}
            onClick={() => { silence(); setOctave(o); void refresh(); }}>{o > 0 ? '+1' : o}</button>}
        </For></div>
      </div>
      <div class="var-chart">
        <Show when={plan()} fallback={<span role="status">{problem() || t('d.smp.rendering')}</span>}>
          {p => <Sketch plan={p()} beats={clip.len} />}
        </Show>
      </div>
      <p class="tr-note">{plan()?.context ? t('b.var.context') + ' ' : ''}{t('b.var.info')}</p>
      <Show when={error()}><p role="alert">{error()}</p></Show>
      <Actions />
    </div>
  </div>;
}
