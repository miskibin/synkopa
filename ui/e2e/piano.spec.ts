// Synkopa Piano: added from the picker, played on its picture, its strings shown moving, its knobs
// and presets edited and undone.
import { expect, pollEngine, test } from './fixtures';

test('a piano is added, played on its picture and edited', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Piano' }).click();
  const view = app.locator('.gp-view');
  await expect(view).toBeVisible();
  const piano = (s: { project: { channels?: { kind: string; piano?: { preset?: string | null; lid: number } }[] } }) => s.project.channels?.find(c => c.kind === 'piano')?.piano;
  await pollEngine(app, s => piano(s as never)?.lid).toBe(100);

  const still = await view.screenshot();
  const b = (await view.boundingBox())!;
  // somewhere on the white keys, towards their front edge
  await app.mouse.move(b.x + b.width * 0.62, b.y + b.height * 0.885);
  await app.mouse.down();
  await expect.poll(async () => (await view.screenshot()).equals(still)).toBe(false);
  await app.screenshot({ path: 'e2e/.results/piano-key.png' });
  await app.mouse.up();

  await app.locator('.gp-over .name').click();
  await app.locator('.gp-presets button', { hasText: 'Open Strings' }).click();
  await pollEngine(app, s => piano(s as never)?.preset).toBe('Open Strings');
  await app.mouse.move(b.x + b.width * 0.5, b.y + b.height * 0.885);
  for (const x of [0.5, 0.56, 0.62, 0.68]) { await app.mouse.move(b.x + b.width * x, b.y + b.height * 0.885); await app.mouse.down(); await app.waitForTimeout(120); await app.mouse.up(); }
  await app.screenshot({ path: 'e2e/.results/piano-pedal.png' });

  const lid = app.locator('.gp-knobs .knob').nth(7), k = (await lid.boundingBox())!;
  await app.mouse.move(k.x + k.width / 2, k.y + 22);
  await app.mouse.wheel(0, 120);
  await pollEngine(app, s => piano(s as never)?.preset ?? null).toBe(null);
  await app.keyboard.press('Control+z');
  await pollEngine(app, s => piano(s as never)?.preset).toBe('Open Strings');
});
