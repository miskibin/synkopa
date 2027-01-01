import { engine, expect, MOD, pollEngine, test } from './fixtures';

test('Settings tabs start at the top after a pointer or keyboard switch', async ({ app }) => {
  await app.setViewportSize({ width: 960, height: 600 });
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  const panel = settings.getByRole('tabpanel');
  const audio = settings.getByRole('tab', { name: 'Audio' });
  const look = settings.getByRole('tab', { name: 'Look' });
  const scrollTop = () => panel.evaluate(el => el.scrollTop);
  await expect(settings.getByRole('button', { name: 'Open demo project' })).toHaveCount(0);
  await audio.click();
  await panel.focus();
  await panel.press('End');
  await expect.poll(scrollTop).toBeGreaterThan(0);
  await look.click();
  await expect(panel).toHaveAccessibleName('Look');
  await expect.poll(scrollTop).toBe(0);

  await panel.focus();
  await panel.press('End');
  await expect.poll(scrollTop).toBeGreaterThan(0);
  await look.press('ArrowDown');
  await expect(audio).toBeFocused();
  await expect(panel).toHaveAccessibleName('Audio');
  await expect.poll(scrollTop).toBe(0);
});

test('File opens the demo only after confirming unsaved changes', async ({ app }) => {
  const original = (await engine(app)).project;
  await app.keyboard.press(`${MOD}+k`);
  const palette = app.getByRole('dialog', { name: 'Find a command' });
  await palette.getByRole('searchbox').fill('add a bar');
  await palette.getByRole('searchbox').press('Enter');
  await pollEngine(app, s => s.project.patterns[0].len).toBe(original.patterns[0].len + 4);
  const openDemo = async () => {
    await app.getByRole('menuitem', { name: 'File', exact: true }).click();
    await app.getByRole('menuitem', { name: 'Open recent', exact: true }).hover();
    await app.getByRole('menuitem', { name: 'Night Tram', exact: true }).click();
    await expect(app.getByText(/Save before opening the demo project/)).toBeVisible();
  };
  await openDemo();
  await app.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(app.getByText('Unsaved changes', { exact: true })).toBeHidden();
  expect((await engine(app)).project.patterns[0].len).toBe(original.patterns[0].len + 4);

  await openDemo();
  await app.getByRole('button', { name: "Don't save", exact: true }).click();
  await pollEngine(app, s => s.project.bpm).toBe(91);
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Open recent', exact: true }).hover();
  await app.getByRole('menuitem', { name: 'OBSIDIAN 2093', exact: true }).click();
  await pollEngine(app, s => s.project.bpm).toBe(136);
});

test('Plugin settings remember an extra search folder across tab switches and remove it', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const dialog = app.getByRole('dialog', { name: 'Settings' });
  const plugins = dialog.getByRole('tab', { name: 'Plugins', exact: true });
  await plugins.click();
  const find = dialog.getByRole('button', { name: 'Find installed plugins' });
  const search = dialog.getByRole('searchbox');
  await search.fill('Xfer');
  await expect(dialog.getByText('Serum', { exact: true })).toBeVisible();
  await expect(dialog.getByText('Pro-Q 3', { exact: true })).toHaveCount(0);
  await search.fill('not-a-plugin-name');
  await expect(dialog.getByRole('status')).toHaveText('No matching plugins.');
  await search.fill('');
  await expect(dialog.getByText('Pro-Q 3', { exact: true })).toBeVisible();
  await find.click();
  await expect(find).toBeEnabled();
  await dialog.getByText('VST3 search folders').click();
  await dialog.getByRole('button', { name: 'Add folder…' }).click();
  await expect(dialog.getByRole('button', { name: /^Remove folder/ })).toHaveCount(1);
  await dialog.getByRole('tab', { name: 'General' }).click();
  await plugins.click();
  await dialog.getByText('VST3 search folders').click();
  await dialog.getByRole('button', { name: /^Remove folder/ }).click();
  await expect(dialog.getByRole('button', { name: /^Remove folder/ })).toHaveCount(0);
  await expect(find).toBeEnabled();
});

test('Plugin settings explain skipped plugins and retry only the selected module', async ({ app }) => {
  await app.evaluate(() => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    mock.scanProblems = [
      { format: 'vst3', path: 'C:\\VST3\\Recoverable Synth.vst3', blocked: true },
      { format: 'clap', path: 'C:\\CLAP\\Broken Effect.clap', blocked: false, reason: 'Missing a plugin dependency' },
    ];
  });
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const dialog = app.getByRole('dialog', { name: 'Settings' });
  await dialog.getByRole('tab', { name: 'Plugins', exact: true }).click();
  await dialog.getByText('Scan problems (2)', { exact: true }).click();
  await expect(dialog.getByText('Missing a plugin dependency')).toBeVisible();
  await dialog.getByRole('button', { name: 'Find installed plugins' }).click();
  await expect(dialog.getByText('Scan problems (2)', { exact: true })).toBeVisible();
  await dialog.getByText('Scan problems (2)', { exact: true }).click();
  await dialog.getByRole('button', { name: 'Retry scan for Recoverable Synth.vst3' }).click();
  await expect(dialog.getByText('Recoverable Synth.vst3 is now available.')).toBeVisible();
  await expect(dialog.getByText('Scan problems (1)', { exact: true })).toBeVisible();
  await expect(dialog.getByText('Missing a plugin dependency')).toBeVisible();
  await expect(dialog.getByText('Recoverable Synth', { exact: true })).toBeVisible();
});

