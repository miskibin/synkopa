// What a hidden or closed view keeps: a canvas costs width × height × 4 bytes, on macOS three times
// over, so one that nobody sees gives its pixels back, and has them again when it is shown.
import { expect, test } from './fixtures';
import type { Page } from '@playwright/test';

/** Width of the backing store of the Playlist's grid and of the overlay on it (0: no pixels). */
const playlist = (app: Page) => app.evaluate(() => [...document.querySelectorAll<HTMLCanvasElement>('.plhost canvas.gridCanvas')].map(c => c.width));
/** Whether the grid shows anything: a pixel in the middle is not transparent. */
const painted = (app: Page) => app.evaluate(() => {
  const c = document.querySelector<HTMLCanvasElement>('.plhost canvas.gridCanvas:not(.gridOverlay)')!;
  return c.width > 0 && c.getContext('2d')!.getImageData(c.width >> 1, c.height >> 1, 1, 1).data[3] > 0;
});

test('the Playlist gives its pixels back under a full-screen Piano roll, and paints itself again', async ({ app }) => {
  await expect.poll(() => painted(app)).toBe(true);
  await app.keyboard.press('F7');
  await expect(app.locator('.rollwin')).toBeVisible();
  await expect.poll(async () => (await playlist(app))[0]).toBe(0);
  await app.keyboard.press('F7');
  await expect(app.locator('.rollwin')).toHaveCount(0);
  await expect.poll(() => painted(app)).toBe(true);
});

test('the Playlist gives its pixels back under the maximized Mixer, and paints itself again', async ({ app }) => {
  await expect.poll(() => painted(app)).toBe(true);
  await app.locator('.mixhd').dblclick({ position: { x: 400, y: 8 } });
  await expect(app.locator('.mixview')).toBeVisible();
  await expect.poll(async () => (await playlist(app))[0]).toBe(0);
  await app.locator('.mixview .mixhd').dblclick({ position: { x: 400, y: 8 } });
  await expect(app.locator('.mixview')).toHaveCount(0);
  await expect.poll(() => painted(app)).toBe(true);
});

test('a Channel Rack brought in front of the full-screen Piano roll is shown', async ({ app }) => {
  const rack = app.locator('.rackwin');
  if (!await rack.count()) await app.keyboard.press('F6');
  await expect(rack).toBeVisible();
  await app.keyboard.press('F7');
  await expect(app.locator('.rollwin')).toBeVisible();
  await expect(rack).toBeHidden();
  await app.keyboard.press('F6');
  await expect(rack).toBeVisible();
});

test('the overlay of the Playlist has pixels only with something on it', async ({ app }) => {
  const overlay = async () => (await playlist(app))[1];
  const loop = (on: boolean) => app.evaluate(async on => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock;
    await mock.applyOps([{ op: 'setLoop', loop: on ? { a: 0, b: 16 } : null }]);
  }, on);
  await loop(true);
  await expect.poll(overlay).toBeGreaterThan(0);
  await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { clips: { id: number }[] } }> } }).__waveMock;
    await mock.applyOps([{ op: 'removeClips', ids: (await mock.getState()).project.clips.map(c => c.id) }]);
  });
  await loop(false);
  await expect.poll(overlay, { timeout: 8000 }).toBe(0);
  await loop(true);
  await expect.poll(overlay).toBeGreaterThan(0);
});

test('the phone view, which has no floating windows, draws its Playlist with a Piano roll left open', async ({ app }) => {
  await app.keyboard.press('F7');
  await expect(app.locator('.rollwin')).toBeVisible();
  await expect.poll(async () => (await playlist(app))[0]).toBe(0);
  await app.evaluate(async () => { const path = '/src/state/mobile.ts'; (await import(/* @vite-ignore */ path)).enterMobile(); });
  await app.getByTestId('mobile-shell').getByRole('tab').nth(1).click();
  await expect.poll(() => app.evaluate(() => document.querySelector<HTMLCanvasElement>('[data-testid=mobile-shell] canvas.gridCanvas')?.width ?? 0)).toBeGreaterThan(0);
  await app.waitForTimeout(700); // longer than the cover's delay
  expect(await app.evaluate(() => document.querySelector<HTMLCanvasElement>('[data-testid=mobile-shell] canvas.gridCanvas')!.width)).toBeGreaterThan(0);
});
