import './TransitionDialog.css';
import { For, Show, untrack } from 'solid-js';
import { be, fillNames, transitionNames, type FillStyle } from '../api/backend';
import type { Clip } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal } from '../lib/reactive';
import { tempoClock } from '../lib/tempoLane';
import { createAudition } from './SmartAudition';
import { projectRevision } from '../state/edit';
import { S, srcOf } from '../state/store';
import { channelSoloActive, trackAudible } from '../lib/audibility';
import { ChannelIcon } from '../ui/ChannelIcon';
import { Glyph } from '../ui/Glyph';
import { Knob } from '../ui/Knob';
import { modal } from '../ui/modal';
import { ENDINGS, FILL_GLYPH, type Ending } from '../ui/transitionArt';
import { TransitionStage } from './TransitionStage';

/** Length an ending sounds natural at, until the user picks one. */
const natural: Record<Ending, number> = {
  tapeStop: 2, spinback: 2, stutter: 2, gate: 2, echoOut: 4, washOut: 4, reverseReverb: 4, filterSweep: 4,
  riser: 4, cymbalSwell: 4, dropOut: 4, drumFill: 2,
};
const fills = ['snareRoll', ...Object.keys(fillNames)] as ('snareRoll' | FillStyle)[];

export function TransitionDialog(props: { clips: Clip[]; close: () => void }) {
  // The host validates this snapshot again before printing the selection.
  const { clipIds, title, start, end, revision, invalid, samples, suggested, clock } = untrack(() => {
    const clips = props.clips;
    const clipIds = clips.map(c => c.id);
    const title = clips.map(c => srcOf(c)?.name).join(' + ');
    const start = Math.min(...clips.map(c => c.start));
    const end = Math.max(...clips.map(c => c.start + c.len));
    const clock = tempoClock(S.project.tempoPoints, S.project.bpm), { secondsAt } = clock;
    const revision = projectRevision();
    const invalid = end - start < 1 - 1e-6 || secondsAt(end) - secondsAt(start) > 120 || clips.some(c => c.muted || !trackAudible(S.project.tracks, c.track));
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
    return { clipIds, title, start, end, revision, invalid, samples, suggested, clock };
  });
  const lengths = [1, 2, 4, 8];
  const fits = (n: number) => end - start >= n - 1e-6;
  const [kind, setKind] = createSignal<Ending>('tapeStop');
  const [picked, setPicked] = createSignal<number | null>(null);
  const beats = () => picked() ?? Math.max(1, ...lengths.filter(n => n <= natural[kind()] && fits(n)));
  const [amount, setAmount] = createSignal(85);
  const [fill, setFill] = createSignal<'snareRoll' | FillStyle>('toms');
  const [rollChannel, setRollChannel] = createSignal(suggested);
  const channel = () => S.project.channels?.find(c => c.id === rollChannel());
  const roll = () => kind() === 'drumFill' && fill() === 'snareRoll';
  const style = () => { const f = fill(); return kind() === 'drumFill' && f !== 'snareRoll' ? f : undefined; };
  const { busy, playing, position, error, silence, close, Actions } = createAudition(props.close, () => !invalid && (!roll() || rollChannel() != null), mode =>
    be().smartTransition({ clipIds, revision, rollChannel: roll() ? rollChannel() : undefined, style: style(), kind: roll() ? 'snareRoll' : kind(), beats: beats(), amount: amount() / 100, mode }));
  // The audition starts up to two beats before the window (the engine's lead-in).
  const playhead = () => {
    const s = position();
    return s == null ? null : clock.beatAt(clock.secondsAt(Math.max(start, end - beats() - 2)) + s);
  };
  const setLevel = (v: number) => { silence(); setAmount(Math.max(1, Math.round(v * 100))); };
  const nudge = (e: KeyboardEvent) => {
    const step = { ArrowUp: 0.01, ArrowRight: 0.01, ArrowDown: -0.01, ArrowLeft: -0.01, PageUp: 0.1, PageDown: -0.1 }[e.key];
    if (step == null || busy()) return;
    e.preventDefault();
    setLevel(Math.min(1, amount() / 100 + step));
  };
  return <div class="overlay" onClick={e => { if (e.target === e.currentTarget) close(); }}>
    <div class="dialog transition-dlg endings-dlg" role="dialog" aria-modal="true" aria-label="Smart Transitions" style={{ '--tr-c': ENDINGS[kind()].color }}
      ref={el => { modal(el, { close }, document.activeElement as HTMLElement); }}>
      <div class="hd"><strong>Smart Transitions</strong><span title={title}>{title}</span>
        <button aria-label={t('b.cw.close')} onClick={close}>×</button></div>
      <TransitionStage clips={untrack(() => props.clips)} end={end} kind={kind()} beats={beats()} lengths={lengths.filter(fits)}
        busy={busy()} playhead={() => (playing() ? playhead() : null)} onBeats={n => { silence(); setPicked(n); }} />
      <div class="tr-grid">
        <For each={Object.keys(ENDINGS) as Ending[]}>{k =>
          <button aria-pressed={kind() === k ? 'true' : 'false'} disabled={busy()} onClick={() => { silence(); setKind(k); }}>
            <span class="fxart" innerHTML={ENDINGS[k].svg} />{transitionNames[k]}
          </button>}
        </For>
      </div>
      <div class="tr-panel">
        <div class="tr-about">
          <p>{t(`b.tr.${kind()}`)}</p>
          <Show when={kind() === 'drumFill'}>
            <div class="tr-players">
              <For each={fills}>{k =>
              <button disabled={busy() || (k === 'snareRoll' && !samples.length)} aria-pressed={fill() === k ? 'true' : 'false'}
                onClick={() => { silence(); setFill(k); }}><Glyph g={FILL_GLYPH[k]} size={13} />{k === 'snareRoll' ? transitionNames[k] : fillNames[k]}</button>}
              </For>
              <Show when={roll()}><div class="tr-channel" style={{ '--ch-c': channel()?.color }}>
                <Show when={channel()}>{c => <ChannelIcon c={c()} size={15} />}</Show>
                <select aria-label={t('b.var.to')} value={rollChannel() ?? ''} disabled={busy()}
                  onChange={e => { silence(); setRollChannel(Number(e.currentTarget.value)); }}>
                  <option value="" disabled>{t('b.var.to')}…</option>
                  <For each={samples}>{s => <option value={s.id}>{s.label}</option>}</For>
                </select>
              </div></Show>
            </div>
          </Show>
        </div>
        <div class="tr-length"><div class="seg"><For each={lengths}>{n =>
          <button class={beats() === n ? 'on' : ''} disabled={busy() || !fits(n)} aria-pressed={beats() === n ? 'true' : 'false'}
            onClick={() => { silence(); setPicked(n); }}>{n}</button>}
        </For></div><span>{t('d.sl.beatsMode')}</span></div>
        <div class="tr-amount" role="slider" tabindex="0" aria-label={t('b.fn.amount')} aria-valuemin="1" aria-valuemax="100"
          aria-valuenow={amount()} aria-valuetext={amount() + '%'} aria-disabled={busy() ? 'true' : 'false'} onKeyDown={nudge}>
          <Knob t={() => amount() / 100} text={() => amount() + '%'} label={t('b.fn.amount')} key="transition-amount" color="var(--tr-c)"
            onStart={() => {}} onEnd={() => {}} onChange={v => { if (!busy()) setLevel(v); }} onWheel={v => { if (!busy()) setLevel(v); }}
            onReset={() => { if (!busy()) setLevel(0.85); }} />
        </div>
      </div>
      <Show when={invalid || error()}><p role="alert">{invalid ? t('b.tr.invalid') : error()}</p></Show>
      <Actions />
      <p class="tr-note">{t('b.tr.info')}</p>
    </div>
  </div>;
}