test('Audio settings remember each driver and the offset measured with it', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const dialog = app.getByRole('dialog', { name: 'Settings' });
  await dialog.getByRole('tab', { name: 'Audio' }).click();
  const driver = dialog.getByRole('combobox', { name: 'Driver' }), buffer = dialog.getByRole('combobox', { name: 'Buffer' });
  const offset = dialog.getByRole('spinbutton');
  const unknown = dialog.getByText('Not measured for this driver, device and buffer yet');
  await expect(unknown).toBeVisible();
  await buffer.selectOption('512');
  await expect(buffer).toBeEnabled();
  await dialog.getByRole('button', { name: 'Measure latency' }).click();
  // nothing may change under a running measurement
  await expect(driver).toBeDisabled();
  await expect(buffer).toBeDisabled();
  await expect(offset).toHaveValue('4.5');
  await expect(dialog.getByText(/offset set to 4.5 ms/)).toBeVisible();

  await driver.selectOption('asio');
  await expect(unknown).toBeVisible();
  await expect(offset).toHaveValue('0');
  await expect(buffer).toHaveValue('');
  await buffer.selectOption('128');
  await expect(buffer).toBeEnabled();
  await offset.fill('2');
  await offset.press('Enter');
  await expect(unknown).toBeHidden();
  await buffer.selectOption('256');
  await expect(dialog.getByText(/Set at another buffer/)).toBeVisible();
  await expect(offset).toHaveValue('2');

  await driver.selectOption('wasapi');
  await expect(buffer).toHaveValue('512');
  await expect(offset).toHaveValue('4.5');
  await driver.selectOption('asio');
  await expect(buffer).toHaveValue('256');
});

test('Audio keeps an explicit output when the device list reloads', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  const audio = settings.getByRole('tab', { name: 'Audio' });
  await audio.click();
  const output = settings.getByRole('combobox', { name: 'Output', exact: true });
  const device = 'Słuchawki (USB Audio)';
  await output.selectOption('');
  await expect(output).toBeEnabled();
  await expect(output).toHaveValue('');
  await output.selectOption(device);
  await expect(output).toBeEnabled();
  await expect(output).toHaveValue(device);
  await settings.getByRole('combobox', { name: 'Input', exact: true }).selectOption('Line In (Realtek)');
  await expect(output).toBeEnabled();
  await settings.getByRole('tab', { name: 'Look' }).click();
  await audio.click();
  await expect(output.locator('option')).toHaveCount(3);
  await expect(settings.getByRole('combobox', { name: 'Input', exact: true })).toHaveValue('Line In (Realtek)');
  await expect(output).toHaveValue(device);
  await output.selectOption('');
  await expect(output).toBeEnabled();
  await expect(output).toHaveValue('');
});

test('Audio lists every ASIO driver and keeps the chosen one', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  const audio = settings.getByRole('tab', { name: 'Audio' });
  await audio.click();
  await settings.getByRole('combobox', { name: 'Driver', exact: true }).selectOption('asio');
  const output = settings.getByRole('combobox', { name: 'Output', exact: true });
  await expect(output.locator('option')).toHaveText(['Default', 'Focusrite USB ASIO', 'Realtek ASIO']);
  await expect(output).toBeEnabled();
  await output.selectOption('Realtek ASIO');
  await expect(output).toBeEnabled();
  await settings.getByRole('tab', { name: 'Look' }).click();
  await audio.click();
  await expect(output.locator('option')).toHaveCount(3);
  await expect(output).toHaveValue('Realtek ASIO');
});

test('Look: the interface font changes at once, and a font that is not there changes nothing', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  await settings.getByRole('tab', { name: 'Look' }).click();
  const font = settings.getByRole('combobox', { name: 'Font', exact: true });
  const family = () => app.locator('.app').first().evaluate(el => getComputedStyle(el).fontFamily);
  const geist = await family();
  await font.selectOption('system-ui');
  await expect.poll(family).toMatch(/^system-ui/);
  await font.selectOption({ label: 'Other…' });
  const name = settings.getByRole('textbox', { name: 'Font name' });
  await name.fill('No Such Font 123');
  await name.press('Enter');
  await expect(settings.getByRole('alert')).toContainText('No Such Font 123');
  await expect.poll(family).toMatch(/^system-ui/);
  await font.selectOption({ label: 'Geist' });
  await expect(name).toHaveCount(0);
  await expect.poll(family).toBe(geist);
});
