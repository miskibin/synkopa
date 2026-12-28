import { expect, MOD, test } from './fixtures';

test('Ctrl+F opens the Library and focuses sample search', async ({ app }) => {
  const browser = app.locator('.browser');
  const search = browser.getByRole('textbox', { name: 'Search browser' });
  const shortcut = `${MOD}+f`;

  await app.keyboard.press('Alt+F8');
  await expect(browser).toBeHidden();
  await app.keyboard.press(shortcut);
  await expect(search).toBeFocused();
  await app.keyboard.type('snare');
  await expect(browser.locator('.fitem').first()).toBeVisible();

  await app.keyboard.press('ArrowDown');
  await expect(browser.locator('.library .scroll')).toBeFocused();
  await app.keyboard.press(shortcut);
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('snare');

  await browser.getByRole('button', { name: 'PROJECT', exact: true }).click();
  await expect(search).toBeVisible();
  await app.keyboard.press(shortcut);
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('snare');

  await app.locator('.mixhd').dblclick({ position: { x: 700, y: 12 } });
  await expect(app.locator('.mixview')).toBeVisible();
  await app.keyboard.press(shortcut);
  await expect(search).toBeFocused();
  await expect(app.locator('.mixview')).toBeHidden();
});

test('Library collapse all closes the tree, clears search and remembers the closed groups', async ({ app }, testInfo) => {
  const browser = app.locator('.browser');
  await browser.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  const search = browser.getByRole('textbox', { name: 'Search browser' });
  const collapse = browser.getByRole('button', { name: 'Collapse all (clears search and filters)' });
  const std = browser.locator('.bhead.tog').filter({ hasText: 'Standard library' });
  const folders = browser.locator('.bhead.tog').filter({ hasText: 'FOLDERS' });

  const folder = browser.locator('.folder').first();
  await folder.click();
  await expect(folder).toHaveAttribute('aria-expanded', 'true');
  await expect(browser.locator('.grow').first()).toBeVisible();
  const group = browser.locator('.grow').first();
  if (await group.getAttribute('aria-expanded') === 'false') await group.click();
  await expect(group).toHaveAttribute('aria-expanded', 'true');

  await search.fill('snare');
  await expect(browser.locator('.fitem').first()).toBeVisible();
  await browser.screenshot({ path: testInfo.outputPath('library-before.png') });

  await collapse.click();
  await expect(search).toHaveValue('');
  await expect(std).toHaveAttribute('aria-expanded', 'false');
  await expect(folders).toHaveAttribute('aria-expanded', 'false');
  await expect(browser.locator('.fitem')).toHaveCount(0);
  await expect(browser.locator('.library .scroll')).toHaveJSProperty('scrollTop', 0);
  await browser.screenshot({ path: testInfo.outputPath('library-after.png') });

  // Reopening a parent must not restore its previously expanded children.
  await std.click();
  await expect(browser.locator('.grow').first()).toBeVisible();
  await expect(browser.locator('.grow[aria-expanded="true"]')).toHaveCount(0);
  await folders.click();
  await expect(folder).toHaveAttribute('aria-expanded', 'false');
  await collapse.focus();
  await app.keyboard.press('Enter');
  await expect(std).toHaveAttribute('aria-expanded', 'false');
  await expect(folders).toHaveAttribute('aria-expanded', 'false');

  // A new search still opens matches, independently of the collapsed browsing state.
  await search.fill('snare');
  await expect(browser.locator('.fitem').first()).toBeVisible();
  await search.fill('');
  await expect(std).toHaveAttribute('aria-expanded', 'false');
});

