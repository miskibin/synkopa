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
    const pixels = () => Array.from(document.querySelectorAll<HTMLCanvasElement>('.gridArea canvas.gridCanvas'),
      c => c.getContext('2d')!.getImageData(0, 0, c.width, c.height).data);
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
  await expect(preview).toHaveAttribute('src', /^data:image\/png/);
  const original = await preview.getAttribute('src');
  await app.evaluate(async ({ pattern }) => {
    const url = '/src/state/store.ts';
    const { applyLocal } = await import(/* @vite-ignore */ url);
    applyLocal([{ op: 'putPattern', pattern: { ...pattern, notes: [] } }]);
  }, { pattern: state.project.patterns[index] });
  await expect(preview).not.toHaveAttribute('src', original!);
  await app.evaluate(async dto => {
    const url = '/src/state/store.ts';
    const { replaceState } = await import(/* @vite-ignore */ url);
    replaceState(dto);
  }, state);
  await expect(preview).toHaveAttribute('src', original!);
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
  await apply();
  await expect(preview).toHaveAttribute('src', /^data:image\/png/);
  const original = await preview.getAttribute('src');
  const channels = state.project.channels!;
  [channels[0], channels[1]] = [b, a];
  await apply();
  await expect(preview).not.toHaveAttribute('src', original!);
  [channels[0], channels[1]] = [a, b];
  await apply();
  await expect(preview).toHaveAttribute('src', original!);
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
