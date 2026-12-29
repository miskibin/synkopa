import './TransitionDialog.css';
import { For, Show, untrack } from 'solid-js';
import { be, transitionNames, type TransitionKind } from '../api/backend';
import type { Clip } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal } from '../lib/reactive';
import { tempoClock } from '../lib/tempoLane';
import { createAudition } from './SmartAudition';
import { projectRevision } from '../state/edit';
import { S, srcOf } from '../state/store';
import { modal } from '../ui/modal';

const art: Record<Exclude<TransitionKind, 'snareRoll' | 'pickup'>, string> = {
  tapeStop: 'M3 5 C42 5 54 6 62 14 S70 27 81 27',
  stutter: 'M3 25V6H12V25 M17 25V6H26V25 M31 25V6H40V25 M45 25V7H49V25 M54 25V9H58V25 M63 25V12H67V25 M72 25V16H76V25',
  reverseReverb: 'M4 16h1 M10 15v2 M16 14v4 M22 15v2 M28 13v6 M34 12v8 M40 13v6 M46 10v12 M52 8v16 M58 10v12 M64 5v22 M70 2v28 M76 8v16',
  filterSweep: 'M3 26H16C48 26 37 6 68 6H81 M64 11L69 6L64 1',
  drumFill: 'M4 26V9 M10 26V21 M22 26V14 M28 26V20 M40 26V8 M52 26V14 M64 26V9 M76 26V3',
};

export function TransitionDialog(props: { clips: Clip[]; close: () => void }) {
  // The host validates this snapshot again before printing the selection.
  const { clipIds, title, start, end, revision, invalid } = untrack(() => {
    const clips = props.clips;
    const clipIds = clips.map(c => c.id);
    const title = clips.map(c => srcOf(c)?.name).join(' + ');
    const start = Math.min(...clips.map(c => c.start));
    const end = Math.max(...clips.map(c => c.start + c.len));
    const { secondsAt } = tempoClock(S.project.tempoPoints, S.project.bpm);
    const revision = projectRevision();
    const invalid = end - start < 1 - 1e-6 || secondsAt(end) - secondsAt(start) > 120 || clips.some(c => c.muted);
    return { clipIds, title, start, end, revision, invalid };
  });
  const lengths = [1, 2, 4, 8];
  const fits = (n: number) => end - start >= n - 1e-6;
  const [kind, setKind] = createSignal<TransitionKind>('tapeStop');
  const [beats, setBeats] = createSignal(fits(2) ? 2 : 1);
  const [amount, setAmount] = createSignal(85);
  const [fill, setFill] = createSignal<TransitionKind>('drumFill');
  const { busy, error, silence, close, Actions } = createAudition(props.close, () => !invalid, mode =>
    be().smartTransition({ clipIds, revision, kind: kind() === 'drumFill' ? fill() : kind(), beats: beats(), amount: amount() / 100, mode }));
  return <div class="overlay" onClick={e => { if (e.target === e.currentTarget) close(); }}>
    <div class="dialog transition-dlg" role="dialog" aria-modal="true" aria-label="Smart Transitions"
      ref={el => { modal(el, { close }, document.activeElement as HTMLElement); }}>
      <div class="hd"><strong>Smart Transitions</strong><span title={title}>{title}</span>
        <button aria-label={t('b.cw.close')} onClick={close}>×</button></div>
      <div class="tr-options">
        <For each={Object.keys(art) as (keyof typeof art)[]}>{k =>
          <button aria-pressed={kind() === k ? 'true' : 'false'} disabled={busy()} onClick={() => { silence(); setKind(k); }}>
            <svg viewBox="0 0 84 32" aria-hidden="true"><path d={art[k]} /></svg>{transitionNames[k]}
          </button>}
        </For>
      </div>
      <Show when={kind() === 'drumFill'}>
        <div class="tr-fill seg"><For each={['drumFill', 'snareRoll', 'pickup'] as const}>{k =>
          <button class={fill() === k ? 'on' : ''} disabled={busy()} aria-pressed={fill() === k ? 'true' : 'false'}
            onClick={() => { silence(); setFill(k); }}>{k === 'drumFill' ? 'Toms' : transitionNames[k]}</button>}
        </For></div>
      </Show>
      <div class="tr-settings">
        <div>{t('d.sl.beatsMode')}</div>
        <div class="seg"><For each={lengths}>{n =>
          <button class={beats() === n ? 'on' : ''} disabled={busy() || !fits(n)} aria-pressed={beats() === n ? 'true' : 'false'}
            onClick={() => { silence(); setBeats(n); }}>{n}</button>}
        </For></div>
        <label>{t('b.fn.amount')}<input type="range" min="1" max="100" value={amount()} disabled={busy()}
          onInput={e => { silence(); setAmount(e.currentTarget.valueAsNumber); }} /><output>{amount()}%</output></label>
      </div>
      <p class="tr-note">{t('b.tr.info')}</p>
      <Show when={invalid || error()}><p role="alert">{invalid ? t('b.tr.invalid') : error()}</p></Show>
      <Actions />
    </div>
  </div>;
}
