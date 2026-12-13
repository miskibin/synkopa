// Get free plugins: the store says plainly that its check covers whether a plugin works, not
// whether its code is safe, wherever an install button can be reached.
import { expect, test } from './fixtures';

test.describe('Plugin store', () => {
  test('a plugin shows that it is tested to work, not audited', async ({ app }) => {
    await app.locator('.strip[data-ins="1"] .nmrow').click();
    await app.getByText('Add effect', { exact: true }).click();
    await app.locator('[data-fxp-store]').click();
    const store = app.locator('[data-plugin-store]');
    await expect(store).toBeVisible();
    await store.locator('[data-store-row]').first().click();
    const note = store.locator('[data-store-trust]');
    await expect(note).toHaveText('We test that a plugin works, not its code. It runs with your permissions: install only plugins you trust.');
    await expect(store.locator('[data-store-go]')).toBeVisible();
    if (process.env.STORE_SHOT) await store.screenshot({ path: process.env.STORE_SHOT });
  });
});
