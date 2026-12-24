import { expect, test } from './fixtures';

test('an FL palette survives a restart and can be removed', async ({ app }) => {
  const openLook = async () => {
    await app.getByRole('menuitem', { name: 'File', exact: true }).click();
    await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
    await settings.getByRole('tab', { name: 'Look' }).click();
  };
  const settings = app.getByRole('dialog', { name: 'Settings' });
  await openLook();
  const chooser = app.waitForEvent('filechooser');
  await settings.getByRole('button', { name: 'Import FL Studio palette…' }).click();
  const data = 'LightMode=0\r\nHue=64\r\nSaturation=270\r\nHighlight=14780159\r\nMute=12444487';
  await (await chooser).setFiles({ name: 'Orchid.flstheme', mimeType: 'text/plain', buffer: Buffer.from(data) });
  const card = settings.getByRole('radio', { name: 'Orchid' });
  await expect(card).toHaveAttribute('aria-checked', 'true');
  await app.reload();
  await openLook();
  await expect(card).toHaveAttribute('aria-checked', 'true');
  await settings.getByTitle('Remove Orchid').click();
  await expect(card).toHaveCount(0);
  await expect(settings.getByRole('radio', { name: 'Graphite', exact: true })).toHaveAttribute('aria-checked', 'true');
});
