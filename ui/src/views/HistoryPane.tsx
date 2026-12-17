// The undo history panel (Edit → Undo history, the toolbar's clock): the session's named steps
// as a timeline rail, newest first — solid dots for what Ctrl+Z can walk back, the glowing blue
// NOW dot for where the project stands, hollow dots for the redo tail. A click jumps to that
// state in one command (`timeTravelTo`); the skipped steps become redo entries, exactly like
// repeated undo would make them. The listing is labels only and re-read on every revision while
// the panel is shown, so the rail cannot disagree with the engine; a click hands the row's index
// and its step id to the jump, and a refused jump (the row went stale) re-reads the rail. It
// docks like the other panels (its title bar drags onto the dock guides, right-clicks to its
// dock menu) and detaches into a window of its own; it has no floating form inside the main window.
import { For, Show } from 'solid-js';
import { createSignal, effect } from '../lib/reactive';
import type { UndoHistoryDto, UndoHistoryStep } from '../api/types';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { S } from '../state/store';
import { say, setU, U } from '../state/ui';
import { timeTravelTo } from '../state/actions';
import { openDockMenu, paneDock, paneHeadDown } from '../state/docking';
import { PanelBoundary } from '../ui/PanelBoundary';
import { WinControls } from './PanelFrame';
import { Glyph } from '../ui/Glyph';
import { stepGlyph } from '../ui/menuIcons';

/** The rail's node for a step: the mark of what it did, or a plain dot when its name says nothing recognisable. */
function Node(p: { label: string | null }) {
  const gl = stepGlyph(p.label);
  return <span class="node">{gl ? <Glyph g={gl} size={11} /> : <span class="dot" />}</span>;
}

export function HistoryDockPane() {
  const [hist, setHist] = createSignal<UndoHistoryDto | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  // reads can overlap (the panel reopening while one is in flight, revisions landing back to
  // back) and Tauri does not order concurrent replies: each read carries a sequence number and
  // only the latest may install its listing
  let historySeq = 0;
  const count = () => (hist() ? hist()!.undo.length + hist()!.redo.length : 0);
  // the read is labels-only and cheap: refresh when the panel is shown and whenever the project
  // moves under it (a jump, an edit that landed while it is up)
  const read = () => {
    const seq = ++historySeq;
    void be().undoHistory()
      .then(h => { if (seq === historySeq) { setHist(h); setErr(null); } })
      .catch(e => { if (seq === historySeq) setErr(String(e)); });
  };
  effect(() => {
    const open = U.historyOpen;
    const rev = S.revision;
    if (open) read();
    return rev;
  });
  // a past row is named for the step it takes back (it lands just before that step, like
  // Ctrl+Z on it), a redo row for the last step it replays
  const jump = (index: number, id: number, label: string | null, kind: 'past' | 'fut') => {
    void timeTravelTo(index, id)
      .then(() => say(t(kind === 'past' ? 'd.hist.backDone' : 'd.hist.fwdDone', { what: label ?? t('d.hist.unnamed') })))
      .catch(e => {
        // the listing moved between the read and the click (an edit landed mid-race, a stale
        // row at the undo limit): the engine refused it — re-read so the rail shows the truth
        say(/moved since it was listed/.test(String(e)) ? t('d.hist.stale') : t('d.hist.jumpFailed', { error: String(e) }));
        read();
      });
  };
  const row = (s: UndoHistoryStep, kind: 'past' | 'fut') => (
    <button class={['hist-row', kind]} data-hist-row={kind}
      title={kind === 'fut' ? t('d.hist.jumpFwd') : t('d.hist.jumpBack')}
      onClick={() => jump(s.index, s.id, s.label, kind)}>
      <Node label={s.label} />
      <span class="hist-name">{s.label ?? t('d.hist.unnamed')}</span>
    </button>
  );
  return (
    <div class="win patwin docked histdock" data-undo-history-pane>
      <div class="winhd" onPointerDown={e => paneHeadDown(e, 'history')} onContextMenu={e => openDockMenu(e, 'history')}>
        <span class="wintitle">{t('d.hist.title')}</span>
        <div style={{ flex: 1 }} />
        <WinControls dock={paneDock('history')} close={{ tip: t('b.dk.closeHistory'), act: () => setU('historyOpen', false) }} />
      </div>
      <PanelBoundary name={t('d.hist.title')}>
        <div class="histbody">
          <div class="hist-scroll">
            <Show when={err()} fallback={
              <Show when={hist() && count() > 0} fallback={
                <div class="hist-empty" data-hist-empty>{t('d.hist.empty')}</div>
              }>
                  <div class="hist-list" data-hist-list>
                    {/* newest first, one line through time: the redo tail (farthest on top), the NOW,
                        then the past from the step Ctrl+Z takes back down to the oldest */}
                    <For each={[...hist()!.redo].reverse()}>{s => row(s, 'fut')}</For>
                    <div class="hist-row nowrow" data-hist-now><span class="node"><span class="dot now" /></span><span class="hist-now">{t('d.hist.now')}</span></div>
                    <For each={[...hist()!.undo].reverse()}>{s => row(s, 'past')}</For>
                  </div>
              </Show>
            }>
              <div class="hist-empty" role="alert">{t('d.hist.failed', { error: err()! })}</div>
            </Show>
          </div>
          <div class="hist-foot">
            <span title={t('d.hist.countTip')}>{count()}</span>
            <span class="sp" />
            <span>{t('d.hist.clickJump')}</span>
          </div>
        </div>
      </PanelBoundary>
    </div>
  );
}
