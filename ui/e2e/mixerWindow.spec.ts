import { expect, test } from './fixtures';

// The Mixer in a window of its own lists the effects beside the strips at full height (FL Studio),
// and under them only when the window is too narrow for both.
test('a detached Mixer has its effects on the right', async ({ app }) => {
  await app.locator('.mixhd').click({ button: 'right', position: { x: 400, y: 8 } });
  await app.getByText('Detached (own window)').click();
  await expect.poll(() => app.context().pages().length).toBe(2);
  const win = app.context().pages().find(p => p !== app)!;
  const boxes = async () => ({ strips: (await win.locator('.mixer .strips').boundingBox())!, fx: (await win.locator('.fxchain').boundingBox())! });

  await win.setViewportSize({ width: 1500, height: 850 });
  await expect(win.locator('.fxchain')).toBeVisible();
  await expect.poll(async () => { const b = await boxes(); return b.fx.x >= b.strips.x + b.strips.width - 1 && Math.abs(b.fx.height - b.strips.height) < 2; }).toBe(true);

  await win.setViewportSize({ width: 560, height: 800 });
  await expect.poll(async () => { const b = await boxes(); return b.fx.y >= b.strips.y + b.strips.height - 1 && b.fx.width > 500; }).toBe(true);
});
