import { expect, test } from './fixtures';

test('showing the docked Mixer from a channel window moves the window off the Mixer', async ({ app }) => {
  await app.keyboard.press('F9'); // Mixer hidden
  await app.keyboard.press('F6');
  await app.locator('.rackwin').getByText('Kick', { exact: true }).first().click();
  await app.locator('.rackwin .winhd .closebtn').first().click();
  const win = app.locator('.chanwin').last(), hd = win.locator('.winhd').first();
  let b = (await hd.boundingBox())!;
  // drag the window down to where the Mixer docks
  await app.mouse.move(b.x + 95, b.y + b.height / 2);
  await app.mouse.down();
  await app.mouse.move(b.x - 25, 400, { steps: 10 });
  await app.mouse.up();
  b = (await hd.boundingBox())!;
  expect(b.y).toBeGreaterThan(300);
  await app.mouse.dblclick(b.x + 95, b.y + b.height / 2);
  const dock = app.locator('.mixdock');
  await expect(dock).toBeVisible();
  await expect.poll(async () => {
    const w = (await win.boundingBox())!, d = (await dock.boundingBox())!;
    return w.y + w.height <= d.y + 1;
  }).toBe(true);
});
