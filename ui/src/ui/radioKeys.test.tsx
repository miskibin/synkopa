import { describe, expect, it } from 'vitest';
import { radioKeys } from './radioKeys';

describe('radioKeys', () => {
  it('moves the pick and focus with the arrows, wrapping, and Home/End', () => {
    const g = document.createElement('div');
    g.setAttribute('role', 'radiogroup');
    const picked: number[] = [];
    const rs = [0, 1, 2].map(i => {
      const b = document.createElement('button');
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', i === 0 ? 'true' : 'false');
      b.onclick = () => picked.push(i);
      g.append(b);
      return b;
    });
    g.addEventListener('keydown', radioKeys);
    document.body.append(g);
    rs[0].focus();
    const key = (k: string) => rs[0].dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
    key('ArrowRight');
    expect([picked.at(-1), document.activeElement]).toEqual([1, rs[1]]);
    key('ArrowUp'); key('ArrowLeft');
    expect(picked.at(-1)).toBe(2);
    key('Home');
    expect(picked.at(-1)).toBe(0);
    key('End');
    expect(document.activeElement).toBe(rs[2]);
    // other keys pass through
    const n = picked.length;
    expect(key('Enter')).toBe(true);
    expect(picked.length).toBe(n);
    g.remove();
  });
});
