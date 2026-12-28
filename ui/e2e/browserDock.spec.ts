import { centre, drag, engine, expect, MOD, pollEngine, test } from './fixtures';

test('move the Browser without switching tabs, resize from the inside and reset', async ({ app }) => {
  const tabs = app.locator('.btabs');
  const browser = app.locator('.browser').filter({ has: tabs });
  const split = app.getByRole('separator', { name: 'Browser', exact: true });
  const row = (await app.locator('.workrow').boundingBox())!;
  const right = { x: row.x + row.width - 4, y: row.y + 100 };
  const search = browser.getByRole('textbox');
  await search.fill('bass');
  await drag(app, await centre(tabs), right);
  await expect(tabs.locator('.on')).toHaveText('PROJECT');
  await expect(search).toHaveValue('bass');
  const b = (await browser.boundingBox())!;
  expect(b.x + b.width).toBeCloseTo(row.x + row.width);
  const from = await centre(split);
  expect(from.x).toBeLessThan(b.x);
  await drag(app, from, { ...from, x: from.x - 40 });
  await expect(browser).toHaveCSS('width', (b.width + 40) + 'px');
  await split.press('ArrowRight');
  await expect(browser).toHaveCSS('width', (b.width + 24) + 'px');
  await app.reload();
  await expect(browser).toHaveCSS('width', (b.width + 24) + 'px');
  expect((await browser.boundingBox())!.x).toBeCloseTo(b.x - 24);
  await app.keyboard.press(MOD + '+k');
  await app.getByRole('searchbox', { name: 'Find a command' }).fill('Reset window layout');
  await app.getByRole('option', { name: /^Reset window layout/ }).click();
  await expect(browser).toHaveCSS('width', b.width + 'px');
  expect((await browser.boundingBox())!.x).toBeCloseTo(row.x);
});

test('dock Patterns independently, drag a pattern to the Playlist and put the list back', async ({ app }) => {
  const head = app.locator('.patternSection .projectHeading');
  const panel = app.locator('.patternsPanel');
  const tabs = app.locator('.btabs');
  const row = (await app.locator('.workrow').boundingBox())!;
  const right = { x: row.x + row.width - 5, y: row.y + 100 };
  const start = await centre(head);
  await app.mouse.move(start.x, start.y);
  await app.mouse.down();
  await app.mouse.move(right.x, right.y, { steps: 6 });
  await expect(app.locator('.dockpreview')).toBeVisible();
  await app.keyboard.press('Escape');
  await app.mouse.up();
  await expect(app.locator('.dockguides')).toHaveCount(0);
  await expect(panel).toHaveCount(0);
  await drag(app, start, right);
  await expect(panel.locator('.pitem')).toHaveCount(3);
  await expect(app.locator('.projectList .pitem')).toHaveCount(0);
  expect((await panel.boundingBox())!.x).toBeGreaterThan((await centre(app.locator('.plslot'))).x);
  await tabs.getByText('LIBRARY').click();
  await app.keyboard.press('Alt+F8');
  await expect(tabs).toHaveCount(0);
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const { project } = await engine(app);
  const target = { x: grid.x + 100, y: grid.y + project.tracks.slice(0, 3).reduce((h, t) => h + t.h, 0) + 20 };
  await drag(app, await centre(panel.locator('.pitem').first()), target);
  await pollEngine(app, s => s.project.clips.filter(c => c.track === 3).map(c => c.ref)).toEqual([project.patterns[0].id]);
  await app.keyboard.press('Alt+F8');
  await drag(app, await centre(tabs), right);
  expect((await centre(panel)).x).toBeLessThan((await centre(tabs)).x);
  await drag(app, await centre(head), await centre(tabs));
  await expect(panel).toHaveCount(0);
  await expect(app.locator('.projectList .pitem')).toHaveCount(3);
});

test('a context menu move leaves the Patterns list available while browsing samples', async ({ app }) => {
  const heading = app.locator('.patternSection .projectHeading');
  await heading.click({ button: 'right' });
  await app.getByRole('menuitemcheckbox', { name: 'Dock right' }).click();
  await app.locator('.btabs').getByText('LIBRARY').click();
  await app.getByRole('textbox', { name: 'Search browser' }).fill('kick');
  await expect(app.locator('.patternsPanel .pitem')).toHaveCount(3);
  await app.getByRole('button', { name: 'Move back to Browser' }).click();
  await expect(app.locator('.projectList .pitem')).toHaveCount(3);
  await heading.click({ button: 'right' });
  await app.getByRole('menuitemcheckbox', { name: 'Dock right' }).click();
  await expect(app.locator('.patternsPanel')).toBeVisible();
  await app.reload();
  await expect(app.locator('.patternsPanel .pitem')).toHaveCount(3);
  await app.getByRole('button', { name: 'Move back to Browser' }).click();
  await expect(app.locator('.projectList .pitem')).toHaveCount(3);
});

test('Delete and Cut on sidebar controls leave the Playlist selection intact', async ({ app }) => {
  await app.locator('.patternSection .projectHeading').click({ button: 'right' });
  await app.getByRole('menuitemcheckbox', { name: 'Dock right' }).click();
  const grid = app.locator('.gridArea');
  await grid.click({ position: { x: 45, y: 25 } });
  const clips = (await engine(app)).project.clips;
  for (const control of [
    app.locator('.patternsPanel .xbtn'), app.locator('.patternsPanel .add'), app.locator('.btabs .on'),
    app.locator('.patternsPanel + .vsplit'), app.locator('.browser:not(.patternsPanel) + .vsplit'),
  ]) {
    for (const key of ['Delete', 'Backspace', MOD + '+x']) {
      await control.press(key);
      expect((await engine(app)).project.clips).toEqual(clips);
    }
  }
  // The selected clip can still be deleted from the Playlist.
  await app.evaluate(() => (document.activeElement as HTMLElement).blur());
  await app.keyboard.press('Delete');
  await pollEngine(app, s => s.project.clips.length).toBe(clips.length - 1);
});
