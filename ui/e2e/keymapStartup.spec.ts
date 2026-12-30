// Settings that carry a habit over (#723, #694): moving the shortcuts used every session, what a
// start of the app and File → New project begin with, and how many effect slots the Mixer shows.
import { expect as baseExpect, test as base } from '@playwright/test';
import { engine, expect, MOD, pollEngine, test } from './fixtures';

const openKeyboard = async (app: import('@playwright/test').Page) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  await settings.getByRole('tab', { name: 'Keyboard' }).click();
  return settings;
};

test('a shortcut moves to a new key, keeps its rules there, and is kept after a restart', async ({ app }) => {
  // reloading the app costs a second cold page load, which can take 20 s+ on a CI runner
  test.slow();
  const settings = await openKeyboard(app);
  const note = settings.getByRole('status');
  // Play / stop → K
  await settings.getByRole('button', { name: 'Change the key of Play / stop' }).click();
  await expect(settings.getByRole('button', { name: 'Change the key of Play / stop' })).toHaveText('Press a key…');
  await app.keyboard.press('k');
  await expect(settings.getByRole('button', { name: 'Change the key of Play / stop' })).toHaveText('K');
  await expect(note).toHaveText('Play / stop: K');
  // Esc while listening cancels, and the dialog stays open
  await settings.getByRole('button', { name: 'Change the key of Record' }).click();
  await app.keyboard.press('Escape');
  await expect(settings).toBeVisible();
  await expect(settings.getByRole('button', { name: 'Change the key of Record' })).toHaveText('R');
  // a key Synkopa keeps for itself is refused, with the reason
  await settings.getByRole('button', { name: 'Change the key of Record' }).click();
  await app.keyboard.press('ArrowLeft');
  await expect(note).toHaveText('← keeps its own meaning in Synkopa and cannot be assigned');
  await expect(settings.getByRole('button', { name: 'Change the key of Record' })).toHaveText('R');
  // a key another command has moves over, and says which command lost it
  await settings.getByRole('button', { name: 'Change the key of Metronome' }).click();
  await app.keyboard.press(`${MOD}+z`);
  await expect(note).toHaveText('Ctrl+Z moved from Undo to Metronome: Undo has no key now');
  await expect(settings.getByRole('button', { name: 'Change the key of Undo' })).toHaveText('No key');
  await settings.getByRole('button', { name: 'Close' }).click();
  await expect(settings).toBeHidden();

  // K plays and stops; Space does nothing now
  const play = app.locator('[data-act="play"]');
  await app.keyboard.press('Space');
  await app.waitForTimeout(300);
  await expect(play).not.toHaveClass(/(^| )play( |$)/);
  await app.keyboard.press('k');
  await expect(play).toHaveClass(/(^| )play( |$)/);
  await app.keyboard.press('k');
  await expect(play).not.toHaveClass(/(^| )play( |$)/);
  // Ctrl+Z is the metronome now
  const metro = (await engine(app)).transport.metro;
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.transport.metro).toBe(!metro);
  // the menus show the keys as they are now
  await app.getByRole('menuitem', { name: 'Edit', exact: true }).click();
  await expect(app.getByRole('menuitem', { name: /^Undo(:.*)?$/ }).locator('.kbd')).toHaveText('');
  await app.keyboard.press('Escape');
  // and so does Help
  await app.keyboard.press('?');
  const help = app.getByRole('dialog', { name: 'Keyboard shortcuts' });
  await expect(help.locator('.helplist .sc', { hasText: 'Metronome' })).toHaveText(/^Metronome\W*Ctrl\W*Z$/);
  await expect(help.locator('.helplist .sc', { hasText: 'Play / Stop' })).toHaveText(/^Play \/ Stop\W*K$/);
  await app.keyboard.press('Escape');
  await expect(help).toBeHidden();

  // kept across a restart
  await app.reload();
  await expect(app.getByRole('menuitem', { name: 'File', exact: true })).toBeVisible();
  const again = await openKeyboard(app);
  await expect(again.getByRole('button', { name: 'Change the key of Play / stop' })).toHaveText('K');
  await expect(again.getByRole('button', { name: 'Change the key of Metronome' })).toHaveText('Ctrl+Z');
  await again.getByRole('button', { name: 'Reset all shortcuts' }).click();
  await expect(again.getByRole('button', { name: 'Change the key of Play / stop' })).toHaveText('Space');
  await expect(again.getByRole('button', { name: 'Change the key of Undo' })).toHaveText('Ctrl+Z');
});

