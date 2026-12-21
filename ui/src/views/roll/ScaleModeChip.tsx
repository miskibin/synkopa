// The Piano Roll's scale mode (issue #736): one chip beside the song-key button that shows the
// mode in force and opens a short list of the three. Off the key (no song key) it stays visible
// but disabled, and its tooltip says why. Arrow keys move in the open list, Enter picks,
// Escape closes.
import { For, Show } from 'solid-js';
import { createSignal, effect, onCleanup } from '../../lib/reactive';
import { t, type TranslationKey } from '../../lib/i18n';
import { SCALE_MODES, type ScaleMode } from '../../lib/scaleLock';
import { Icon } from '../../ui/icons';

export const SCALE_MODE_ICON: Record<ScaleMode, string> = {
  highlight: 'M3 6h18M3 18h18M3 12h18',
  lock: 'M7 11V8a5 5 0 0 1 10 0v3M5 11h14v10H5z',
  fold: 'M3 4h18M3 20h18M8 8l4 3 4-3M8 16l4-3 4 3',
};
const NAME: Record<ScaleMode, TranslationKey> = { highlight: 'b.pr.scale.highlight', lock: 'b.pr.scale.lock', fold: 'b.pr.scale.fold' };
const SHORT: Record<ScaleMode, TranslationKey> = { highlight: 'b.pr.scale.highlightShort', lock: 'b.pr.scale.lockShort', fold: 'b.pr.scale.foldShort' };
const TIP: Record<ScaleMode, TranslationKey> = { highlight: 'b.pr.scale.highlightTip', lock: 'b.pr.scale.lockTip', fold: 'b.pr.scale.foldTip' };

export function ScaleModeChip(props: {
  mode: ScaleMode;
  /** The song key's name ("E minor"); null while the project has none. */
  keyName: string | null;
  onChange: (m: ScaleMode, el: HTMLElement) => void;
}) {
  const [open, setOpen] = createSignal(false);
  let root!: HTMLDivElement, chip!: HTMLButtonElement;
  effect(() => {
    if (!open()) return;
    // the roll may sit in a detached window: listen where it lives
    const doc = root.ownerDocument;
    const away = (e: PointerEvent) => { if (!root.contains(e.target as Node)) setOpen(false); };
    doc.addEventListener('pointerdown', away, true);
    queueMicrotask(() => root.querySelector<HTMLElement>('.scalepop [aria-checked="true"]')?.focus({ preventScroll: true }));
    onCleanup(() => doc.removeEventListener('pointerdown', away, true));
  });
  const off = () => props.keyName == null;
  const pick = (m: ScaleMode) => { setOpen(false); chip.focus({ preventScroll: true }); if (m !== props.mode) props.onChange(m, chip); };
  const key = (e: KeyboardEvent) => {
    if (!open()) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); setOpen(false); chip.focus({ preventScroll: true }); return; }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault(); e.stopPropagation();
    const btns = Array.from(root.querySelectorAll<HTMLButtonElement>('.scalepop button'));
    const i = btns.indexOf(root.ownerDocument.activeElement as HTMLButtonElement);
    btns[(i + (e.key === 'ArrowDown' ? 1 : btns.length - 1)) % btns.length]?.focus();
  };
  const tip = () => off() ? t('b.pr.scale.noKey') : t('b.pr.scale.tip', { mode: t(NAME[props.mode]), key: props.keyName ?? '' });
  return (
    <div class="toolmenu scalemode" ref={root} onKeyDown={key}>
      <button ref={chip} class={['chip', { on: open() || (!off() && props.mode !== 'highlight') }]} data-testid="roll-scale-mode"
        title={tip()} disabled={off()} aria-haspopup="true" aria-expanded={open() ? 'true' : 'false'}
        aria-label={t('b.pr.scale.label') + ': ' + t(NAME[off() ? 'highlight' : props.mode])} onClick={() => setOpen(v => !v)}>
        <Icon d={SCALE_MODE_ICON[off() ? 'highlight' : props.mode]} size={14} sw={1.8} />
        <span>{t(SHORT[off() ? 'highlight' : props.mode])}</span>
        <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true"><path d="M1 2.5l3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
      </button>
      <Show when={open()}>
        <div class="scalepop" role="radiogroup" aria-label={t('b.pr.scale.label')}>
          <For each={SCALE_MODES}>{m => (
            <button role="radio" aria-checked={props.mode === m ? 'true' : 'false'} class={{ on: props.mode === m }} data-mode={m}
              onClick={() => pick(m)} onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); pick(m); } }}>
              <Icon d={SCALE_MODE_ICON[m]} size={14} sw={1.8} />
              <span class="smtext"><b>{t(NAME[m])}</b><small>{t(TIP[m], { key: props.keyName ?? '' })}</small></span>
            </button>
          )}</For>
        </div>
      </Show>
    </div>
  );
}
