/** Visual-only reorder feedback. Pointer hit tests and the undoable edit keep their original coordinates. */
export { motionOK } from './editMotion';

export function rowOffset(index: number, from: number, to: number, extent: number) {
  if (index > from && index <= to) return -extent;
  if (index < from && index >= to) return extent;
  return 0;
}

/** Copy the visible canvas pixels once per row. Canvas-backed clips/steps then move with their label. */
export function rowPreview(headers: HTMLElement[], canvas: HTMLCanvasElement, viewport: HTMLElement) {
  const bounds = viewport.getBoundingClientRect(), bitmap = canvas.getBoundingClientRect();
  const layer = document.createElement('div');
  layer.className = 'reorder-overlay';
  Object.assign(layer.style, { left: bounds.left + 'px', top: bounds.top + 'px', width: bounds.width + 'px', height: bounds.height + 'px' });
  const backing = document.createElement('div');
  Object.assign(backing.style, { position: 'absolute', width: '100%', background: 'var(--bg2)' });
  layer.append(backing);
  const pieces = new Map<number, HTMLElement>();
  const boxes = new Map<number, DOMRect>();
  const rectOf = (index: number) => {
    let box = boxes.get(index);
    if (!box) { box = headers[index].getBoundingClientRect(); boxes.set(index, box); }
    return box;
  };
  function piece(index: number) {
    const rect = rectOf(index);
    if (rect.bottom <= bounds.top || rect.top >= bounds.bottom) return;
    let item = pieces.get(index);
    if (item) return item;
    item = document.createElement('div');
    item.className = 'reorder-piece';
    Object.assign(item.style, { top: rect.top - bounds.top + 'px', height: rect.height + 'px' });
    const label = headers[index].cloneNode(true) as HTMLElement;
    Object.assign(label.style, { position: 'absolute', left: rect.left - bounds.left + 'px', width: rect.width + 'px', top: '0' });
    item.append(label);
    const left = Math.max(bitmap.left, rect.right, bounds.left), right = Math.min(bitmap.right, bounds.right);
    const top = Math.max(bitmap.top, rect.top), bottom = Math.min(bitmap.bottom, rect.bottom);
    if (right > left && bottom > top && bitmap.width && bitmap.height) {
      const strip = document.createElement('canvas'), sx = canvas.width / bitmap.width, sy = canvas.height / bitmap.height;
      strip.width = Math.ceil((right - left) * sx); strip.height = Math.ceil((bottom - top) * sy);
      Object.assign(strip.style, { position: 'absolute', left: left - bounds.left + 'px', top: top - rect.top + 'px', width: right - left + 'px', height: bottom - top + 'px' });
      strip.getContext('2d')?.drawImage(canvas, (left - bitmap.left) * sx, (top - bitmap.top) * sy, (right - left) * sx, (bottom - top) * sy, 0, 0, strip.width, strip.height);
      item.append(strip);
    }
    layer.append(item); pieces.set(index, item);
    item.getBoundingClientRect(); // establish the starting position before its first transition
    return item;
  }
  layer.inert = true;
  document.body.append(layer);
  let previous = -1;
  return {
    move(from: number, to: number, delta: number, follow = true) {
      if (!headers[from] || !headers[to]) return;
      if (previous !== to) {
        const low = rectOf(Math.min(from, to)), high = rectOf(Math.max(from, to));
        backing.style.top = low.top - bounds.top + 'px';
        backing.style.height = high.bottom - low.top + 'px';
        const last = previous < 0 ? from : previous;
        for (let i = Math.min(last, from, to); i <= Math.max(last, from, to); i++) {
          if (i === from) continue;
          const el = piece(i);
          if (el) { const shift = rowOffset(i, from, to, rectOf(from).height); el.style.transform = 'translateY(' + shift + 'px)'; }
        }
        previous = to;
      }
      const held = piece(from);
      if (held) { held.style.zIndex = '1'; held.style.transitionDuration = follow ? '0ms' : '100ms'; held.style.transform = 'translateY(' + delta + 'px)'; }
    },
    remove() { layer.remove(); },
  };
}
