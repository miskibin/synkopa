import { test, expect, engine, pollEngine, drag, MOD } from './fixtures';
import type { MockBackend } from '../src/api/mock';

for (const kind of ['pattern', 'audio']) {
  test('Smart Transitions previews, prints and undoes a ' + kind, async ({ app }) => {
    if (kind === 'audio') await app.evaluate(() => (window as unknown as {__waveMock: MockBackend}).__waveMock.importAudio({
      paths: ['Midnight guitar.wav'], track: 0, beat: 18,
    }));
    const before = await engine(app);
    const grid = (await app.locator('.gridArea').boundingBox())!;
    const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
    const open = async () => {
      await app.mouse.click(grid.x + (kind === 'audio' ? 19 : 2) * bw, grid.y + 8, { button: 'right' });
      await app.getByRole('menuitem', { name: 'Smart Transitions…' }).click();
    };
    await open();
    const dlg = app.getByRole('dialog', { name: 'Smart Transitions' });
    await dlg.getByRole('button', { name: 'Drum Fill' }).click();
    await expect(dlg.getByRole('button', { name: 'Pickup' })).toHaveCount(0);
    await expect(dlg.getByRole('button', { name: 'Live Toms' })).toHaveAttribute('aria-pressed', 'true');
    await dlg.getByRole('button', { name: 'Ballad' }).click();
    await expect(dlg.getByRole('combobox')).toHaveCount(0);
    await dlg.getByRole('button', { name: 'Snare Roll' }).click();
    const channel = dlg.getByRole('combobox');
    await expect(channel.locator('option:checked')).toContainText(kind === 'audio' ? 'Snare' : 'Clap');
    await channel.selectOption({ value: String(before.project.channels!.find(ch => ch.name === 'Hat')!.id) });
    await expect(dlg.getByRole('button', { name: 'Snare Roll' })).toHaveAttribute('aria-pressed', 'true');
    await dlg.getByRole('button', { name: '1', exact: true }).click();
    await dlg.getByRole('button', { name: 'Preview' }).click();
    await expect(dlg.getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(dlg).toBeHidden();
    expect((await engine(app)).revision).toBe(before.revision);
    await open();
    await dlg.getByRole('button', { name: 'Filter Sweep' }).click();
    await dlg.getByRole('button', { name: 'Apply' }).click();
    await expect(dlg).toBeHidden();
    await pollEngine(app, s => s.project.tracks.length).toBe(before.project.tracks.length + 1);
    expect((await engine(app)).project.sources.at(-1)?.name).toContain('Filter Sweep');
    await app.keyboard.press(MOD + '+z');
    await pollEngine(app, s => s.project.clips).toEqual(before.project.clips);
  });
}

test('cancelling while Apply waits for another edit never submits a render', async ({ app }) => {
  const grid = (await app.locator('.gridArea').boundingBox())!;
  await app.mouse.click(grid.x + 30, grid.y + 8, { button: 'right' });
  await app.getByRole('menuitem', { name: 'Smart Transitions…' }).click();
  const dlg = app.getByRole('dialog', { name: 'Smart Transitions' });
  const before = await engine(app);
  // Model an earlier engine command still waiting for its reply.
  await app.evaluate(async () => {
    const path = '/src/state/edit.ts';
    const { enqueue } = await import(path);
    void enqueue(() => new Promise<void>(resolve => {
      window.addEventListener('release-edit', () => resolve(), { once: true });
    }));
  });
  const apply = dlg.getByRole('button', { name: 'Apply' });
  await apply.click();
  await dlg.getByRole('button', { name: 'Cancel' }).click();
  await app.evaluate(() => window.dispatchEvent(new Event('release-edit')));
  await expect(apply).toBeEnabled();
  expect((await engine(app)).revision).toBe(before.revision);
});

test('the ending’s window drags on the timeline and Amount answers the keyboard', async ({ app }) => {
  const grid = (await app.locator('.gridArea').boundingBox())!;
  await app.mouse.click(grid.x + 30, grid.y + 8, { button: 'right' });
  await app.getByRole('menuitem', { name: 'Smart Transitions…' }).click();
  const dlg = app.getByRole('dialog', { name: 'Smart Transitions' });
  const beats = (n: string) => dlg.getByRole('button', { name: n, exact: true });
  await expect(beats('2')).toHaveAttribute('aria-pressed', 'true');
  // 8 beats and 2 of lead-in before the boundary, 4 after it
  const view = (await dlg.locator('.tr-view').boundingBox())!;
  const at = (beatsBefore: number) => ({ x: view.x + view.width * (10 - beatsBefore) / 14, y: view.y + 40 });
  await drag(app, at(2), at(4.2));
  await expect(beats('4')).toHaveAttribute('aria-pressed', 'true');
  const amount = dlg.getByRole('slider', { name: 'Amount' });
  await amount.focus();
  await app.keyboard.press('ArrowDown');
  await expect(amount).toHaveAttribute('aria-valuenow', '84');
});
