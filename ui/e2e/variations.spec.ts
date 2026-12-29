import { test, expect, engine, pollEngine, MOD } from './fixtures';

test('Smart Variations previews without edits and adds a separate editable pattern with one undo', async ({ app }) => {
  const before = await engine(app);
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const open = async () => {
    await app.mouse.click(grid.x + 35, grid.y + 120, { button: 'right' });
    const item = app.getByRole('menuitem', { name: 'Smart Variations…' });
    await expect(item.getByText('ALPHA', { exact: true })).toBeVisible();
    await item.click();
  };
  await open();
  const dlg = app.getByRole('dialog', { name: 'Smart Variations' });
  await expect(dlg.getByText('ALPHA', { exact: true })).toBeVisible();
  await dlg.getByRole('button', { name: 'Shadow' }).click();
  await expect(dlg.getByRole('button', { name: '-1' })).toHaveAttribute('aria-pressed', 'true');
  await expect(dlg.locator('.var-layer rect').first()).toBeVisible();
  await dlg.getByRole('button', { name: 'Preview' }).click();
  await expect(dlg.getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(dlg).toBeHidden();
  expect((await engine(app)).revision).toBe(before.revision);
  await open();
  await dlg.getByRole('button', { name: 'Arpeggio' }).click();
  await dlg.getByRole('button', { name: '+1' }).click();
  await dlg.getByRole('button', { name: 'Apply' }).click();
  await expect(dlg).toBeHidden();
  await pollEngine(app, s => s.project.tracks.length).toBe(before.project.tracks.length + 1);
  const p = (await engine(app)).project;
  expect(p.channels?.at(-1)?.name).toBe('Velvet Rhodes');
  expect(p.patterns.at(-1)?.notes.length).toBeGreaterThan(0);
  expect(p.clips.slice(0, -1)).toEqual(before.project.clips);
  expect(p.clips.at(-1)?.ref).toBe(p.patterns.at(-1)?.id);
  await app.keyboard.press(MOD + '+z');
  await pollEngine(app, s => s.project.clips).toEqual(before.project.clips);
  expect((await engine(app)).project.channels).toEqual(before.project.channels);
});

test('Smart Variations avoids guessing pitches on drums', async ({ app }) => {
  const grid = (await app.locator('.gridArea').boundingBox())!;
  await app.mouse.click(grid.x + 30, grid.y + 8, { button: 'right' });
  await app.getByRole('menuitem', { name: 'Smart Variations…' }).click();
  const dlg = app.getByRole('dialog', { name: 'Smart Variations' });
  await expect(dlg.getByText(/No clear pitches/)).toBeVisible();
  await expect(dlg.getByRole('button', { name: 'Apply' })).toBeDisabled();
});
