import { engine, expect, test } from './fixtures';

test('the app boots into the sketch project with its main views', async ({ app }) => {
  await expect(app.getByRole('menubar')).toBeVisible();
  for (const m of ['File', 'Edit', 'View', 'Help']) await expect(app.getByRole('menuitem', { name: m })).toBeVisible();
  await expect(app.getByRole('radiogroup', { name: 'Playlist tools' })).toBeVisible();
  await expect(app.getByText('Ready', { exact: true })).toBeVisible();
  // the Playlist lists the project's tracks, the Mixer its inserts
  const s = await engine(app);
  await expect(app.locator('.lane .nm')).toHaveText(s.project.tracks.map(t => t.name));
  await expect(app.locator('.strip[data-ins]')).toHaveCount(s.project.inserts.length);
  await expect(app.getByRole('button', { name: `PATTERNS ${s.project.patterns.length}`, exact: true })).toBeVisible();
});

test('a fresh start offers the demo song, and opening it replaces the sketch', async ({ page }) => {
  await page.goto('/');
  const welcome = page.getByRole('dialog', { name: 'Make your first beat' });
  await expect(welcome).toBeVisible(); // offered once the project has opened
  await expect(welcome.getByText('Night Tram · 91 BPM')).toBeVisible();
  const sketch = await engine(page);
  await welcome.getByRole('button', { name: 'Open demo project' }).click();
  await expect(welcome).toBeHidden();
  await expect.poll(async () => (await engine(page)).project.clips.length).toBeGreaterThan(sketch.project.clips.length);
  const demo = (await engine(page)).project;
  expect(demo.bpm).toBe(91);
  await expect(page.getByRole('button', { name: `PATTERNS ${demo.patterns.length}`, exact: true })).toBeVisible();
  expect((await engine(page)).canUndo).toBe(false); // a new project starts its own history
});
