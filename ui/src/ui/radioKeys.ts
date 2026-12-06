// The ARIA radio-group keys for a group of `role="radio"` buttons: Left/Up picks the previous radio, Right/Down the
// next (wrapping), Home/End the first and last. Put it on the `role="radiogroup"` element's keydown.

export function radioKeys(e: KeyboardEvent) {
  const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
  if (step == null && e.key !== 'Home' && e.key !== 'End') return;
  const group = e.currentTarget as HTMLElement;
  const radios = [...group.querySelectorAll<HTMLElement>('[role="radio"]')].filter(r => r.closest('[role="radiogroup"]') === group && !r.hasAttribute('disabled'));
  if (!radios.length) return;
  const at = radios.indexOf(document.activeElement as HTMLElement);
  const cur = at >= 0 ? at : Math.max(0, radios.findIndex(r => r.getAttribute('aria-checked') === 'true'));
  const next = e.key === 'Home' ? 0 : e.key === 'End' ? radios.length - 1 : (cur + step! + radios.length) % radios.length;
  e.preventDefault();
  radios[next].focus();
  radios[next].click();
}
