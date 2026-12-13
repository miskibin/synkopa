// "Separate process": a plugin the safety check refused runs in a process of its own instead of
// being loaded anyway; a stopped process leaves Synkopa running and its slot offers Reload.
import { engine, expect, pollEngine, test } from './fixtures';

type Mock = { __waveMock: { mockPluginStop(id: number): void } };
const ins = (id: number) => (s: Awaited<ReturnType<typeof engine>>) => s.project.inserts.find(m => m.id === id)!;

test('a crashing plugin runs in a separate process, stops there, and reloads', async ({ app }) => {
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  const n0 = ins(1)(await engine(app)).fx.length;
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search effects, presets and plugins');
  await search.fill('Crashy Vinyl');
  await search.press('Enter');
  await pollEngine(app, s => ins(1)(s).fx.length).toBe(n0 + 1);
  const added = ins(1)(await engine(app)).fx[n0];
  expect(added.plugin?.name).toBe('Crashy Vinyl');

  // refused by the safety check (the chain says so); its window has the safe answer first, next to Load anyway
  const slot = app.locator('.slot').filter({ hasText: 'Crashy Vinyl' });
  await expect(slot).toContainText('crashed a check');
  await slot.click();
  const win = app.locator(`[data-fxwin="${added.id}"]`);
  await expect(win.getByText(/crashed in Synkopa's safety check/)).toBeVisible();
  await expect(win.getByRole('button', { name: 'Load anyway' })).toBeVisible();
  const toggle = win.getByRole('button', { name: 'Separate process', exact: true });
  await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  await win.getByRole('button', { name: 'Run in a separate process' }).click();
  await pollEngine(app, s => s.fxErrors?.[added.id]).toBeUndefined();
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await expect(win.getByRole('button', { name: 'Load anyway' })).toBeHidden();
  // its own window is not shown there, and the window says so instead of offering it
  await expect(win.getByText('Window not shown')).toBeVisible();

  // its process stops: Synkopa keeps running, the slot says so and offers Reload
  await app.evaluate(id => (window as unknown as Mock).__waveMock.mockPluginStop(id), added.id);
  await expect(win.getByRole('alert')).toContainText('Synkopa kept running');
  await expect(slot).toContainText('stopped · reload in its window');
  await win.getByRole('button', { name: 'Reload' }).click();
  await pollEngine(app, s => s.fxErrors?.[added.id]).toBeUndefined();
  await expect(win.getByRole('button', { name: 'Reload' })).toBeHidden();

  // and back inside Synkopa: refused again, as before
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  await expect(win.getByRole('button', { name: 'Load anyway' })).toBeVisible();
});

test('the crash dialog offers a separate process for a plugin that was loaded when Synkopa died', async ({ page }) => {
  const suspect = { format: 'lv2', cid: 'urn:example:lv2:crashy-vinyl', name: 'Crashy Vinyl', path: '/usr/lib/lv2/crashy.lv2' };
  await page.addInitScript(s => { (window as unknown as { __waveCrashSuspects: unknown[] }).__waveCrashSuspects = [s]; }, suspect);
  await page.goto('/');
  const dialog = page.getByRole('dialog', { name: 'Synkopa did not exit cleanly last time' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Separate process' }).click();
  await expect(dialog.getByText('In a separate process')).toBeVisible();
  // Block is still offered (the crash may not have been this plugin's, or it may crash there too)
  await expect(dialog.getByRole('button', { name: 'Block' })).toBeVisible();
  expect(await page.evaluate(s => (window as unknown as { __waveMock: { pluginIsolation(w: unknown): Promise<boolean> } }).__waveMock.pluginIsolation(s), suspect)).toBe(true);
});

test('the crash dialog names the plugin the crash happened in, first, with the separate process offered', async ({ page }) => {
  const sine = { format: 'vst3', cid: 'SINE', name: 'SINE Player', path: '/Library/Audio/Plug-Ins/VST3/SINE Player.vst3' };
  const bbc = { format: 'vst3', cid: 'BBC', name: 'BBC Symphony Orchestra', path: '/Library/Audio/Plug-Ins/VST3/BBC Symphony Orchestra.vst3',
    cause: { certain: true, what: 'EXC_BAD_ACCESS (SIGSEGV)', thread: 'Work Thread 5' } };
  await page.addInitScript(s => { (window as unknown as { __waveCrashSuspects: unknown[] }).__waveCrashSuspects = s; }, [bbc, sine]);
  await page.goto('/');
  const dialog = page.getByRole('dialog', { name: 'Synkopa did not exit cleanly last time' });
  await expect(dialog.getByRole('status')).toHaveText(
    'BBC Symphony Orchestra crashed (EXC_BAD_ACCESS (SIGSEGV)) and closed Synkopa. Thread: Work Thread 5. Separate process keeps the plugin working, and a crash then stops only the plugin. The other plugins listed were loaded at the time.');
  const rows = dialog.locator('.misslist > li');
  await expect(rows.first()).toContainText('BBC Symphony Orchestra');
  await expect(rows.first()).toContainText('crashed');
  await expect(rows.nth(1)).not.toContainText('crashed');
  await expect(rows.first().getByRole('button', { name: 'Separate process' })).toHaveClass(/primary/);
  await expect(rows.nth(1).getByRole('button', { name: 'Separate process' })).not.toHaveClass(/primary/);
});
