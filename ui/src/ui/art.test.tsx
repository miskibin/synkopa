import { afterEach, expect, it, vi } from 'vitest';
import { onWake } from '../lib/wake';
import { art, picture } from './art';

afterEach(() => { vi.unstubAllGlobals(); });

it('answers null until a picture is there, then wakes the frame loop with a new epoch', () => {
  const made: { src: string; complete: boolean; naturalWidth: number; onload?: () => void }[] = [];
  vi.stubGlobal('Image', class { src = ''; complete = false; naturalWidth = 0; constructor() { made.push(this as never); } });
  const wake = vi.fn(), before = art.epoch;
  onWake(wake);
  expect(picture('a.webp')).toBeNull();
  expect(picture('a.webp')).toBeNull();
  expect(made).toHaveLength(1); // one request, however often it is drawn
  Object.assign(made[0], { complete: true, naturalWidth: 4 });
  made[0].onload!();
  expect(art.epoch).toBe(before + 1);
  expect(wake).toHaveBeenCalled();
  expect(picture('a.webp')).toBe(made[0]);
  // a picture that failed is complete without a size
  picture('b.webp');
  made[1].complete = true;
  expect(picture('b.webp')).toBeNull();
});
