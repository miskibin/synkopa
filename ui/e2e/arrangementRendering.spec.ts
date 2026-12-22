import type { StateDto } from '../src/api/types';
import { engine, expect, test } from './fixtures';

test('a sparse engine clip move paints the same grid and overlap markers as a full repaint', async ({ app }) => {
  const dto = await engine(app);
  const a = dto.project.clips.find(c => c.kind === 'pat')!;
  const b = { ...a, id: dto.project.nextId++, start: 5, track: 0 };
  a.start = 0; a.track = 0; a.len = b.len = 4;
  dto.project.clips = [a, b];
  const result = await app.evaluate(async (state: StateDto) => {
    const url = '/src/state/store.ts';
    const { replaceState } = await import(/* @vite-ignore */ url);
    const frame = () => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    // an overlay with nothing on it has no pixels: it counts as a blank one of the grid's size
    const pixels = () => Array.from(document.querySelectorAll<HTMLCanvasElement>('.gridArea canvas.gridCanvas'),
      (c, _i, grid = document.querySelector<HTMLCanvasElement>('.gridArea canvas.gridCanvas')!) => (c.width ? c.getContext('2d')!.getImageData(0, 0, c.width, c.height).data : new Uint8ClampedArray(grid.width * grid.height * 4)));
    const apply = async () => { replaceState(structuredClone(state)); await frame(); };
    await document.fonts.ready;
    await apply();
    const before = pixels();
    state.project.clips[1].start = 0;
    await apply();
    const sparse = pixels();
    // Two tempo changes force the grid to repaint and restore the exact same project.
    state.project.bpm++; await apply();
    state.project.bpm--; await apply();
    const full = pixels();
    return {
      changed: sparse.map((s, i) => s.some((v, j) => v !== before[i][j])),
      // Chromium can round a clipped antialiased corner one RGB level differently.
      equivalent: full.map((s, i) => s.length === sparse[i].length && s.every((v, j) => Math.abs(v - sparse[i][j]) <= 1)),
    };
  }, dto);
  expect(result).toEqual({ changed: [true, true], equivalent: [true, true] });
});

test('the Browser pattern preview follows a local note edit and an engine restore of the same pattern', async ({ app }) => {
  const state = await engine(app);
  const index = state.project.patterns.findIndex(p => p.notes.length > 0);
  expect(index).toBeGreaterThanOrEqual(0);
  const preview = app.locator('.browser .pitem .pprev').nth(index);
  const notesPath = preview.locator('path').last();
  await expect(notesPath).toHaveAttribute('d', /^M/);
  const original = await notesPath.getAttribute('d');
  await app.evaluate(async ({ pattern }) => {
    const url = '/src/state/store.ts';
    const { applyLocal } = await import(/* @vite-ignore */ url);
    applyLocal([{ op: 'putPattern', pattern: { ...pattern, notes: [] } }]);
  }, { pattern: state.project.patterns[index] });
  await expect(preview.locator('path')).toHaveCount(0);
  await expect(preview.locator('rect')).toHaveCount(1);
  await app.evaluate(async dto => {
    const url = '/src/state/store.ts';
    const { replaceState } = await import(/* @vite-ignore */ url);
    replaceState(dto);
  }, state);
  await expect(notesPath).toHaveAttribute('d', original!);
});

test('reordering drum channels updates the rows of an otherwise unchanged Browser preview', async ({ app }) => {
  const state = await engine(app);
  const [a, b] = state.project.channels!;
  const pattern = state.project.patterns[0];
  pattern.notes = [{ ch: a.id, step: 0, len: 1 }, { ch: b.id, step: 4, len: 1 }];
  const apply = () => app.evaluate(async dto => {
    const url = '/src/state/store.ts';
    const { replaceState } = await import(/* @vite-ignore */ url);
    replaceState(dto);
  }, state);
  const preview = app.locator('.browser .pitem .pprev').first();
  const notesPath = preview.locator('path').last();
  await apply();
  await expect(notesPath).toHaveAttribute('d', /^M/);
  const original = await notesPath.getAttribute('d');
  const channels = state.project.channels!;
  [channels[0], channels[1]] = [b, a];
  await apply();
  await expect(notesPath).not.toHaveAttribute('d', original!);
  [channels[0], channels[1]] = [a, b];
  await apply();
  await expect(notesPath).toHaveAttribute('d', original!);
});

test('selection refreshes fade grips and a move between lanes leaves no stale overlay', async ({ app }) => {
  const dto = await engine(app);
  const a = { ...dto.project.clips[0], kind: 'audio' as const, ref: dto.project.sources[0].id, track: 0, start: 1, len: 8 };
  dto.project.clips = [a, { ...a, id: dto.project.nextId++, track: 2, start: 3, fadeIn: 0.1 }];
  dto.project.loop = { a: 2, b: 5 };
  const result = await app.evaluate(async (state: StateDto) => {
    const store = '/src/state/store.ts', ui = '/src/state/ui.ts';
    const { applyLocal, replaceState } = await import(/* @vite-ignore */ store);
    const { setU } = await import(/* @vite-ignore */ ui);
    const pixels = async () => {
      await new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r())));
      const cv = document.querySelector<HTMLCanvasElement>('.gridArea .gridOverlay')!;
      return cv.getContext('2d')!.getImageData(0, 0, cv.width, cv.height).data;
    };
    await document.fonts.ready;
    setU('tool', 'draw');
    setU('sel', []);
    replaceState(structuredClone(state));
    const before = await pixels();
    const clip = state.project.clips[0];
    setU('sel', [clip.id]);
    const selected = await pixels();
    applyLocal([{ op: 'putClips', clips: [{ ...clip, track: 2 }] }]);
    const moved = await pixels();
    applyLocal([{ op: 'setBpm', bpm: state.project.bpm + 1 }]);
    await pixels();
    applyLocal([{ op: 'setBpm', bpm: state.project.bpm }]);
    const full = await pixels();
    return [selected.some((v, j) => v !== before[j]), moved.some((v, j) => v !== selected[j]),
      full.every((v, j) => Math.abs(v - moved[j]) <= 1)];
  }, dto);
  expect(result).toEqual([true, true, true]);
});

