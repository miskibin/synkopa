import { expect, MOD, test } from './fixtures';

test.describe('UI ergonomics (#692, #693, #695)', () => {
  test('#692 Channel Rack context menu exposes Rename channel and Cut notes next to Copy/Paste', async ({ app }) => {
    await app.keyboard.press('F6');
    const rack = app.locator('.rackwin');
    await expect(rack).toBeVisible();

    const firstRow = rack.locator('.crow[data-ch]').first();
    await firstRow.click({ button: 'right' });

    const menu = app.locator('.menu');
    await expect(menu).toBeVisible();
    await expect(menu.getByRole('menuitem', { name: /Cut notes/ })).toBeVisible();
    await expect(menu.getByRole('menuitem', { name: /Copy notes/ })).toBeVisible();
    await expect(menu.getByRole('menuitem', { name: /Paste notes/ })).toBeVisible();
    await expect(menu.getByRole('menuitem', { name: 'Rename channel…' })).toBeVisible();

    // Cut notes removes notes and enables Paste notes; Undo brings them back
    await menu.getByRole('menuitem', { name: /Cut notes/ }).click();
    await firstRow.click({ button: 'right' });
    await expect(menu.getByRole('menuitem', { name: /Cut notes/ })).toBeDisabled();
    await expect(menu.getByRole('menuitem', { name: /Paste notes/ })).toBeEnabled();
    await app.keyboard.press('Escape');

    await app.keyboard.press(`${MOD}+z`);
    await firstRow.click({ button: 'right' });
    await expect(menu.getByRole('menuitem', { name: /Cut notes/ })).toBeEnabled();

    // Explicit Rename channel opens the rename input
    await menu.getByRole('menuitem', { name: 'Rename channel…' }).click();
    const input = app.locator('.menu input');
    await expect(input).toBeVisible();
    await input.fill('Punchy Kick');
    await input.press('Enter');
    await expect(firstRow).toContainText('Punchy Kick');
  });

  test('#693 toggles Playlist visibility (including at narrow widths) and allows a compact floating Channel Rack', async ({ app }) => {
    const plBtn = app.getByRole('button', { name: 'Playlist', exact: true });
    await expect(plBtn).toHaveAttribute('aria-pressed', 'true');
    await expect(app.locator('[data-playlist-backdrop]')).toBeHidden();

    // Select all clips on the Playlist, then hide Playlist and press Delete -> nothing is deleted
    await app.keyboard.press(`${MOD}+a`);
    await plBtn.click();
    await expect(plBtn).toHaveAttribute('aria-pressed', 'false');
    await expect(app.locator('[data-playlist-backdrop]')).toBeVisible();
    await app.keyboard.press('Delete');

    // F5 restores the hidden Playlist with Undo still disabled (nothing was deleted while hidden)
    await app.keyboard.press('F5');
    await expect(plBtn).toHaveAttribute('aria-pressed', 'true');
    await expect(app.locator('[data-playlist-backdrop]')).toBeHidden();
    await expect(app.locator('.undobtn')).toBeDisabled();

    // Hide again, shrink viewport to narrow width, and restore via View -> Playlist
    await plBtn.click();
    await expect(app.locator('[data-playlist-backdrop]')).toBeVisible();
    await app.setViewportSize({ width: 760, height: 640 });
    await app.locator('.menubar').getByText('View', { exact: true }).click();
    await app.getByRole('menuitemcheckbox', { name: 'Playlist', exact: true }).click();
    await expect(app.locator('[data-playlist-backdrop]')).toBeHidden();

    // Restore viewport and resize floating Channel Rack below 480x200, then close and reopen -> height stays compact
    await app.setViewportSize({ width: 1440, height: 900 });
    await app.keyboard.press('F6');
    const rack = app.locator('.rackwin');
    await expect(rack).toBeVisible();
    const grip = rack.locator('.resizer');
    const gb = (await grip.boundingBox())!;
    await app.mouse.move(gb.x + gb.width / 2, gb.y + gb.height / 2);
    await app.mouse.down();
    await app.mouse.move(gb.x - 500, gb.y - 300, { steps: 6 });
    await app.mouse.up();

    const compact = (await rack.boundingBox())!;
    expect(compact.width).toBeLessThan(480);
    expect(compact.width).toBeGreaterThanOrEqual(320);
    expect(compact.height).toBeLessThan(200);
    expect(compact.height).toBeGreaterThanOrEqual(148);

    await rack.getByRole('button', { name: 'Close (Esc)' }).click();
    await expect(rack).toBeHidden();
    await app.keyboard.press('F6');
    await expect(rack).toBeVisible();
    await app.waitForTimeout(150);
    const reopened = (await rack.boundingBox())!;
    expect(reopened.height).toBeLessThan(200);
  });

  test('#695 puts Pattern before Song Key and shows live chord readout for typing piano', async ({ app }) => {
    const patBox = (await app.locator('.patselbtn').boundingBox())!;
    const keyBox = (await app.locator('.keybadge').boundingBox())!;
    expect(patBox.x).toBeLessThan(keyBox.x);

    // Turn on typing keyboard and hold C4 (Z), D#4 (D), G4 (B), D5 (W) -> Cmadd9
    await app.keyboard.press(`${MOD}+t`);
    await expect(app.locator('[data-chord-chip]')).toBeHidden();

    await app.keyboard.down('KeyZ');
    await app.keyboard.down('KeyD');
    await app.keyboard.down('KeyB');
    await app.keyboard.down('KeyW');
    await expect(app.locator('[data-chord-chip]')).toContainText('Cmadd9');

    // Release clears it
    await app.keyboard.up('KeyW');
    await app.keyboard.up('KeyB');
    await app.keyboard.up('KeyD');
    await app.keyboard.up('KeyZ');
    await expect(app.locator('[data-chord-chip]')).toBeHidden();

    // Panic (Ctrl+H) also clears held chord
    await app.keyboard.down('KeyZ');
    await app.keyboard.down('KeyC');
    await app.keyboard.down('KeyB');
    await expect(app.locator('[data-chord-chip]')).toContainText('C');
    await app.keyboard.press(`${MOD}+h`);
    await expect(app.locator('[data-chord-chip]')).toBeHidden();
  });
});
