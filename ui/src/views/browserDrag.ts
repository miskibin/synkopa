// Dragging something out of the Browser: the ghost label that follows the pointer, and the mark on
// what it would land on. Shared by the Browser's tabs.
import { setU } from '../state/ui';
import { track } from '../ui/drag';

let marked: HTMLElement | undefined;
/** Marks the one element a drop would land on (styles.css draws it); nothing = no mark. */
export function markRow(row?: HTMLElement, kind?: 'replace' | 'before' | 'after') {
  if (marked === row && marked?.dataset.sampleDrop === kind) return;
  if (marked) delete marked.dataset.sampleDrop;
  marked = row;
  if (row && kind) row.dataset.sampleDrop = kind;
}

/**
 * Drag something from the browser with a ghost label; `onDrop` gets the release point. `over`
 * names what a drop at a point would do (the ghost shows it instead of the name), or null.
 */
export function dragGhost(e: PointerEvent, name: string, color: string, onClick: () => void, onDrop: (x: number, y: number, alt: boolean, shift: boolean) => void, over?: (x: number, y: number) => string | null) {
  const sx = e.clientX, sy = e.clientY; let drag = false;
  track(ev => {
    if (!drag && Math.hypot(ev.clientX - sx, ev.clientY - sy) > 4) drag = true;
    if (drag) setU('ghost', { x: ev.clientX + 12, y: ev.clientY + 8, name: over?.(ev.clientX, ev.clientY) ?? name, color });
  }, ev => {
    if (over) markRow();
    setU('ghost', null);
    if (ev.type !== 'pointerup') return;
    if (!drag) return onClick();
    onDrop(ev.clientX, ev.clientY, ev.altKey, ev.shiftKey);
  }, 'grabbing');
}
