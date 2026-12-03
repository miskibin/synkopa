import { expect, test } from './fixtures';

test('a Music Box window keeps its root-note knob inside the header, like pan and volume', async ({ app }) => {
  await app.keyboard.press('F6');
  await app.getByText('Channel', { exact: true }).last().click();
  await app.locator('.menu').getByText('Music Box').first().click();
  const head = app.locator('.chanwin').last().locator('.winhd').first();
  await expect(head.locator('.knob')).toHaveCount(3);
  // all three are the header's small knobs: none hangs under the title bar
  await expect(head.locator('.knob.hd')).toHaveCount(3);
  await expect(head.getByText('ROOT', { exact: true })).toBeVisible();
  const bar = (await head.boundingBox())!;
  for (const k of await head.locator('.knob').all()) {
    const b = (await k.boundingBox())!;
    expect(b.y).toBeGreaterThanOrEqual(bar.y);
    expect(b.y + b.height).toBeLessThanOrEqual(bar.y + bar.height);
  }
});
