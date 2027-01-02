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
/** `glider` as a view has it: owned by a component, which `close` takes away. */
const owned = async (...args: Parameters<typeof import('./glide')['glider']>) => {
  const { glider } = await import('./glide'), { createDetachedRoot } = await import('../lib/reactive');
  let close!: () => void;
  const move = createDetachedRoot(dispose => { close = dispose; return glider(...args); });
  return { move, close };
};

describe('glider', () => {
  afterEach(() => vi.restoreAllMocks());

  it('scrubs one paused animation in Chromium and leaves the style alone', async () => {
    await load('Mozilla/5.0 Chrome/159.0 Edg/159.0');
    const { el, made } = animated();
    const { move } = await owned(() => el, px, [-100, 300]);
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
    await load('Chrome/159.0');
    const { el, made } = animated();
    const { move } = await owned(() => el, v => `scaleX(${v})`);
    move(1.5);
    expect(made[0].currentTime).toBe(made[0].opts.duration);
    move(-1);
    expect(made[0].currentTime).toBe(0);
  });

  it('starts over when the panel moves to another window', async () => {
    await load('Chrome/159.0');
    const { el, made } = animated();
    const { move } = await owned(() => el, px, [0, 10]);
    move(5);
    document.implementation.createHTMLDocument('').adoptNode(el);
    move(5);
    expect(made).toHaveLength(2);
    expect(made[0].cancel).toHaveBeenCalled();
    expect(made[1].currentTime).toBe(made[0].currentTime);
  });

  // a paused animation never ends: its document keeps it, and with it the closed view (#933)
  it('ends its animation with the view that made it, and starts no other', async () => {
    await load('Chrome/159.0');
    const { el, made } = animated();
    const { move, close } = await owned(() => el, px, [0, 10]);
    move(5);
    expect(made[0].cancel).not.toHaveBeenCalled();
    close();
    expect(made[0].cancel).toHaveBeenCalledOnce();
    move(7); // a frame still on its way
    expect(made).toHaveLength(1);
  });

  it('lets go of an element the view drew anew', async () => {
    await load('Chrome/159.0');
    const a = animated(), b = animated();
    let el: HTMLElement | undefined;
    const { move } = await owned(() => el, px, [0, 10]);
    move(5); // not drawn yet
    el = a.el; move(5);
    el = b.el; move(5);
    expect(a.made[0].cancel).toHaveBeenCalled();
    expect(b.made).toHaveLength(1);
    expect(b.made[0].currentTime).toBe(a.made[0].currentTime);
  });

  /** Where the newest animation puts the element, on a display where lengths end at 2^25 / `scale` px. */
  const shown = (made: ReturnType<typeof animated>['made'], scale: number) => {
    const { frames, opts, currentTime } = made[made.length - 1], cap = 2 ** 25 / scale;
    const [a, b] = frames.map(f => Math.min(cap, Math.max(-cap, parseFloat(String(f.transform).slice('translateX('.length)))));
    return a + (currentTime! / (opts.duration as number)) * (b - a);
  };

  it('is exact on scaled displays, where Chromium clamps lengths sooner (#910)', async () => {
    const { GLIDE_PX } = await load('Chrome/159.0');
    for (const scale of [1, 1.75, 2, 3, 4]) {
      const { el, made } = animated();
      const { move } = await owned(() => el, px, GLIDE_PX);
      for (const x of [0, 1440, 60_000, 500_000, 8_000_000, 1440, -3000]) { move(x); expect(shown(made, scale)).toBeCloseTo(x, 2); }
    }
  });

  it('reaches the end of the longest song at the closest zoom', async () => {
    const { GLIDE_PX } = await load('Chrome/159.0');
    const { el, made } = animated();
    const end = 16384 * 1024;
    (await owned(() => el, px, GLIDE_PX)).move(end);
    expect(shown(made, 1)).toBeCloseTo(end, 2);
  });

  it('keeps one animation while a wide movement stays near, and replaces it when it leaves', async () => {
    const { GLIDE_PX, GLIDE_SPAN } = await load('Chrome/159.0');
    const { el, made } = animated();
    const { move } = await owned(() => el, px, GLIDE_PX);
    for (let x = 0; x <= GLIDE_SPAN / 2; x += 1024) move(x);
    expect(made).toHaveLength(1);
    move(GLIDE_SPAN / 2 + 1);
    expect(made).toHaveLength(2);
    expect(made[0].cancel).toHaveBeenCalled();
    move(GLIDE_SPAN / 2 - 1); // back over the edge: no second replacement
    expect(made).toHaveLength(2);
  });

  it('writes the style in other webviews', async () => {
    await load('Mozilla/5.0 AppleWebKit/605.1.15 Version/18 Safari/605.1.15');
    const { el, made } = animated();
    (await owned(() => el, px, [0, 10])).move(4);
    expect(made).toHaveLength(0);
    expect(el.style.transform).toBe('translateX(4px)');
  });
});
