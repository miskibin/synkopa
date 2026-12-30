import { For } from 'solid-js';
import { be, type TransitionArgs, type VariationReply, type VariationPlan } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onCleanup } from '../lib/reactive';
import { stop } from '../state/actions';
import { enqueue, resync } from '../state/edit';
import { S } from '../state/store';
import { setU, U, revealInPlaylist } from '../state/ui';

type Mode = TransitionArgs['mode'];
type Result = Awaited<ReturnType<ReturnType<typeof be>['smartTransition']>> | Exclude<VariationReply, VariationPlan>;

/** One audition bus and queue contract for both Playlist tools. */
export function createAudition(onClose: () => void, ready: () => boolean, submit: (mode: Mode) => Promise<Result>) {
  const [busy, setBusy] = createSignal(false);
  const [playing, setPlaying] = createSignal<Mode | null>(null);
  const [error, setError] = createSignal('');
  /** When the running audition started and how long it plays, for a playhead. */
  let started = 0, length = 0;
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
    onClose();
  }
  async function run(mode: Mode) {
    if (busy() || !ready()) return;
    const same = playing() === mode;
    silence();
    if (same) return;
    setError('');
    cancelled = false;
    setBusy(true);
    try {
      if ((U.playing || U.patPlaying) && !await stop()) return;

      const r = await enqueue(async () => {
        if (cancelled || disposed) return { cancelled: true } as const;
        submitted = true;
        return submit(mode);
      });
      submitted = false;
      if ('cancelled' in r) return;
      if ('seconds' in r) {
        if (disposed || cancelled) { await be().previewStop(); return; }
        started = performance.now();
        length = r.seconds;
        setPlaying(mode);
        timer = setTimeout(() => setPlaying(null), r.seconds * 1000);
      } else {
        await resync();
        if ('patternId' in r) {
          setU({ sel: [r.clipId], cur: { kind: 'pat', ref: r.patternId, clipId: r.clipId }, pat: r.patternId, selCh: r.channelId, chSel: [] });
        } else {
          setU({ sel: [r.clipId], cur: { kind: 'audio', ref: r.sourceId, clipId: null } });
        }
        const printed = S.project.clips.find(c => c.id === r.clipId);
        if (printed) revealInPlaylist(printed.track, printed.start);
        onClose();
      }
    } catch (e) { setError(String(e)); }
    finally { submitted = false; if (!disposed) setBusy(false); }
  }
  const Actions = () => (
      <div class="tr-actions">
        <For each={['original', 'preview'] as const}>{mode =>
          <button class={['smallbtn', { playing: playing() === mode }]} disabled={busy() || !ready()} aria-pressed={playing() === mode ? 'true' : 'false'} onClick={() => void run(mode)}>
            <svg width="10" height="10" viewBox="0 0 10 10" fill="currentColor" aria-hidden="true">
              <path d={playing() === mode ? 'M1 1h8v8H1Z' : 'M2 0L10 5L2 10Z'} />
            </svg>
            {playing() === mode ? t('d.clean.stop') : t(mode === 'original' ? 'd.clean.original' : 'b.pe.preview')}
          </button>}
        </For>
        <button class="smallbtn" onClick={close}>{t('d.clean.cancel')}</button>
        <button class="smallbtn primary" disabled={busy() || !ready()} onClick={() => void run('apply')}>
          {busy() ? t('d.smp.rendering') : t('d.clean.apply')}
        </button>
      </div>
  );
  /** Seconds into the running audition, or null. */
  const position = () => (playing() ? Math.min(length, (performance.now() - started) / 1000) : null);
  return { busy, playing, position, silence, close, error, Actions };
}