test('a kit the open song misses sounds of is offered without turning on downloads', async ({ app }) => {
  const browser = app.locator('.browser');
  await browser.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  const drums = browser.locator('.kit').filter({ hasText: 'Synkopa Drums' });
  await expect(browser.getByRole('button', { name: 'Customize browser' })).toBeVisible();
  await expect(drums).toHaveCount(0);
  await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    const path = 'lib:wave-drums/kick.flac';
    // a song saved where the kit was installed, opened here
    mock['p'].sources[0].path = path;
    const piano = `lib:${mock['kits'].find(k => k.name === 'Upright Piano')!.id}/a.flac`;
    mock['p'].sources[1].path = piano;
    mock.simulateMovedFiles({ [path]: [], [piano]: [] });
  });
  await expect(drums.getByRole('button', { name: 'Install', exact: true })).toBeVisible();
  // an instrument's kit is offered once, also with its own section open
  const upright = browser.locator('.kit').filter({ hasText: 'Upright Piano' });
  await expect(upright).toHaveCount(1);
  await browser.getByRole('button', { name: 'Customize browser' }).click();
  await app.locator('.mi').filter({ hasText: 'Instrument samples' }).click();
  await browser.getByRole('button', { name: 'Instrument samples', exact: true }).click();
  await expect(browser.locator('.kit')).not.toHaveCount(2);
  await expect(upright).toHaveCount(1);
});

test('Instrument samples stay behind one disclosure, including after a kit is installed', async ({ app }) => {
  // reloading the app costs a second cold page load, which can take 20 s+ on a CI runner
  test.slow();
  const browser = app.locator('.browser');
  await browser.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  const section = browser.getByRole('button', { name: 'Instrument samples', exact: true });
  const upright = browser.locator('.kit').filter({ hasText: 'Upright Piano' });
  await expect(section).toHaveCount(0);
  await expect(browser.locator('.bmore')).toHaveCount(0);
  for (const name of ['Instrument samples', 'More sounds to download']) {
    await browser.getByRole('button', { name: 'Customize browser' }).click();
    await app.locator('.mi').filter({ hasText: name }).click();
  }
  await expect(section).toHaveAttribute('aria-expanded', 'false');
  await browser.getByRole('button', { name: 'More sounds to download' }).click();
  await expect(browser.getByText('Synkopa Drums', { exact: true })).toBeVisible();
  await expect(upright).toHaveCount(0);

  await section.click();
  await upright.getByRole('button', { name: 'Install', exact: true }).click();
  await expect(upright.locator('.top')).toHaveAttribute('aria-expanded', 'false');
  await upright.locator('.top').click();
  await expect(upright.locator('.fitem').first()).toBeVisible();
  await section.click();
  const search = browser.getByRole('textbox', { name: 'Search browser' });
  await search.fill('Kick');
  await expect(browser.locator('.fitem').first()).toBeVisible();
  await expect(upright).toHaveCount(0);
  await section.click();
  await expect(upright).toBeVisible();
  await app.reload();
  await browser.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  await expect(section).toHaveAttribute('aria-expanded', 'true');
  await expect(upright).toBeVisible();
});

test('Project shares one search with Library and Plugins, with a current-tab option', async ({ app }) => {
  const panel = app.locator('.browser');
  const search = panel.getByRole('textbox', { name: 'Search browser' });
  await expect(panel.locator('.btabs button')).toHaveText(['PROJECT', 'LIBRARY', 'PLUGINS']);
  await expect(panel.getByRole('button', { name: /Import$/ })).toHaveCount(1);
  const patterns = panel.locator('.projectHeading').first();
  await patterns.click();
  await expect(panel.locator('.pitem')).toHaveCount(0);
  await search.fill('bass');
  await expect(panel.locator('.pitem')).toHaveText(/Bass/);
  await expect(panel.locator('.library .fitem').first()).toBeVisible();
  await expect(panel.locator('.plugtab .fitem').first()).toBeVisible();
  await panel.getByRole('button', { name: 'Customize browser' }).click();
  await app.locator('.mi').filter({ hasText: 'Search all tabs' }).click();
  await expect(panel.locator('.plugtab')).toHaveCount(0);
  await panel.getByRole('button', { name: 'LIBRARY', exact: true }).click();
  await expect(search).toHaveValue('bass');
  await expect(panel.locator('.library .fitem').first()).toBeVisible();
  await search.press('Escape');
  await panel.getByRole('button', { name: 'PROJECT', exact: true }).click();
  await expect(patterns).toHaveAttribute('aria-expanded', 'false');
  await panel.getByRole('button', { name: /New$/ }).click();
  await expect(patterns).toHaveAttribute('aria-expanded', 'true');
});
