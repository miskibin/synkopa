// A recording 2D context for tests of canvas-drawing code (fx visualisations, the rack and
// roll painters): every method call is recorded under `calls`, so tests assert what was drawn
// ("the self-oscillation warning appears") instead of snapshotting pixel output. jsdom has no
// canvas — pair this with patching HTMLCanvasElement.prototype.getContext in beforeAll, like
// channelHeader.test.tsx does.
export type RecCalls = Array<[name: string, args: unknown[]]>;

export interface RecCtx extends CanvasRenderingContext2D {
  /** Every recorded method call, in order: `['fillText', ['1/4 · 750 ms', x, y]]`. */
  calls: RecCalls;
}

export function recordingCtx(): RecCtx {
  const calls: RecCalls = [];
  const props: Record<string | symbol, unknown> = {};
  const ctx = new Proxy(props, {
    get(_t, k) {
      // assigned properties (textAlign, font, fillStyle, …) read back what was set
      if (k in props) return props[k];
      if (k === 'calls') return calls;
      if (k === 'measureText') return () => ({ width: 0 });
      return (...args: unknown[]) => {
        calls.push([k as string, args]);
        return { addColorStop() {}, data: new Uint8ClampedArray(4) };
      };
    },
    set(_t, k, v) {
      props[k] = v;
      return true;
    },
  }) as unknown as RecCtx;
  return ctx;
}

/** All strings passed to `fillText`/`strokeText`, in draw order. */
export const texts = (ctx: RecCtx): string[] =>
  ctx.calls.filter(([n]) => n === 'fillText' || n === 'strokeText').map(([, a]) => String(a[0]));

/** How often a method was called (`count(ctx, 'fillRect')`). */
export const count = (ctx: RecCtx, name: string): number => ctx.calls.filter(([n]) => n === name).length;

/** Patch jsdom so every canvas hands out one shared recording context; returns it. */
export function patchCanvasRecording(): RecCtx {
  const ctx = recordingCtx();
  HTMLCanvasElement.prototype.getContext = (() => ctx) as never;
  return ctx;
}
