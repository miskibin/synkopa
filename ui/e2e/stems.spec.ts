import type { MockBackend } from '../src/api/mock';
import { engine, expect, pollEngine, test, MOD } from './fixtures';

type MockWindow = Window & { __waveMock: MockBackend };

test('vocal dereverb is opt-in and separate from the mix selection', async ({ app }) => {
  const { clipIds } = await app.evaluate(() => (window as unknown as MockWindow).__waveMock.importAudio({
    paths: ['Lead Vocal.wav'], track: 0, beat: 18,
  }));
  const before = (await engine(app)).project;
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  await app.mouse.click(grid.x + 19 * bw, grid.y + 8, { button: 'right' });
  await app.getByRole('menuitem', { name: 'Audio tools' }).hover();
  await app.getByRole('menuitem', { name: 'Extract stems…' }).click();
  const dialog = app.locator('[data-stems-dialog]');
  const go = dialog.locator('[data-stems-go]');
  await expect(go).toContainText('90 MB');
  await expect(dialog.locator('[data-model=htdemucs]')).toHaveAttribute('aria-pressed', 'true');
  await dialog.locator('[data-stem=drums]').click();
  await dialog.locator('[data-model=fission-large]').click();
  await expect(go).toContainText('4.1 GB');
  await expect(dialog.locator('[data-model=fission-large]')).toHaveAttribute('aria-pressed', 'true');
  await dialog.locator('[data-model=fission-small]').click();
  await expect(go).toContainText('1.8 GB');
  await dialog.locator('[data-mode=dereverb]').click();
  await expect(dialog.locator('[data-stem]')).toHaveCount(2);
  await expect(dialog.locator('[data-stem=vocals]')).toHaveAttribute('aria-pressed', 'true');
  await expect(dialog.locator('[data-stem=reverb]')).toHaveAttribute('aria-pressed', 'false');
  await dialog.locator('[data-stem=reverb]').click();
  await dialog.locator('[data-mode=split]').click();
  await expect(dialog.locator('[data-stem=drums]')).toHaveAttribute('aria-pressed', 'false');
  await expect(go).toContainText('1.8 GB');
  await dialog.locator('[data-mode=dereverb]').click();
  const installed = () => app.evaluate(async () => (await (window as unknown as MockWindow).__waveMock.stemsModels()).filter(m => m.installed).map(m => m.id));
  expect(await installed()).toEqual([]);
  await expect(go).toContainText('3.6 GB');
  await go.click();
  await expect(dialog.locator('[data-mode=split]')).toBeDisabled();
  await expect(dialog).toBeHidden();
  expect(await installed()).toEqual(['dereverb']);
  const project = (await engine(app)).project;
  expect(project.tracks.slice(1, 3).map(t => t.name)).toEqual(['Lead Vocal – Dry vocal', 'Lead Vocal – Reverb']);
  expect(project.clips.find(c => c.id === clipIds[0])?.muted).toBe(true);
  await app.keyboard.press(MOD + '+z');
  await pollEngine(app, s => s.project.tracks.length).toBe(before.tracks.length);
  expect((await engine(app)).project.clips).toEqual(before.clips);
});
