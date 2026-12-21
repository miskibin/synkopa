import { expect, test } from './fixtures';

test('LFO rate uses the studio choices and returns focus after keyboard selection', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  await app.locator('.crow .miniknob').nth(1).click({ button: 'right' });
  await app.getByText('Create LFO automation', { exact: false }).first().click();
  const rate = app.getByRole('combobox', { name: 'Rate' });
  await expect(rate).not.toHaveCSS('background-image', 'none');
  const initial = await rate.inputValue();
  await rate.click();
  await expect(app.locator('.menu.selpop')).toBeVisible();
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Enter');
  await expect(rate).not.toHaveValue(initial);
  await expect(rate).toBeFocused();
});
