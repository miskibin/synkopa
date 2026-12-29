import { engine, expect, MOD, pollEngine, test, toolbarSettled } from './fixtures';
import type { MockBackend } from '../src/api/mock';

for (const panel of ['Library', 'Plugins']) {
  test(panel + ' keeps destructive keys away from the Playlist', async ({ app }) => {
    await app.locator('.gridArea').click({ position: { x: 45, y: 25 } });
    const selected = () => app.evaluate(async () => {
      const url = '/src/state/ui.ts';
      return (await import(/* @vite-ignore */ url)).U.sel.length;
    });
    await expect.poll(selected).toBe(1);
    const before = (await engine(app)).project.clips.map(c => c.id);
    await app.locator('.btabs').getByText(panel.toUpperCase()).click();
    if (panel === 'Library') {
      await app.locator('.bsearch input').fill('kick');
      await expect(app.locator('.library .fitem').first()).toBeVisible();
      await app.keyboard.press('ArrowDown');
      await expect(app.locator('.library .scroll').first()).toBeFocused();
    } else {
      await app.locator('.plugins .bfilter button').nth(1).click();
    }
    await app.keyboard.press(panel === 'Library' ? 'Delete' : 'Backspace');
    await app.evaluate(async () => {
      const url = '/src/state/edit.ts';
      await (await import(/* @vite-ignore */ url)).settled();
    });
    expect(await selected()).toBe(1);
    expect((await engine(app)).project.clips.map(c => c.id)).toEqual(before);
  });
}

test('New protects a concurrent edit like Open does', async ({ app }) => {
  await app.keyboard.press(MOD + '+o');
  await pollEngine(app, s => s.path).toBeTruthy();
  const change = (bpm: number) => app.evaluate(async bpm => {
    const mock = (window as unknown as { __waveMock: MockBackend }).__waveMock;
    await mock.applyOps([{ op: 'setBpm', bpm }]);
  }, bpm);
  for (const shortcut of [MOD + '+o', MOD + '+Shift+n']) {
    await change(141);
    // Wait for the first client's edit to appear in the UI before initiating the switch.
    await expect(app.locator('.clockbox .bpm[role="button"]')).toHaveText('141.00');
    await app.keyboard.press(shortcut);
    const discard = app.getByRole('button', { name: "Don't save" });
    await expect(discard).toBeVisible();
    await change(142); // simulate an edit by a second client while the prompt is visible
    await expect(app.locator('.clockbox .bpm[role="button"]')).toHaveText('142.00');
    await discard.click();
    await expect(discard).toBeHidden();
    await toolbarSettled(app);
    expect((await engine(app)).project.bpm, shortcut).toBe(142);
  }
});