test('the Mixer shows as many effect slots as Settings asks, and an empty one adds an effect', async ({ app }) => {
  await app.getByRole('menuitem', { name: 'File', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = app.getByRole('dialog', { name: 'Settings' });
  await settings.getByRole('combobox', { name: 'Effect slots in the Mixer' }).selectOption('8');
  await settings.getByRole('button', { name: 'Close' }).click();
  const chain = app.locator('.fxchain');
  const ins = Number(await chain.getAttribute('data-ins'));
  const used = (await engine(app)).project.inserts.find(m => m.id === ins)!.fx.length;
  await expect(chain.locator('[data-empty-slot]')).toHaveCount(Math.max(1, 8 - used));
  // the numbers carry on after the effects, up to 8
  await expect(chain.locator('[data-empty-slot]').last().locator('.n')).toHaveText(String(Math.max(used + 1, 8)));
  // the numbers can be seen, not only read
  const num = chain.locator('[data-empty-slot]').last().locator('.n');
  await expect(num).toBeVisible();
  expect(Number(await num.evaluate(el => getComputedStyle(el).opacity))).toBeGreaterThan(0.3);
  await chain.locator('[data-empty-slot]').last().click();
  await expect(app.locator('.fxpick')).toBeVisible();
});

// a start of the app with Settings → Startup on the default template: no fixture, the boot itself is the test
base('a start of the app opens the default template when Settings says so', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.addInitScript(() => localStorage.setItem('wave.prefs', JSON.stringify({ startup: 'template', defaultTemplate: 'genre:lofi' })));
  await page.goto('/');
  // the lo-fi sketch: 82 BPM, its lanes on the playlist
  await baseExpect.poll(() => page.evaluate(async () => (await (window as unknown as { __waveMock?: { getState(): Promise<{ project: { bpm: number } }> } }).__waveMock?.getState())?.project.bpm ?? null), { timeout: 15_000 }).toBe(82);
  baseExpect(errors).toEqual([]);
});

test('combinations of three keys can be assigned, and the button shows them building up', async ({ app }, testInfo) => {
  const settings = await openKeyboard(app);
  const key = (name: string) => settings.getByRole('button', { name: 'Change the key of ' + name });
  await key('Redo').click();
  await app.keyboard.down('Control');
  await expect(key('Redo')).toHaveText('Ctrl+…');
  await app.keyboard.down('Shift');
  await expect(key('Redo')).toHaveText('Ctrl+Shift+…');
  await settings.screenshot({ path: testInfo.outputPath('three-keys.png') });
  await app.keyboard.press('z');
  await app.keyboard.up('Shift');
  await app.keyboard.up('Control');
  await expect(key('Redo')).toHaveText('Ctrl+Shift+Z');
  await key('Metronome').click();
  await app.keyboard.press('Control+Alt+k');
  await expect(key('Metronome')).toHaveText('Ctrl+Alt+K');
  await key('Follow').first().click();
  await app.keyboard.press('Control+Shift+z');
  await expect(settings.getByRole('status')).toHaveText('Ctrl+Shift+Z keeps its own meaning in Synkopa and cannot be assigned');
  await settings.getByRole('button', { name: 'Close' }).click();

  const metro = (await engine(app)).transport.metro;
  await app.keyboard.press('Control+Alt+k');
  await pollEngine(app, s => s.transport.metro).toBe(!metro);
  // Ctrl+Shift+Z redoes; Ctrl+Y no longer does
  const bpm = (await engine(app)).project.bpm;
  await app.evaluate(b => (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock.applyOps([{ op: 'setBpm', bpm: b }]), bpm + 7);
  await app.keyboard.press('Control+z');
  await pollEngine(app, s => s.project.bpm).toBe(bpm);
  await app.keyboard.press('Control+y');
  await app.waitForTimeout(300);
  expect((await engine(app)).project.bpm).toBe(bpm);
  await app.keyboard.press('Control+Shift+z');
  await pollEngine(app, s => s.project.bpm).toBe(bpm + 7);
});
