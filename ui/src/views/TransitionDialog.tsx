import './TransitionDialog.css';
import { For, Show, untrack } from 'solid-js';
import { be, transitionNames, type TransitionArgs, type TransitionKind } from '../api/backend';
import type { Clip } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal, onCleanup } from '../lib/reactive';
import { tempoClock } from '../lib/tempoLane';
import { stop } from '../state/actions';
import { enqueue, projectRevision, resync } from '../state/edit';
import { S, srcOf } from '../state/store';
import { setU, U } from '../state/ui';
import { modal } from '../ui/modal';

const art: Record<TransitionKind, string> = {
  tapeStop: 'M3 5 C42 5 54 6 62 14 S70 27 81 27',
  stutter: 'M3 25V6H12V25 M17 25V6H26V25 M31 25V6H40V25 M45 25V7H49V25 M54 25V9H58V25 M63 25V12H67V25 M72 25V16H76V25',
  reverseReverb: 'M4 16h1 M10 15v2 M16 14v4 M22 15v2 M28 13v6 M34 12v8 M40 13v6 M46 10v12 M52 8v16 M58 10v12 M64 5v22 M70 2v28 M76 8v16',
  filterSweep: 'M3 26H16C48 26 37 6 68 6H81 M64 11L69 6L64 1',
  drumFill: 'M4 26V9 M10 26V21 M22 26V14 M28 26V20 M40 26V8 M52 26V14 M64 26V9 M76 26V3',
};
type Mode = TransitionArgs['mode'];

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
  const [busy, setBusy] = createSignal(false);
  const [playing, setPlaying] = createSignal<Mode | null>(null);
  const [error, setError] = createSignal('');
  let timer: ReturnType<typeof setTimeout>;
  let disposed = false;
  let cancelled = false;
  let submitted = false;
  function silence() {
    clearTimeout(timer);
    if (playing()) void be().previewStop().catch(() => {});
    setPlaying(null);
  }
  onCleanup(() => {
    disposed = true;
    clearTimeout(timer);
    if (playing()) void be().previewStop().catch(() => {});
  });
  function close() {
    if (busy()) {
      cancelled = true;
      if (submitted) void be().exportCancel().catch(e => setError(String(e)));
      return;
    }
    silence();
    props.close();
  }
  async function run(mode: Mode) {
    if (busy() || invalid) return;
    const same = playing() === mode;
    silence();
    if (same) return;
    setError('');
    cancelled = false;
    setBusy(true);
    try {
      if ((U.playing || U.patPlaying) && !await stop()) return;
      const args = { clipIds, revision, kind: kind(), beats: beats(), amount: amount() / 100, mode };
      const r = await enqueue(async () => {
        if (cancelled || disposed) return { cancelled: true } as const;
        submitted = true;
        return be().smartTransition(args);
      });
      submitted = false;
      if ('cancelled' in r) return;
      if ('seconds' in r) {
        if (disposed || cancelled) { await be().previewStop(); return; }
        setPlaying(mode);
        timer = setTimeout(() => setPlaying(null), r.seconds * 1000);
      } else {
        await resync();
        setU({ sel: [r.clipId], cur: { kind: 'audio', ref: r.sourceId, clipId: null } });
        props.close();
      }
    } catch (e) { setError(String(e)); }
    finally { submitted = false; if (!disposed) setBusy(false); }
  }
  return <div class="overlay" onClick={e => { if (e.target === e.currentTarget) close(); }}>
    <div class="dialog transition-dlg" role="dialog" aria-modal="true" aria-label="Smart Transitions"
      ref={el => { modal(el, { close }, document.activeElement as HTMLElement); }}>
      <div class="hd"><strong>Smart Transitions</strong><span title={title}>{title}</span>
        <button aria-label={t('b.cw.close')} onClick={close}>×</button></div>
      <div class="tr-options">
        <For each={Object.keys(art) as TransitionKind[]}>{k =>
          <button aria-pressed={kind() === k ? 'true' : 'false'} disabled={busy()} onClick={() => { silence(); setKind(k); }}>
            <svg viewBox="0 0 84 32" aria-hidden="true"><path d={art[k]} /></svg>{transitionNames[k]}
          </button>}
        </For>
      </div>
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
      <div class="tr-actions">
        <For each={['original', 'preview'] as const}>{mode =>
          <button class="smallbtn" disabled={busy() || invalid} aria-pressed={playing() === mode ? 'true' : 'false'} onClick={() => void run(mode)}>
            <svg width="10" height="10" viewBox="0 0 10 10" fill="currentColor" aria-hidden="true">
              <path d={playing() === mode ? 'M1 1h8v8H1Z' : 'M2 0L10 5L2 10Z'} />
            </svg>
            {playing() === mode ? t('d.clean.stop') : t(mode === 'original' ? 'd.clean.original' : 'b.pe.preview')}
          </button>}
        </For>
        <button class="smallbtn" onClick={close}>{t('d.clean.cancel')}</button>
        <button class="smallbtn primary" disabled={busy() || invalid} onClick={() => void run('apply')}>
          {busy() ? t('d.smp.rendering') : t('d.clean.apply')}
        </button>
      </div>
    </div>
  </div>;
}
