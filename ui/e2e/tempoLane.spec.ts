import type { Page } from '@playwright/test';
import type { StateDto } from '../src/api/types';
import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

/** Page x of `beat` on the Playlist (the grid's box and the zoom). */
async function xOf(page: Page, beat: number) {
  const grid = (await page.locator('.gridArea').boundingBox())!;
  const bw: number = await page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  return grid.x + beat * bw;
}
const tempoPts = (s: StateDto) => (s.project.tempoPoints ?? []).map(p => ({ beat: p.beat, bpm: p.bpm, ramp: p.ramp ?? false }));
const base = async (page: Page) => (await engine(page)).project.bpm;
const baseText = async (page: Page) => (await base(page)).toFixed(2);
const tpBox = async (page: Page) => (await page.locator('canvas.tpstrip').boundingBox())!;
const rulerY = async (page: Page) => {
  const b = (await page.locator('canvas.ruler:not(.mkstrip):not(.tpstrip)').boundingBox())!;
  return b.y + b.height / 2;
};

/** View → Tempo lane: the menu toggle (the same preference as Settings → Look). */
async function viewTempoLane(page: Page) {
  await page.getByRole('menuitem', { name: 'View', exact: true }).click();
  await page.locator('.menu').getByText('Tempo lane', { exact: true }).click();
}

