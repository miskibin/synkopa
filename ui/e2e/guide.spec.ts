// The guided start from a fresh profile: pick Trap, let the guide fill the drums, write the 808
// by clicking its hinted steps in the real Channel Rack, then draw a melody that the guide keeps
// in the key and inside the four-bar loop.
import { test as base, type Page } from '@playwright/test';
import { centre, engine, expect } from './fixtures';

const C_MINOR = new Set([0, 2, 3, 5, 7, 8, 10]);
const notesOf = async (page: Page, name: string, ch?: number) =>
  (await engine(page)).project.patterns.find(p => p.name === name)!.notes.filter(n => ch == null || n.ch === ch);
/** The largest canvas in `scope`: the editor's grid (the others are rulers and lanes). */
const gridBox = (page: Page, scope: string) => page.locator(`${scope} canvas`).evaluateAll(cs =>
  cs.map(c => c.getBoundingClientRect()).map(r => ({ x: r.x, y: r.y, w: r.width, h: r.height })).sort((a, b) => b.w * b.h - a.w * a.h)[0]);

base('guided Trap: fill the drums, click the four 808 steps, draw a melody that keeps to C minor and the loop', async ({ page }) => {
  base.setTimeout(120_000); // the first page load compiles the app
  await page.goto('/');
  await expect(page.getByRole('dialog', { name: 'Make your first beat' })).toBeVisible({ timeout: 60_000 });
  await page.getByTestId('guide-genre-trap').click();
  const coach = page.locator('.gcoach');
  await expect(coach.getByRole('heading', { name: 'Drums' })).toBeVisible();
  await coach.getByRole('button', { name: 'Fill the beat for me' }).click();

  // the fill leaves the 808 to the user: its task is the one still open
  const ch808 = (await engine(page)).project.channels!.find(c => c.name === '808')!.id;
  await expect.poll(async () => (await notesOf(page, 'Drums')).length).toBeGreaterThan(0);
  expect(await notesOf(page, 'Drums', ch808)).toEqual([]);
  await expect(coach.locator('.gtasks li.cur')).toContainText('808');

  // its steps are clicked on the rack's grid, across both bars of the loop
  const grid = await gridBox(page, '.gwork');
  const row = await centre(page.locator('.gwork').getByRole('button', { name: 'Select 808' }));
  const cw = await page.evaluate(async url => (await import(/* @vite-ignore */ url)).stepW() as number, '/src/state/pattern.ts');
  const gap = await page.evaluate(async url => (await import(/* @vite-ignore */ url)).BEAT_GAP as number, '/src/lib/pattern.ts');
  for (const st of [0, 9, 16, 30]) await page.mouse.click(grid.x + st * cw + Math.floor(st / 4) * gap + cw / 2, row.y);
  await expect.poll(async () => (await notesOf(page, 'Drums', ch808)).map(n => n.step).sort((a, b) => a - b)).toEqual([0, 9, 16, 30]);
  await expect(coach.locator('.gtasks li', { hasText: '808' })).toHaveClass(/done/);

  await page.getByTestId('guide-next').click();
  await expect(coach.getByRole('heading', { name: 'Melody' })).toBeVisible();
  await expect(coach).toContainText('Added for you: Pad Dark');
  await expect(coach).toContainText('Guide mode only: notes snap to C minor and stay inside the 4-bar loop');

  // a diagonal of clicks crosses every row, in key or not (a click that lands on a note just
  // written grabs it instead, so not every click adds one), and one goes to the loop's far end
  const roll = await gridBox(page, '.gwork');
  for (let i = 0; i < 12; i++) await page.mouse.click(roll.x + 120 + i * 45, roll.y + 120 + i * 9);
  await page.mouse.click(roll.x + roll.w - 20, roll.y + 200);
  await expect.poll(async () => (await notesOf(page, 'Melody')).length).toBeGreaterThanOrEqual(8);
  for (const n of await notesOf(page, 'Melody')) {
    expect(C_MINOR.has(((n.p ?? 60) % 12 + 12) % 12), `pitch ${n.p}`).toBe(true);
    expect(n.step + n.len).toBeLessThanOrEqual(64);
  }
});
