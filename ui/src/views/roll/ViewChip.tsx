// The editor's view as one dropdown: the same notes on the piano roll grid, as a score or as a tab.
import { For, Show } from 'solid-js';
import { t, type TranslationKey } from '../../lib/i18n';
import { createSignal, effect, onCleanup } from '../../lib/reactive';
import { DropdownArrow, Icon } from '../../ui/icons';
import { PanelIcon } from '../../ui/PanelIcon';

export type RollView = 'roll' | 'score' | 'full' | 'song' | 'tab';
const VIEWS: readonly { id: RollView; name: TranslationKey; tip: TranslationKey; icon?: string }[] = [
  { id: 'roll', name: 'b.pr.toRoll', tip: 'b.pr.toRollTip' },
  { id: 'score', name: 'b.pr.toScore', tip: 'b.pr.toScoreTip', icon: 'M5.5 17a2 2 0 1 0 4 0 2 2 0 0 0-4 0z M15.5 14a2 2 0 1 0 4 0 2 2 0 0 0-4 0z M9.5 17V6.5L19.5 4v10' },
  { id: 'full', name: 'b.pr.toFull', tip: 'b.pr.toFullTip', icon: 'M4 5v14 M4 5h17 M4 9h17 M4 15h17 M4 19h17' },
  { id: 'song', name: 'b.pr.toSong', tip: 'b.pr.toSongTip', icon: 'M4 4v7 M4 4h17 M4 11h17 M4 7.5h17 M4 15h7v5H4z M14 15h7v5h-7z' },
  { id: 'tab', name: 'b.pr.toTab', tip: 'b.pr.toTabTip', icon: 'M3 5h18 M3 12h5 M16 12h5 M3 19h18 M10 9.5l2.5-1.5v8' },
];
const Pic = (props: { icon?: string }) => <Show when={props.icon} fallback={<PanelIcon name="roll" size={15} />}>{d => <Icon d={d()} size={14} />}</Show>;

export function ViewChip(props: { view: RollView; onChange: (v: RollView, el: HTMLElement) => void }) {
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
  const now = () => VIEWS.find(v => v.id === props.view)!;
  const pick = (v: RollView) => { setOpen(false); chip.focus({ preventScroll: true }); if (v !== props.view) props.onChange(v, chip); };
  const key = (e: KeyboardEvent) => {
    if (!open()) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); setOpen(false); chip.focus({ preventScroll: true }); return; }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault(); e.stopPropagation();
    const btns = Array.from(root.querySelectorAll<HTMLButtonElement>('.scalepop button')), i = btns.indexOf(root.ownerDocument.activeElement as HTMLButtonElement);
    btns[(i + (e.key === 'ArrowDown' ? 1 : btns.length - 1)) % btns.length]?.focus();
  };
  return (
    <div class="toolmenu scalemode viewchip" ref={root} onKeyDown={key}>
      <button ref={chip} class={['chip', { on: open() }]} data-testid="roll-view" title={t('b.pr.modeLabel')} aria-label={t('b.pr.modeLabel') + ': ' + t(now().name)}
        aria-haspopup="true" aria-expanded={open() ? 'true' : 'false'} onClick={() => setOpen(v => !v)}>
        <Pic icon={now().icon} /><span>{t(now().name)}</span><DropdownArrow />
      </button>
      <Show when={open()}>
        <div class="scalepop" role="radiogroup" aria-label={t('b.pr.modeLabel')}>
          <For each={VIEWS}>{v => (
            <button role="radio" aria-checked={props.view === v.id ? 'true' : 'false'} class={{ on: props.view === v.id }} data-view={v.id} onClick={() => pick(v.id)}
              onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); pick(v.id); } }}>
              <Pic icon={v.icon} />
              <span class="smtext"><b>{t(v.name)}</b><small>{t(v.tip)}</small></span>
            </button>
          )}</For>
        </div>
      </Show>
    </div>
  );
}
