// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';

const load = async (ua: string) => {
  vi.resetModules();
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(ua);
  return import('./glide');
};
/** An element whose `animate` records what it was asked for. */
const animated = () => {
  const el = document.createElement('div');
  const made: { frames: Keyframe[]; opts: KeyframeAnimationOptions; pause: () => void; cancel: ReturnType<typeof vi.fn>; currentTime: number | null }[] = [];
  el.animate = ((frames: Keyframe[], opts: KeyframeAnimationOptions) => {
    const a = { frames, opts, pause: vi.fn(), cancel: vi.fn(), currentTime: null };
    made.push(a);
    return a;
  }) as unknown as HTMLElement['animate'];
  return { el, made };
};
const px = (v: number) => `translateX(${v}px)`;

describe('glider', () => {
  afterEach(() => vi.restoreAllMocks());

  it('scrubs one paused animation in Chromium and leaves the style alone', async () => {
    const { glider } = await load('Mozilla/5.0 Chrome/159.0 Edg/159.0');
    const { el, made } = animated();
    const move = glider(el, px, [-100, 300]);
    move(-100); move(100); move(300);
    expect(made).toHaveLength(1);
    expect(made[0].frames).toEqual([{ transform: 'translateX(-100px)' }, { transform: 'translateX(300px)' }]);
    expect(made[0].pause).toHaveBeenCalled();
    expect(made[0].currentTime).toBe(made[0].opts.duration);
    move(100);
    expect(made[0].currentTime).toBe((made[0].opts.duration as number) / 2);
    expect(el.style.transform).toBe('');
  });

  it('stays within its range', async () => {
    const { glider } = await load('Chrome/159.0');
    const { el, made } = animated();
    const move = glider(el, v => `scaleX(${v})`);
    move(1.5);
    expect(made[0].currentTime).toBe(made[0].opts.duration);
    move(-1);
    expect(made[0].currentTime).toBe(0);
  });

  it('starts over when the panel moves to another window', async () => {
    const { glider } = await load('Chrome/159.0');
    const { el, made } = animated();
    const move = glider(el, px, [0, 10]);
    move(5);
    document.implementation.createHTMLDocument('').adoptNode(el);
    move(5);
    expect(made).toHaveLength(2);
    expect(made[0].cancel).toHaveBeenCalled();
    expect(made[1].currentTime).toBe(made[0].currentTime);
  });

  it('reaches the end of the longest song at the closest zoom', async () => {
    const { glider, GLIDE_PX } = await load('Chrome/159.0');
    const { el, made } = animated();
    const [from, to] = GLIDE_PX, end = 16384 * 1024;
    expect(Math.max(-from, to)).toBeLessThan(2 ** 25); // Chromium clamps longer lengths, and every position with them
    glider(el, px, GLIDE_PX)(end);
    expect(from + (made[0].currentTime! as number) / (made[0].opts.duration as number) * (to - from)).toBeCloseTo(end, 2);
  });

  it('writes the style in other webviews', async () => {
    const { glider } = await load('Mozilla/5.0 AppleWebKit/605.1.15 Version/18 Safari/605.1.15');
    const { el, made } = animated();
    glider(el, px, [0, 10])(4);
    expect(made).toHaveLength(0);
    expect(el.style.transform).toBe('translateX(4px)');
  });
});
