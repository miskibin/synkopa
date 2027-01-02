import type { Page } from '@playwright/test';
import { boxStays, centre, drag, expect, pollEngine, test } from './fixtures';

async function add(app: Page, name: string) {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa ' + name }).click();
}

test('Flute and Guitar keep independent positions, Functions pages and focus', async ({ app }) => {
  await add(app, 'Flute');
  const flute = app.locator('.chanwin:has(.fl-panel)'), guitar = app.locator('.chanwin:has(.gt-panel)');
  await expect(flute).toBeVisible();
  const original = (await flute.boundingBox())!;
  await add(app, 'Guitar');
  await expect(guitar).toBeVisible();
  await boxStays(flute, original);
  const from = await centre(guitar.locator('.winhd .title'));
  await drag(app, from, { x: from.x + 120, y: from.y + 150 });
  const moved = (await guitar.boundingBox())!;
  expect(moved.y).toBeGreaterThan(original.y + 100);
  await boxStays(flute, original);
  await flute.locator('[data-func-gear]').click();
  await expect(flute.locator('.fnpage')).toBeVisible();
  await expect(guitar.locator('.gt-panel')).toBeVisible();
  await app.keyboard.press('F5');
  await expect(flute).toBeHidden();
  await expect(guitar).toBeHidden();
  await app.keyboard.press('F5');
  await expect(flute.locator('.fnpage')).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(flute).toHaveCount(0);
  await boxStays(guitar, moved);
  await guitar.locator('.closebtn').click();
  await expect(guitar).toHaveCount(0);
});

test('two Flute channels keep separate edits and closing one leaves the other open', async ({ app }) => {
  await add(app, 'Flute');
  const flutes = app.locator('.chanwin:has(.fl-panel)');
  await flutes.first().getByRole('button', { name: 'Piccolo', exact: true }).click();
  await add(app, 'Flute');
  await expect(flutes).toHaveCount(2);
  await pollEngine(app, s => s.project.channels?.flatMap(c => c.kind === 'flute' ? [c.flute.body] : [])).toEqual([3, 0]);
  await flutes.first().locator('.closebtn').click();
  await expect(flutes).toHaveCount(1);
  await expect(flutes.getByRole('button', { name: 'Piccolo', exact: true })).toHaveAttribute('aria-pressed', 'false');
});

test('opening instruments from a docked rack keeps the previous window visible', async ({ app }) => {
  for (const name of ['Flute', 'Guitar']) {
    await add(app, name);
    await app.locator('.chanwin .closebtn').click();
  }
  await app.keyboard.press('F6');
  const rack = app.locator('.rackwin');
  await rack.getByRole('button', { name: /^Dock on the left/ }).click();
  for (const name of ['Flute', 'Guitar']) await rack.locator('.cname', { hasText: name }).click();
  await expect(app.locator('.fl-panel')).toBeVisible();
  await expect(app.locator('.gt-panel')).toBeVisible();
  await rack.locator('.cname', { hasText: 'Guitar' }).click();
  await expect(app.locator('.gt-panel')).toHaveCount(0);
  await expect(app.locator('.fl-panel')).toBeVisible();
});
