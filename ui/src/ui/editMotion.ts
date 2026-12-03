/** Brief cues for completed edits. No tasks are registered with the playback or canvas frame loop. */
export const motionOK = () => !window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

export function resetAccent(dial: HTMLElement) {
  if (!motionOK() || !dial.animate) return;
  for (const effect of dial.getAnimations()) if (effect.id === 'knob-reset') effect.cancel();
  dial.animate([{ scale: '0.93' }, { scale: '1' }], { id: 'knob-reset', duration: 100, easing: 'ease-out' });
}

/** Coordinates are local to the same positioned surface as the edited object. */
export function editMark(surface: HTMLElement, x: number, y: number, width: number, height: number, ring = false) {
  if (!motionOK() || !surface.animate) return;
  const mark = document.createElement('span');
  mark.className = ring ? 'edit-mark ring' : 'edit-mark';
  mark.setAttribute('aria-hidden', 'true');
  Object.assign(mark.style, { left: x + 'px', top: y + 'px', width: width + 'px', height: height + 'px' });
  surface.append(mark);
  const effect = mark.animate([{ opacity: 0.9 }, { opacity: 0 }], { duration: 140, easing: 'ease-out' });
  effect.onfinish = effect.oncancel = () => mark.remove();
}
