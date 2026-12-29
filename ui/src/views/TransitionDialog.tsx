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
import { channelSoloActive } from '../lib/audibility';
import { modal } from '../ui/modal';

const art: Record<Exclude<TransitionKind, 'snareRoll'>, string> = {
  tapeStop: 'M3 5 C42 5 54 6 62 14 S70 27 81 27',
  stutter: 'M3 25V6H12V25 M17 25V6H26V25 M31 25V6H40V25 M45 25V7H49V25 M54 25V9H58V25 M63 25V12H67V25 M72 25V16H76V25',
  reverseReverb: 'M4 16h1 M10 15v2 M16 14v4 M22 15v2 M28 13v6 M34 12v8 M40 13v6 M46 10v12 M52 8v16 M58 10v12 M64 5v22 M70 2v28 M76 8v16',
  filterSweep: 'M3 26H16C48 26 37 6 68 6H81 M64 11L69 6L64 1',
  drumFill: 'M4 26V9 M10 26V21 M22 26V14 M28 26V20 M40 26V8 M52 26V14 M64 26V9 M76 26V3',
};

export function TransitionDialog(props: { clips: Clip[]; close: () => void }) {
  // The host validates this snapshot again before printing the selection.
  const { clipIds, title, start, end, revision, invalid, samples, suggested } = untrack(() => {
    const clips = props.clips;
    const clipIds = clips.map(c => c.id);
    const title = clips.map(c => srcOf(c)?.name).join(' + ');
    const start = Math.min(...clips.map(c => c.start));
    const end = Math.max(...clips.map(c => c.start + c.len));
    const { secondsAt } = tempoClock(S.project.tempoPoints, S.project.bpm);
    const revision = projectRevision();
    const invalid = end - start < 1 - 1e-6 || secondsAt(end) - secondsAt(start) > 120 || clips.some(c => c.muted);
    const p = S.project, channels = p.channels ?? [];
    const solo = channelSoloActive(channels, p.tracks);
    const patterns = new Set(clips.filter(c => c.kind === 'pat').map(c => c.ref));
    const used = new Set(p.patterns.filter(pt => patterns.has(pt.id)).flatMap(pt => pt.notes.filter(n => !n.muted).map(n => n.ch)));
    const samples = channels.flatMap(ch => {
      if (ch.kind !== 'sample' || ch.mute || ch.frozen || ch.midiOut || (solo && !ch.solo)) return [];
      const file = p.sources.find(s => s.id === ch.source);
      if (!file) return [];
      const name = ch.name + ' ' + file.name;
      const rank = /snare|werbel|caja|caisse claire/i.test(name) ? 2 : /clap|klask/i.test(name) ? 1 : 0;
      return [{ id: ch.id, label: ch.name === file.name ? ch.name : ch.name + ' · ' + file.name,
        score: rank && (used.has(ch.id) ? rank + 2 : rank) }];
    }).sort((a,b) => b.score - a.score);
    const suggested = samples.find(s => s.score)?.id;
    return { clipIds, title, start, end, revision, invalid, samples, suggested };
  });
  const lengths = [1, 2, 4, 8];
  const fits = (n: number) => end - start >= n - 1e-6;
  const [kind, setKind] = createSignal<TransitionKind>('tapeStop');
  const [beats, setBeats] = createSignal(fits(2) ? 2 : 1);
  const [amount, setAmount] = createSignal(85);
  const [fill, setFill] = createSignal<TransitionKind>(suggested ? 'snareRoll' : 'drumFill');
  const [rollChannel, setRollChannel] = createSignal(suggested);
  const roll = () => kind() === 'drumFill' && fill() === 'snareRoll';
  const { busy, error, silence, close, Actions } = createAudition(props.close, () => !invalid && (!roll() || rollChannel() != null), mode =>
    be().smartTransition({ clipIds, revision, rollChannel: roll() ? rollChannel() : undefined, kind: kind() === 'drumFill' ? fill() : kind(), beats: beats(), amount: amount() / 100, mode }));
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
        <div class="tr-kit">
          <div class="tr-fill seg"><For each={['snareRoll', 'drumFill'] as const}>{k =>
            <button class={fill() === k ? 'on' : ''} disabled={busy() || (k === 'snareRoll' && !samples.length)}
              aria-pressed={fill() === k ? 'true' : 'false'}
              onClick={() => { silence(); setFill(k); }}>{k === 'drumFill' ? 'Factory Toms' : transitionNames[k]}</button>}
          </For></div>
          <Show when={roll()}>
            <select aria-label={t('b.var.to')} value={rollChannel() ?? ''} disabled={busy()}
              onChange={e => { silence(); setRollChannel(Number(e.currentTarget.value)); }}>
              <option value="" disabled>{t('b.var.to')}…</option>
              <For each={samples}>{s => <option value={s.id}>{s.label}</option>}</For>
            </select>
          </Show>
        </div>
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