/** Settings → Look → "Tempo lane on the Playlist": shows it was the other way, flips it, closes. */
async function settingsSwitch(page: Page, on: boolean) {
  await page.getByRole('menuitem', { name: 'File', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Settings…', exact: true }).click();
  const settings = page.getByRole('dialog', { name: 'Settings' });
  await settings.getByRole('tab', { name: 'Look' }).click();
  const sw = settings.getByRole('switch', { name: 'Tempo lane on the Playlist' });
  await expect(sw).toHaveAttribute('aria-checked', String(!on));
  await sw.click();
  await expect(sw).toHaveAttribute('aria-checked', String(on));
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
}

test.describe('Playlist tempo lane visibility', () => {
  test('hidden by default; View → Tempo lane shows it, remembered, and Settings agrees', async ({ app }) => {
    await expect(app.locator('canvas.tpstrip')).toHaveCount(0);
    await expect(app.locator('.tphead')).toHaveCount(0);
    const rulerTop0 = (await app.locator('canvas.ruler:not(.mkstrip):not(.tpstrip)').boundingBox())!.y;
    const trackTop0 = (await app.locator('.lanesCol').boundingBox())!.y;
    await viewTempoLane(app);
    await expect(app.locator('canvas.tpstrip')).toBeVisible();
    await expect(app.locator('.tpnow')).toHaveText(await baseText(app));
    // the row pushes the ruler and the tracks down by its own height
    await expect.poll(async () => (await app.locator('.lanesCol').boundingBox())!.y - trackTop0).toBe(20);
    expect((await app.locator('canvas.ruler:not(.mkstrip):not(.tpstrip)').boundingBox())!.y).toBe(rulerTop0 + 20);
    expect(await app.evaluate(() => JSON.parse(localStorage.getItem('wave.prefs') ?? '{}').tempoLane)).toBe(true);
    // Settings → Look holds the same preference: turning it off there hides the lane again
    await settingsSwitch(app, false);
    await expect(app.locator('canvas.tpstrip')).toHaveCount(0);
  });

  test('a song with tempo changes keeps the lane shown until its points are gone', async ({ app }) => {
    await viewTempoLane(app);
    const b = await tpBox(app);
    await app.mouse.dblclick(await xOf(app, 8.05), b.y + 10);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    // the preference off (Settings → Look): the map still shows, and the View item says why it
    // cannot hide it
    await settingsSwitch(app, false);
    await expect(app.locator('canvas.tpstrip')).toBeVisible();
    await app.getByRole('menuitem', { name: 'View', exact: true }).click();
    await expect(app.locator('.menu').getByText('Tempo lane', { exact: true })).toBeDisabled();
    await app.keyboard.press('Escape');
    // deleting the last point removes the map, and with it the lane
    await app.mouse.dblclick(await xOf(app, 8.05) + 1, b.y + 10);
    await pollEngine(app, tempoPts).toEqual([]);
    await expect(app.locator('canvas.tpstrip')).toHaveCount(0);
    // the ruler's right-click menu brings it back
    await app.mouse.click(await xOf(app, 4.05), await rulerY(app), { button: 'right' });
    await app.locator('.menu').getByText('Tempo lane', { exact: true }).click();
    await expect(app.locator('canvas.tpstrip')).toBeVisible();
  });
});

test('a time signature chip menu also offers the Tempo lane toggle', async ({ app }) => {
  await app.mouse.click(await xOf(app, 8.05), await rulerY(app), { button: 'right' });
  await app.locator('.menu').getByText('Add time signature…').click();
  const box = app.locator('.menu input');
  await expect(box).toBeFocused();
  await box.fill('7/8');
  await box.press('Enter');
  await pollEngine(app, s => s.project.sigPoints?.length ?? 0).toBe(1);
  const sig = (await engine(app)).project.sigPoints![0];
  await app.mouse.click(await xOf(app, sig.beat) + 6, await rulerY(app), { button: 'right' });
  await expect(app.locator('.menu').getByText('Set meter…')).toBeVisible();
  await app.locator('.menu').getByText('Tempo lane', { exact: true }).click();
  await expect(app.locator('canvas.tpstrip')).toBeVisible();
});

test.describe('Playlist tempo lane', () => {
  test.beforeEach(async ({ app }) => {
    await viewTempoLane(app);
    await expect(app.locator('canvas.tpstrip')).toBeVisible();
  });

  test('the strip shows the base tempo and a double-click adds a point', async ({ app }) => {
    await expect(app.locator('.tpnow')).toHaveText(await baseText(app));
    const b = await tpBox(app);
    await app.mouse.dblclick(await xOf(app, 8.05), b.y + 10);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    // the left edge: a point at beat 0 (the map plays it from the very start)
    await app.mouse.dblclick(await xOf(app, 0.05), b.y + 10);
    await pollEngine(app, tempoPts).toEqual([{ beat: 0, bpm: await base(app), ramp: false }, { beat: 8, bpm: await base(app), ramp: false }]);
  });

  test('dragging a point to the strip bottom reads base - 30, one undo step', async ({ app }) => {
    const b = await tpBox(app), yMid = b.y + 10, yBot = b.y + 17;
    await app.mouse.dblclick(await xOf(app, 8.05), yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    await drag(app, { x: await xOf(app, 8.05) + 1, y: yMid }, { x: await xOf(app, 8.05) + 1, y: yBot });
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: (await base(app)) - 30, ramp: false }]);
    await expect.poll(async () => (await engine(app)).undoLabel).toBe('Move tempo point');
  });

  test('the point menu glides and types a value', async ({ app }) => {
    const b = await tpBox(app), yMid = b.y + 10;
    await app.mouse.dblclick(await xOf(app, 8.05), yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    // a glide needs a next point: on the only point the item is disabled (a ramp there holds)
    await app.mouse.click(await xOf(app, 8.05) + 1, yMid, { button: 'right' });
    await expect(app.getByText('Glide to the next point')).toBeDisabled();
    await app.keyboard.press('Escape');
    await app.mouse.click(await xOf(app, 16.05), yMid, { button: 'right' });
    await app.getByText('Add tempo point here').click();
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }, { beat: 16, bpm: await base(app), ramp: false }]);
    await app.mouse.click(await xOf(app, 8.05) + 1, yMid, { button: 'right' });
    await app.getByText('Glide to the next point').click();
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: true }, { beat: 16, bpm: await base(app), ramp: false }]);
    await app.mouse.click(await xOf(app, 8.05) + 1, yMid, { button: 'right' });
    await app.getByText('Type a BPM…').click();
    const box = app.locator('.menu input');
    await expect(box).toBeFocused();
    await box.fill('75');
    await box.press('Enter');
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: 75, ramp: true }, { beat: 16, bpm: await base(app), ramp: false }]);
    // a value that is not a tempo is refused with a toast, the point unchanged
    await app.mouse.click(await xOf(app, 8.05) + 1, yMid, { button: 'right' });
    await app.getByText('Type a BPM…').click();
    await box.fill('abc');
    await box.press('Enter');
    await expect(app.locator('[data-readout]')).toContainText('Not a tempo');
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: 75, ramp: true }, { beat: 16, bpm: await base(app), ramp: false }]);
    // a comma passes as the decimal separator
    await app.mouse.click(await xOf(app, 8.05) + 1, yMid, { button: 'right' });
    await app.getByText('Type a BPM…').click();
    await box.fill('70,5');
    await box.press('Enter');
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: 70.5, ramp: true }, { beat: 16, bpm: await base(app), ramp: false }]);
  });

  test('right-click empty space adds at the base tempo; double-click deletes; undo', async ({ app }) => {
    const b = await tpBox(app), yMid = b.y + 10;
    await app.mouse.dblclick(await xOf(app, 8.05), yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    await app.mouse.click(await xOf(app, 16.05), yMid, { button: 'right' });
    await app.getByText('Add tempo point here').click();
    await pollEngine(app, tempoPts).toEqual([
      { beat: 8, bpm: await base(app), ramp: false }, { beat: 16, bpm: await base(app), ramp: false },
    ]);
    await app.mouse.dblclick(await xOf(app, 16.05) + 1, yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    // the store's undo flag trails the engine by a reply: a person's Ctrl+Z never lands that fast,
    // the test's can. The press is retried until the engine shows the restore (a premature press
    // only toasts "nothing to undo"; the poll stops at the first pass, so nothing extra is undone).
    await expect.poll(async () => {
      await app.keyboard.press(`${MOD}+z`);
      return tempoPts(await engine(app));
    }).toEqual([
      { beat: 8, bpm: await base(app), ramp: false }, { beat: 16, bpm: await base(app), ramp: false },
    ]);
  });

  test('the head readout follows the map at the playhead, through a glide', async ({ app }) => {
    const b = await tpBox(app), yMid = b.y + 10;
    await app.mouse.dblclick(await xOf(app, 8.05), yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    // a drag to the bottom: base - 30, so the readout proves it reads the MAP, not the knob
    await drag(app, { x: await xOf(app, 8.05) + 1, y: yMid }, { x: await xOf(app, 8.05) + 1, y: b.y + 17 });
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: (await base(app)) - 30, ramp: false }]);
    await app.mouse.click(await xOf(app, 8.1), await rulerY(app));
    await expect(app.locator('.tpnow')).toHaveText(((await base(app)) - 30).toFixed(2));
    // a second point at the base tempo and a glide: halfway between, the readout glides too
    await app.mouse.click(await xOf(app, 16.05), yMid, { button: 'right' });
    await app.getByText('Add tempo point here').click();
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: (await base(app)) - 30, ramp: false }, { beat: 16, bpm: await base(app), ramp: false }]);
    await app.mouse.click(await xOf(app, 8.05) + 1, b.y + 17, { button: 'right' });
    await app.getByText('Glide to the next point').click();
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: (await base(app)) - 30, ramp: true }, { beat: 16, bpm: await base(app), ramp: false }]);
    await app.mouse.click(await xOf(app, 12.1), await rulerY(app));
    await expect(app.locator('.tpnow')).toHaveText(((await base(app)) - 15).toFixed(2));
  });

  test('the toolbar readout follows the map at the playhead, and an undo restores it in place', async ({ app }) => {
    const b = await tpBox(app), yMid = b.y + 10;
    const bpmEl = app.locator('.clockbox .bpm');
    await expect(bpmEl).toHaveText(await baseText(app)); // no map yet: the base

    // a point at beat 8 dragged to base - 30, the playhead on it: the toolbar reads the MAP
    await app.mouse.dblclick(await xOf(app, 8.05), yMid);
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    await drag(app, { x: await xOf(app, 8.05) + 1, y: yMid }, { x: await xOf(app, 8.05) + 1, y: b.y + 17 });
    const low = (await base(app)) - 30;
    await pollEngine(app, tempoPts).toEqual([{ beat: 8, bpm: low, ramp: false }]);
    await app.mouse.click(await xOf(app, 8.1), await rulerY(app));
    await expect(bpmEl).toHaveText(low.toFixed(2));

    // CodeRabbit on #317: the undo's state merge edits the id-less points list IN PLACE (the
    // array keeps its identity), so a readout whose compiled map is cached per array would
    // keep the dragged tempo after Ctrl+Z. The press-poll undo (a premature press only toasts
    // "nothing to undo"), then the SAME element restored: the toolbar must follow.
    await expect.poll(async () => {
      await app.keyboard.press(`${MOD}+z`);
      return tempoPts(await engine(app));
    }).toEqual([{ beat: 8, bpm: await base(app), ramp: false }]);
    await expect(bpmEl).toHaveText(await baseText(app));
  });
});
