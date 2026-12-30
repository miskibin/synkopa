import type { Page } from '@playwright/test';
import { centre, engine, expect, pollEngine, test } from './fixtures';

// A Browser sample plays when it is pressed. Putting it in the song ends that, and so do the ■ beside
// its waveform, Stop and Play.
const sounds = (app: Page) => app.evaluate(() => !!(window as unknown as { __waveMock: { preview: unknown } }).__waveMock.preview);
/** Previews last as long as a song: only a stop ends them. */
const longPreviews = (app: Page) => app.evaluate(() => {
  const m = (window as unknown as { __waveMock: { previewFile(p: string): Promise<{ secs: number }>; preview: { dur: number } } }).__waveMock;
  const was = m.previewFile.bind(m);
  m.previewFile = async p => { const w = await was(p); m.preview.dur = 200; return { ...w, secs: 200 }; };
});

test('a dragged sample goes quiet when it lands; the status line, Stop and Play end a preview', async ({ app }, testInfo) => {
  await longPreviews(app);
  const browser = app.locator('.browser'), line = app.locator('.tbstatus .pvline');
  await browser.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  await browser.getByRole('textbox', { name: 'Search browser' }).fill('kick');
  const row = browser.locator('.fitem').first();
  await expect(row).toBeVisible();

  const from = await centre(row), lane = (await app.locator('[data-track-header="3"]').boundingBox())!;
  const clips = (await engine(app)).project.clips.length;
  await app.mouse.move(from.x, from.y);
  await app.mouse.down();
  await expect(line).toBeVisible();
  await app.mouse.move(lane.x + lane.width + 300, lane.y + lane.height / 2, { steps: 8 });
  expect(await sounds(app)).toBe(true);
  await app.mouse.up();
  await pollEngine(app, s => s.project.clips.length).toBe(clips + 1);
  await expect.poll(() => sounds(app)).toBe(false);
  await expect(line).toBeHidden();

  await row.click();
  await expect(line).toBeVisible();
  await app.locator('.toolbar').screenshot({ path: testInfo.outputPath('preview-stop.png') });
  await line.getByRole('button', { name: 'Stop the preview' }).click();
  await expect.poll(() => sounds(app)).toBe(false);

  await row.click();
  await expect(line).toBeVisible();
  await app.locator('.tport button').nth(1).click();
  await expect.poll(() => sounds(app)).toBe(false);

  await row.click();
  await expect(line).toBeVisible();
  await app.locator('[data-act="play"]').click();
  await expect.poll(() => sounds(app)).toBe(false);
  await expect(app.locator('[data-act="play"]')).toHaveClass(/(^| )play( |$)/);
});
