import { Glyph } from './Glyph';
// Every <select> in the app opens this list instead of the OS one: the native popup is a white
// Windows list box that ignores the theme (and WebKitGTK's is worse). The <select> itself stays —
// its value, change event, focus, disabled state and arrow-key stepping are unchanged — only its
// popup is replaced, so every select (and every new one) gets it without a wrapper component.
import type { MenuItem } from '../state/ui';
import { For, Show } from 'solid-js';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { CHECK_GLYPH } from './menuIcons';
import { step, typeAhead, type Opt, type Row } from '../lib/selectList';
import { PopupBoundary } from './PanelBoundary';
import { t } from '../lib/i18n';
import { listenAll, winOf } from './surfaces';
import { OnSurface } from './OnSurface';

interface Open { el: HTMLElement; value: string; choose: (value: string) => void; rows: Row[]; x: number; y: number; w: number; maxH: number; up: boolean }

const [open, setOpen] = createSignal<Open | null>(null);
const [hot, setHotSig] = createSignal(-1);
let listEl: HTMLDivElement | undefined;
/** Highlight a row and keep it in view (keyboard moves past the list's edge). */
function setHot(i: number) {
  setHotSig(i);
  scrollHot();
}
const scrollHot = () => queueMicrotask(() => listEl?.querySelector('.mi.hot')?.scrollIntoView({ block: 'nearest' }));

/** The select's options as rows, optgroup labels included (read live: options are reactive JSX). */
export function selectRows(el: HTMLSelectElement): Row[] {
  const rows: Row[] = [];
  for (const c of Array.from(el.children)) {
    if (c instanceof HTMLOptGroupElement) {
      rows.push({ kind: 'grp', label: c.label });
      for (const o of Array.from(c.children)) if (o instanceof HTMLOptionElement) rows.push(optRow(o, c.disabled));
    } else if (c instanceof HTMLOptionElement) rows.push(optRow(c, false));
  }
  return rows;
}
const optRow = (o: HTMLOptionElement, groupOff: boolean): Opt => ({ kind: 'opt', label: o.label || o.text, value: o.value, badge: o.dataset.badge, disabled: o.disabled || groupOff });

const usable = (el: Element | null): el is HTMLSelectElement =>
  el instanceof HTMLSelectElement && !el.disabled && !el.multiple && el.size <= 1;

