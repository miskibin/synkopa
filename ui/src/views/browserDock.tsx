// Sidebars stay in the workspace. Reorder them with CSS so switching sides never
// restarts the Browser's search, scroll position or sample preview.
import { GUIDE, guideAt, SNAP_EDGE, type Guide } from '../lib/dock';
import { clamp } from '../lib/format';
import { t } from '../lib/i18n';
import { fitSidebars, SPLIT, type SidebarSide } from '../lib/layout';
import { onCleanup } from '../lib/reactive';
import { setGuides } from '../state/docking';
import { openMenu, setU, U, type MenuItem } from '../state/ui';
import { track } from '../ui/drag';

type Sidebar = 'browser' | 'patterns';
const sides = ['left', 'right'] as const;
const side = (id: Sidebar) => id === 'browser' ? U.browserSide : U.patternsSide;
const key = (id: Sidebar) => id === 'browser' ? 'pickW' : 'patternsW';

function place(id: Sidebar, edge: SidebarSide) {
  if (id === 'browser') setU('browserSide', edge);
  else setU('patternsSide', edge);
}

export function sidebarMenu(id: Sidebar, returnPatterns: () => void): MenuItem[] {
  const items: MenuItem[] = sides.map(edge => ({
    t: 'item', label: t(edge === 'left' ? 'b.dk.toLeft' : 'b.dk.toRight'),
    checked: side(id) === edge, act: () => place(id, edge),
  }));
  if (id === 'patterns' && U.patternsSide !== 'browser')
    items.push({ t: 'item', label: t('d.br.inBrowser'), act: returnPatterns });
  return items;
}

/** The Browser is outermost when both panels share a side. The same geometry
 * drives the drop preview and the actual layout, including on narrow screens. */
function targets(id: Sidebar, row: DOMRect): Guide[] {
  const widths = fitSidebars(row.width, U.pickOpen ? U.pickW : 0, id === 'patterns' || U.patternsSide !== 'browser' ? U.patternsW : 0);
  return sides.map(edge => {
    const inset = id === 'patterns' && U.pickOpen && edge === U.browserSide ? widths.browser + SPLIT : 0;
    const w = widths[id], m = GUIDE / 2 + 8;
    return {
      x: edge === 'left' ? row.left + m : row.right - m, y: row.top + row.height / 2, dir: edge,
      target: { kind: 'strip', edge, at: 0 },
      preview: { x: edge === 'left' ? row.left + inset : row.right - inset - w, y: row.top, w, h: row.height },
    };
  });
}

/** A click still switches tabs or folds the section. Only a deliberate drag
 * consumes that click, even when released back on the same button. */
export function sidebarHandle(id: Sidebar, returnPatterns: () => void) {
  let cancel: (() => void) | undefined;
  onCleanup(() => cancel?.());
  return (el: HTMLElement) => {
    let moved = false;
    el.addEventListener('click', e => {
      if (moved && e.detail) { e.preventDefault(); e.stopPropagation(); }
    }, true);
    el.addEventListener('contextmenu', e => {
      e.preventDefault(); e.stopPropagation();
      openMenu(e.clientX, e.clientY, sidebarMenu(id, returnPatterns));
    });
    el.addEventListener('pointerdown', e => {
      if (e.button !== 0 || !e.isPrimary || cancel) return;
      moved = false;
      if ((e.target as Element).closest('.add, .xbtn')) return;
      const row = el.closest('.workrow')?.getBoundingClientRect();
      if (!row) return;
      const list = targets(id, row);
      const tabs = id === 'patterns' && U.patternsSide !== 'browser' ? rowTabs() : null;
      const hit = (ev: PointerEvent) => {
        const { clientX: x, clientY: y } = ev;
        if (ev.view !== window || y < row.top || y > row.bottom || x < row.left || x > row.right) return null;
        if (tabs && x >= tabs.x && x <= tabs.x + tabs.w && y <= tabs.y + tabs.h) return tabs;
        return guideAt(list, x, y) ?? (x <= row.left + SNAP_EDGE ? list[0] : x >= row.right - SNAP_EDGE ? list[1] : null);
      };
      const escape = (ev: KeyboardEvent) => {
        if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); cancel?.(); }
      };
      let last: ReturnType<typeof hit> | undefined;
      const stop = track(ev => {
        if (!moved && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < 6) return;
        moved = true;
        const hot = hit(ev);
        if (hot === last) return;
        last = hot;
        setGuides({ list, hot: hot && 'dir' in hot ? hot : null, max: hot === tabs ? tabs : null });
      }, ev => {
        cancel?.();
        if (!moved || ev.type !== 'pointerup') return;
        const target = hit(ev);
        if (!target) return;
        if (!('dir' in target)) returnPatterns();
        else if (target.dir === 'left' || target.dir === 'right') place(id, target.dir);
      }, 'grabbing', e.pointerId);
      const finish = () => {
        stop();
        if (moved) setGuides(null);
        window.removeEventListener('keydown', escape, true);
        window.removeEventListener('blur', finish);
        cancel = undefined;
      };
      cancel = finish;
      window.addEventListener('keydown', escape, true);
      window.addEventListener('blur', cancel);
    });
  };
}

function rowTabs() {
  const r = document.querySelector('.workrow .btabs')?.getBoundingClientRect();
  return r ? { x: r.left, y: r.top, w: r.width, h: r.height } : null;
}

// Order zero belongs to the Playlist and the other docked windows.
export function sidebarOrder(id: Sidebar) {
  return (side(id) === 'right' ? 1 : -1) * (id === 'browser' ? 4 : 2);
}

/** A focused heading, button or divider has no selection to delete or cut.
 * Keep these keys away from the Playlist even after tabbing here from a clip. */
export function guardSidebarControl(e: KeyboardEvent) {
  if (e.key === 'Delete' || e.key === 'Backspace' || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'x')) {
    e.preventDefault();
    e.stopPropagation();
  }
}

export function SidebarSplit(props: { id: Sidebar; width: number; onClose: () => void }) {
  const sign = () => side(props.id) === 'right' ? -1 : 1;
  const resize = (width: number) => setU(key(props.id), clamp(Math.round(width), 160, 460));
  return <div class="vsplit" style={{ order: sidebarOrder(props.id) + sign() }}
    role="separator" aria-orientation="vertical" aria-label={t(props.id === 'browser' ? 'a.mn.browser' : 'd.br.tab.patterns')}
    aria-valuemin={Math.min(160, props.width)} aria-valuemax={Math.max(460, props.width)} aria-valuenow={props.width} tabindex={0} title={t('b.dk.resizeStrip')}
    onPointerDown={e => {
      if (e.button !== 0) return;
      e.preventDefault(); e.stopPropagation();
      const w = props.width, dir = sign();
      track(ev => resize(w + dir * (ev.clientX - e.clientX)), null, 'col-resize', e.pointerId);
    }}
    onKeyDown={e => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return guardSidebarControl(e);
      e.preventDefault(); e.stopPropagation();
      resize(props.width + sign() * (e.key === 'ArrowLeft' ? -1 : 1) * (e.shiftKey ? 64 : 16));
    }}
    onDblClick={props.onClose} />;
}
