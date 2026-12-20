import { expect, pollEngine, test } from './fixtures';

test('Keys effects follow the instrument and reset to its preset', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  await app.locator('.addch').click();
  await app.locator('.ctxmenu').getByText(/Synkopa Instruments/).first().click();
  const effects = app.locator('.keysknobs .ksec').filter({ hasText: 'Effects' });
  await expect(effects.locator('.val')).toHaveText(['13 %', '10 %', '0 %']);
  await app.locator('.kstepbtn').last().click();
  await expect(effects.locator('.val')).toHaveText(['17 %', '26 %', '0 %']);
  const space = effects.locator('.dial').first();
  const value = () => pollEngine(app, s => {
    const ch = s.project.channels?.find(c => c.kind === 'keys');
    return ch?.kind === 'keys' ? ch.keys.space : undefined;
  });
  await space.hover();
  await app.mouse.wheel(0, -100);
  await value().toBeGreaterThan(17);
  await space.click({ modifiers: ['Alt'] });
  await value().toBe(17);
  await space.click({ button: 'right' });
  await app.getByRole('menuitem', { name: /Automate on the playlist/i }).click();
  await pollEngine(app, s => s.project.automations?.some(a => a.target.kind === 'keys' && a.target.param === 'space')).toBe(true);
});