function openFor(el: HTMLSelectElement) {
  showList(el, selectRows(el), el.value, value => {
    if (el.value === value) return;
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

/** Button-based parameter choices keep their existing actions and disabled reasons. */
export function openChoice(e: MouseEvent, items: MenuItem[]) {
  const rows: Row[] = [];
  let value = '';
  items.forEach((item, index) => {
    if (item.t === 'title' || item.t === 'sec') rows.push({ kind: 'grp', label: item.label });
    if (item.t !== 'item') return;
    if (item.checked) value = String(index);
    rows.push({ kind: 'opt', label: item.label, title: item.title, disabled: !!item.disabled, value: String(index) });
  });
  showList(e.currentTarget as HTMLElement, rows, value, key => {
    const item = items[Number(key)];
    if (item.t === 'item') item.act();
  });
}

function showList(el: HTMLElement, rows: Row[], value: string, choose: (value: string) => void) {
  if (!rows.some(r => r.kind === 'opt')) return;
  // A chip is one visual control. Anchor the list to its label and value together.
  const r = (el.closest('.chip') ?? el).getBoundingClientRect(), win = winOf(el);
  // Client rectangles include CSS zoom, but fixed CSS offsets are unscaled.
  const zoom = parseFloat(win.document.documentElement.style.getPropertyValue('--ui-zoom')) || 1;
  const vw = win.innerWidth / zoom, vh = win.innerHeight / zoom;
  const below = vh - r.bottom / zoom - 8, above = r.top / zoom - 8;
  // below unless it would need to scroll there and has more room above (native lists do the same)
  const want = rows.length * 27 + 12;
  const up = below < Math.min(want, 240) && above > below;
  el.focus({ preventScroll: true });
  // Leave room for badges when a narrow select sits near the right screen edge.
  const minWidth = rows.some(row => row.kind === 'opt' && row.badge) ? 314 : 128;
  const w = Math.min(Math.max(minWidth, r.width / zoom), vw - 8);
  const x = Math.max(4, Math.min(r.left / zoom, vw - w - 4));
  const y = up ? vh - r.top / zoom + 6 : r.bottom / zoom + 6;
  setOpen({ el, rows, value, choose, x, y, w, maxH: Math.max(120, up ? above : below), up });
  setHot(rows.findIndex(x => x.kind === 'opt' && x.value === value));
}

export function closeSelectPopup(refocus = true) {
  const o = open();
  if (!o) return;
  setOpen(null);
  if (refocus) o.el.focus({ preventScroll: true });
}

function pick(i: number) {
  const o = open(), r = o?.rows[i];
  if (!o || !r || r.kind !== 'opt' || r.disabled) return;
  closeSelectPopup();
  o.choose(r.value);
}

let typed = '', typedAt = 0;
function onKey(e: KeyboardEvent) {
  const o = open();
  if (!o) return;
  const rows = o.rows, h = hot();
  const take = () => { e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation(); };
  switch (e.key) {
    case 'ArrowDown': take(); setHot(step(rows, h, 1)); return;
    case 'ArrowUp': take(); if (e.altKey) closeSelectPopup(); else setHot(step(rows, h, -1)); return;
    case 'PageDown': take(); setHot(step(rows, Math.min(rows.length, h + 10), -1)); return;
    case 'PageUp': take(); setHot(step(rows, Math.max(-1, h - 10), 1)); return;
    case 'Home': take(); setHot(step(rows, -1, 1)); return;
    case 'End': take(); setHot(step(rows, rows.length, -1)); return;
    case 'Enter': case ' ': take(); pick(h); return;
    // Esc closes the list only: the dialog or window behind it stays open
    case 'Escape': take(); closeSelectPopup(); return;
    case 'Tab': closeSelectPopup(); return;
  }
  if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
    take();
    const now = performance.now();
    typed = (now - typedAt > 700 ? '' : typed) + e.key.toLowerCase();
    typedAt = now;
    const j = typeAhead(rows, h, typed);
    if (j >= 0) setHot(j);
    return;
  }
  take(); // nothing else reaches the app's shortcuts while the list is open
}

/** Intercept the native popup of every select (call once at startup). */
export function installSelectPopups() {
  // in every window: the selects of a detached panel's window open this list too
  listenAll('mousedown', e => {
    if (e.button !== 0) return;
    const el = e.target instanceof Element ? e.target.closest('select') : null;
    if (!usable(el)) return;
    e.preventDefault(); // no native popup (Chromium / WebView2 / WebKit open it on mousedown)
    if (open()?.el === el) closeSelectPopup(); else openFor(el);
  }, true);
  listenAll('keydown', e => {
    if (open()) return onKey(e);
    const el = e.target;
    if (!usable(el as Element)) return;
    // the keys that open a native list; plain arrows keep stepping the value in place
    if (e.key === 'F4' || (e.altKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) || e.key === ' ' || e.key === 'Enter') {
      e.preventDefault(); e.stopPropagation();
      openFor(el as HTMLSelectElement);
    }
  }, true);
}

/** The open list (mounted once, at the app root). */
export function SelectPopup() {
  const close = () => closeSelectPopup(false);
  onMount(() => {
    // the select moved away under the list: close rather than float detached
    const onScroll = (e: Event) => { if (open() && !(e.target instanceof Node && listEl?.contains(e.target))) close(); };
    const offs = [listenAll('scroll', onScroll, true), listenAll('resize', close), listenAll('blur', close)];
    onCleanup(() => { for (const off of offs) off(); });
  });
  return (
    <Show when={open()}>{o => {
      scrollHot();
      const w = () => winOf(o().el);
      // a list that fails to build says so in its place; in the window of its select
      return (
        <OnSurface win={w()}>
        <PopupBoundary name={t('d.ui.pn.list')} x={o().x} y={o().y} close={close} class="selpop">
          <div class="backdrop selpop-veil" onPointerDown={e => { e.preventDefault(); closeSelectPopup(); }} onContextMenu={e => e.preventDefault()} />
          <div ref={el => { listEl = el; }} class="menu selpop" role="listbox" style={{
            left: o().x + 'px',
            ...(o().up ? { bottom: o().y + 'px' } : { top: o().y + 'px' }),
            'min-width': o().w + 'px', 'max-height': o().maxH + 'px',
          }} onPointerDown={e => e.preventDefault()}>
            <For each={o().rows}>{(r, i) => r.kind === 'grp'
              ? <div class="msec">{r.label}</div>
              : (
                <button role="option" title={r.title} tabindex={-1} aria-selected={r.value === o().value ? 'true' : 'false'} aria-disabled={r.disabled ? 'true' : 'false'}
                  class={['mi', { hot: hot() === i(), dis: r.disabled, cur: r.value === o().value }]}
                  onPointerMove={() => { if (!r.disabled && hot() !== i()) setHotSig(i()); }}
                  onClick={() => pick(i())}>
                  <span class="row" style={{ gap: '8px' }}>
                    <span class="mico"><Show when={r.value === o().value}><Glyph g={CHECK_GLYPH} size={12} /></Show></span>
                    <Show when={o().el.classList.contains('setlanguage')}><span class="language-flag" aria-hidden="true" data-flag={r.value} /></Show>
                    <span class="ell">{r.label}</span>
                  </span>
                  <Show when={r.badge}><span class="choice-badge">{r.badge}</span></Show>
                </button>
              )}</For>
          </div>
        </PopupBoundary>
        </OnSurface>
      );
    }}</Show>
  );
}
