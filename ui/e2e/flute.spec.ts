import { expect, pollEngine, test } from './fixtures';

test('play the flute and undo a preset', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Flute' }).click();
  const panel = app.locator('.fl-panel'), view = panel.locator('.fl-view');
  await expect(view).toBeVisible();
  const idle = await view.screenshot();
  const box = (await view.boundingBox())!;
  await app.mouse.move(box.x + box.width / 2, box.y + box.height * .87);
  await app.mouse.down();
  await expect.poll(async () => (await view.screenshot()).equals(idle)).toBe(false);
  await app.mouse.up();
  await expect.poll(async () => (await view.screenshot()).equals(idle)).toBe(true);
  await panel.locator('.gp-over .name').click();
  await panel.locator('.gp-presets button', { hasText: 'Alto in G' }).click();
  await pollEngine(app, s => s.project.channels?.find(c => c.kind === 'flute')?.flute.preset).toBe('Alto in G');
  await expect(panel.locator('.fl-bodies output')).toHaveText('G3–G6');
  await panel.getByRole('button', { name: 'Piccolo', exact: true }).click();
  await pollEngine(app, s => s.project.channels?.find(c => c.kind === 'flute')?.flute.body).toBe(3);
  await app.keyboard.press('Control+z');
  await expect(panel.locator('.fl-bodies output')).toHaveText('G3–G6');
  await app.keyboard.press('Control+z');
  await expect(panel.locator('.gp-over .name')).toHaveText('Concert Solo');
});