test('fade grips show on the clip under the pointer only', async ({ app }) => {
  const dto = await engine(app);
  const a = { ...dto.project.clips[0], kind: 'audio' as const, ref: dto.project.sources[0].id, track: 0, start: 1, len: 8, fadeIn: 0, fadeOut: 0 };
  dto.project.clips = [a, { ...a, id: dto.project.nextId++, track: 2 }];
  await app.evaluate(async (state: StateDto) => {
    const store = '/src/state/store.ts', ui = '/src/state/ui.ts';
    const { replaceState } = await import(/* @vite-ignore */ store);
    const { setU } = await import(/* @vite-ignore */ ui);
    setU('sel', []);
    replaceState(structuredClone(state));
  }, dto);
  /** Painted overlay pixels in the lanes of the two clips. */
  const inked = () => app.evaluate(async () => {
    const ui = '/src/state/ui.ts', { U } = await import(/* @vite-ignore */ ui);
    await new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    const cv = document.querySelector<HTMLCanvasElement>('.gridArea .gridOverlay')!, box = cv.getBoundingClientRect();
    if (!cv.width) return [false, false]; // nothing on it: no pixels
    const area = document.querySelector('.gridArea')!.getBoundingClientRect(), k = cv.width / box.width;
    return [0, 2].map(i => {
      const lane = document.querySelectorAll('.lane')[i].getBoundingClientRect();
      const d = cv.getContext('2d')!.getImageData((area.left + U.bw - box.left) * k, (lane.top - box.top) * k, 8 * U.bw * k, lane.height * k).data;
      let n = 0;
      for (let j = 3; j < d.length; j += 4) if (d[j]) n++;
      return n > 0;
    });
  });
  const over = async (i: number) => {
    const lane = (await app.locator('.lane').nth(i).boundingBox())!, area = (await app.locator('.gridArea').boundingBox())!;
    const bw = await app.evaluate(async () => { const ui = '/src/state/ui.ts'; return (await import(/* @vite-ignore */ ui)).U.bw as number; });
    await app.mouse.move(area.x + bw * 4, lane.y + lane.height - 8);
  };
  await app.locator('.toolbar').hover();
  await expect.poll(inked).toEqual([false, false]);
  await over(0);
  await expect.poll(inked).toEqual([true, false]);
  await over(2);
  await expect.poll(inked).toEqual([false, true]);
  await app.locator('.toolbar').hover();
  await expect.poll(inked).toEqual([false, false]);
});

test('a pattern length round trip before one paint updates the stack badge', async ({ app }) => {
  const dto = await engine(app);
  const clip = dto.project.clips.find(c => c.kind === 'pat')!;
  const pat = dto.project.patterns.find(p => p.id === clip.ref)!;
  Object.assign(pat, { len: 4, minLen: 4, notes: [] });
  Object.assign(clip, { start: 0, offset: 0, track: 0, len: 8 });
  dto.project.clips = [clip, { ...clip, id: dto.project.nextId++, kind: 'audio', ref: dto.project.sources[0].id, len: 6 }];
  const result = await app.evaluate(async ({ state, pattern }) => {
    const url = '/src/state/store.ts';
    const { applyLocal, replaceState, S } = await import(/* @vite-ignore */ url);
    const ui = '/src/state/ui.ts';
    const { U } = await import(/* @vite-ignore */ ui);
    const overlay = async () => {
      await new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r())));
      const cv = document.querySelector<HTMLCanvasElement>('.gridOverlay')!;
      // Only the upper clip's last beat, outside the lower clip's resize flash.
      const beat = U.bw * devicePixelRatio;
      return cv.getContext('2d')!.getImageData(5 * beat, 0, beat, 18 * devicePixelRatio).data;
    };
    await document.fonts.ready;
    replaceState(structuredClone(state));
    const before = await overlay();
    applyLocal([{ op: 'putPattern', pattern: { ...pattern, minLen: 8 } }]);
    applyLocal([{ op: 'putPattern', pattern }]);
    const len = S.project.clips[0].len;
    const after = await overlay();
    state.project.clips[0].len = 4;
    state.project.bpm++;
    replaceState(state);
    const full = await overlay();
    return { len, changed: after.some((v, i) => v !== before[i]), matches: after.every((v, i) => v === full[i]) };
  }, { state: dto, pattern: pat });
  expect(result).toEqual({ len: 4, changed: true, matches: true });
});
