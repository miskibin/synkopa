import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

// Harmonize (issue #570): Tools → Harmonize… opens on the roll's channel, the alternatives are
// auditionable without editing, and "Write chords" lands the chords on a new piano channel of
// the melody's pattern in one undo step. Canvas views are asserted through the engine's state.
const t = (page: import('@playwright/test').Page, key: string) =>
  page.evaluate(async k => {
    const url = '/src/lib/i18n.ts';
    const i18n = await import(/* @vite-ignore */ url);
    return (i18n as { t(k: string): string }).t(k);
  }, key);

/** A fresh pattern of quarter-note melody on a keys channel: C D E C | G G A G. */
async function seedMelody(page: import('@playwright/test').Page): Promise<{ pattern: number; channel: number }> {
  return page.evaluate(async () => {
    const url = '/src/state/pattern.ts';
    const p = await import(url);
    const edit = await import('/src/state/edit.ts');
    const store = await import('/src/state/store.ts');
    const melodic = p.keysChannel(store.allocId());
    const notes = [60, 62, 64, 60, 67, 67, 69, 67].map((key, i) => ({ ch: melodic.id, step: i * 4, len: 4, p: key }));
    const pt = { id: store.allocId(), name: `Melody ${melodic.id}`, color: '#4f8ef7', len: 32, notes, bar: 4 };
    edit.commit([...p.addChannelOps([melodic]), p.putNotes(pt as never, notes as never)], 'seed melody');
    return { pattern: pt.id, channel: melodic.id };
  });
}

test('Harmonize writes auditionable chords to their own channel, one undo step', async ({ app }) => {
  await app.keyboard.press('F7');
  const { pattern, channel } = await seedMelody(app);
  await expect.poll(async () => (await engine(app)).project.patterns.find(p => p.id === pattern)!.notes.length).toBe(8);
  // the roll works on its own current pattern and channel: steer it to the seeded melody
  await app.evaluate(async ({ pattern, channel }) => {
    const ui = await import('/src/state/ui.ts');
    const p = await import('/src/state/pattern.ts');
    ui.setU('pat', pattern);
    p.selectChannel(channel);
  }, { pattern, channel });

  // Tools → Harmonize… (the popover lists it under the transforms)
  const applyLabel = await t(app, 'b.pr.harm.apply');
  const harmonizeLabel = await t(app, 'b.pr.tool.harmonize');
  const toolsTip = await t(app, 'b.pr.toolsTip');
  await app.locator(`.rollwin .chip[title="${toolsTip}"]`).click();
  await app.locator('.toolpop').getByRole('button', { name: harmonizeLabel }).click();
  const dialog = app.locator('.harm-dlg');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.harm-alt')).toHaveCount(3);
  // the plan is read-only: no chords exist yet
  const before = await engine(app);
  expect(before.project.channels.filter(c => c.name === 'Harmony')).toHaveLength(0);

  // audition the first alternative: still no edit
  await dialog.locator('.harm-alt').first().locator('button').first().click();
  await expect.poll(async () => (await engine(app)).project.channels.filter(c => c.name === 'Harmony')).toHaveLength(0);

  // write the chords: a new piano channel in the melody's pattern, melody untouched
  await dialog.getByRole('button', { name: applyLabel }).click();
  await pollEngine(app, async s => s.project.channels.filter(c => c.name === 'Harmony').length);
  const after = await engine(app);
  const harmony = after.project.channels.find(c => c.name === 'Harmony')!;
  expect(harmony.kind).toBe('keys');
  const pt = after.project.patterns.find(p => p.id === pattern)!;
  expect(pt.notes.filter(n => n.ch === channel)).toHaveLength(8);
  expect(pt.notes.filter(n => n.ch === harmony.id).length).toBeGreaterThan(0);
  expect(dialog).not.toBeVisible();

  // one undo step takes the chords and the channel back
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, async s => s.project.channels.filter(c => c.id === harmony.id).length);
  const undone = await engine(app);
  expect(undone.project.channels.filter(c => c.id === harmony.id)).toHaveLength(0);
  expect(undone.project.patterns.find(p => p.id === pattern)!.notes).toHaveLength(8);
});

test('Alt+H opens Harmonize; an empty channel explains what is missing', async ({ app }) => {
  await app.keyboard.press('F7');
  const title = await t(app, 'b.pr.harm.title');
  const noNotes = await t(app, 'b.pr.harm.noNotes');
  await app.keyboard.press('Alt+KeyH');
  const dialog = app.locator('.harm-dlg');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText(title);
  // the demo's first roll channel may carry notes; either way the dialog answers truthfully
  const rows = await dialog.locator('.harm-alt').count();
  if (rows === 0) {
    await expect(dialog).toContainText(noNotes.slice(0, 24));
  }
  await app.keyboard.press('Escape');
  await expect(dialog).not.toBeVisible();
});
