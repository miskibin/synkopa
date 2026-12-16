// The undo history browser (Edit menu): every named step of this project — the past oldest
// first, a "Now" divider for the current position, the redo tail dimmed after it. One row,
// one click, one jump: `timeTravelTo` hops the engine's snapshots in a single command, so a
// jump back turns the skipped steps into redo entries exactly like pressing Ctrl+Z would —
// minus the round-trips — and a new edit still drops the tail. Labels only: the listing
// never carries the snapshot projects (engine.rs `undo_history`).
import { For, Show } from 'solid-js';
import { createSignal, effect } from '../lib/reactive';
import type { UndoHistoryDto } from '../api/types';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { S } from '../state/store';
import { say, setU, U } from '../state/ui';
import { timeTravelTo } from '../state/actions';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

export function UndoHistoryDialog() {
  const [hist, setHist] = createSignal<UndoHistoryDto | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  let dlg: HTMLDivElement | undefined;
  const close = () => setU('undoHistoryOpen', false);
  const count = () => (hist() ? hist()!.undo.length + hist()!.redo.length : 0);
  // the read is labels-only and cheap: refresh when the dialog opens and whenever the
  // project moves under it (a jump, an edit that landed while it is up), so the rows and
  // the Now divider can never disagree with the engine
  effect(() => {
    const open = U.undoHistoryOpen;
    const rev = S.revision;
    if (open) void be().undoHistory().then(h => { setHist(h); setErr(null); }).catch(e => setErr(String(e)));
    return rev;
  });
  const jump = (index: number, label: string | null) => {
    void timeTravelTo(index)
      .then(() => say(t('d.hist.jumpDone', { what: label ?? t('d.hist.unnamed') })))
      .catch(e => {
        // the listing moved between the read and the click (an edit landed mid-race)
        say(String(e));
        if (dlg && !dlg.contains(document.activeElement)) dlg.focus();
      });
    // a jump replaces every row; if the focused row went with them, stay in the dialog
    if (dlg && !dlg.contains(document.activeElement)) dlg.focus();
  };
  const row = (s: { index: number; label: string | null }, future: boolean) => (
    <button class={['hist-row', { future }]} data-hist-row={future ? 'redo' : 'undo'}
      title={future ? t('d.hist.jumpFwd') : t('d.hist.jumpBack')}
      onClick={() => jump(s.index, s.label)}>
      <span class="hist-name">{s.label ?? t('d.hist.unnamed')}</span>
    </button>
  );
  return (
    <Show when={U.undoHistoryOpen}>
      <DialogBoundary name={t('d.hist.title')} close={close}>
        <div class="overlay" onPointerDown={close}>
          <div class="dialog histdlg" role="dialog" aria-labelledby="hist-title" tabindex={-1}
            ref={el => { dlg = el; modal(el, { close }); }} onPointerDown={e => e.stopPropagation()} data-undo-history-dialog>
            <div class="stems-hd">
              <div class="stems-hd-txt">
                <span id="hist-title" class="stems-title">{t('d.hist.title')}</span>
                <span class="stems-sub">{t('d.hist.sub')}</span>
              </div>
              <button class="stems-x" onClick={close} title={t('d.hist.close')} aria-label={t('d.hist.close')}>×</button>
            </div>
            <div class="mt-scroll hist-scroll">
              <Show when={err()} fallback={
                <Show when={hist() && count() > 0} fallback={
                  <div class="hist-empty" data-hist-empty>{t('d.hist.empty')}</div>
                }>
                  <div class="hist-list" data-hist-list>
                    <For each={hist()!.undo}>{s => row(s, false)}</For>
                    <div class="hist-now" data-hist-now>{t('d.hist.now')}</div>
                    <For each={hist()!.redo}>{s => row(s, true)}</For>
                  </div>
                </Show>
              }>
                <div class="hist-empty" role="alert">{t('d.hist.failed', { error: err()! })}</div>
              </Show>
            </div>
            <div class="mm-foot">
              <span class="mm-count" title={t('d.hist.countTip')}>{count()}</span>
              <button class="mm-done" onClick={close}>{t('d.hist.done')}</button>
            </div>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
