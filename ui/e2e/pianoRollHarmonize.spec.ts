import { engine, expect, MOD, pollEngine, test } from './fixtures';

// Harmonize (issue #570): Tools → Harmonize… opens on the roll's channel, the alternatives are
// auditionable without editing, and "Write chords" lands the chords on a new piano channel of
// the melody's pattern in one undo step. Canvas views are asserted through the engine's state.
// (App modules are imported through a variable so tsc never resolves the runtime paths.)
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
    const editUrl = '/src/state/edit.ts', storeUrl = '/src/state/store.ts';
    const edit = await import(editUrl), store = await import(storeUrl);
    const melodic = p.keysChannel(store.allocId());
    const notes = [60, 62, 64, 60, 67, 67, 69, 67].map((key, i) => ({ ch: melodic.id, step: i * 4, len: 4, p: key }));
    const pt = { id: store.allocId(), name: `Melody ${melodic.id}`, color: '#4f8ef7', len: 32, notes, bar: 4 };
    edit.commit([...p.addChannelOps([melodic]), p.putNotes(pt as never, notes as never)], 'seed melody');
    return { pattern: pt.id, channel: melodic.id };
  });
}

const harmonyChans = (s: Awaited<ReturnType<typeof engine>>) => (s.project.channels ?? []).filter(c => c.name === 'Harmony');

test('Harmonize writes auditionable chords to their own channel, one undo step', async ({ app }) => {
  await app.keyboard.press('F7');
  const { pattern, channel } = await seedMelody(app);
  await expect.poll(async () => (await engine(app)).project.patterns.find(p => p.id === pattern)!.notes.length).toBe(8);
  // the roll works on its own current pattern and channel: steer it to the seeded melody
  await app.evaluate(async ({ pattern, channel }) => {
    const uiUrl = '/src/state/ui.ts', pUrl = '/src/state/pattern.ts';
    const ui = await import(uiUrl), p = await import(pUrl);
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
  await expect(dialog.locator('.harm-nav span')).toHaveText('1 / 3');
  // the plan is read-only: no chords exist yet
  await expect.poll(async () => harmonyChans(await engine(app))).toHaveLength(0);

  // audition the first alternative: still no edit
  await dialog.locator('.harm-listen').click();
  await expect.poll(async () => harmonyChans(await engine(app))).toHaveLength(0);

  // write the chords: a new piano channel in the melody's pattern, melody untouched
  await dialog.getByRole('button', { name: applyLabel }).click();
  await pollEngine(app, async s => harmonyChans(s).length).toBe(1);
  const after = await engine(app);
  const harmony = harmonyChans(after)[0];
  expect(harmony).toBeTruthy();
  expect(harmony!.kind).toBe('keys');
  const pt = after.project.patterns.find(p => p.id === pattern)!;
  expect(pt.notes.filter(n => n.ch === channel)).toHaveLength(8);
  expect(pt.notes.filter(n => n.ch === harmony!.id).length).toBeGreaterThan(0);
  expect(dialog).not.toBeVisible();

  // one undo step takes the chords and the channel back
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, async s => harmonyChans(s).filter(c => c.id === harmony!.id).length).toBe(0);
  const undone = await engine(app);
  expect(harmonyChans(undone).filter(c => c.id === harmony!.id)).toHaveLength(0);
  expect(undone.project.patterns.find(p => p.id === pattern)!.notes).toHaveLength(8);
});

test('keys aimed at the dialog leave the melody alone', async ({ app }) => {
  await app.keyboard.press('F7');
  const { pattern, channel } = await seedMelody(app);
  await app.evaluate(async ({ pattern, channel }) => {
    const uiUrl = '/src/state/ui.ts', pUrl = '/src/state/pattern.ts';
    const ui = await import(uiUrl), p = await import(pUrl);
    ui.setU('pat', pattern);
    p.selectChannel(channel);
  }, { pattern, channel });
  // a real selection exists before the dialog opens (Ctrl+A selects the channel's notes)
  await app.keyboard.press(`${MOD}+KeyA`);
  await app.keyboard.press('Alt+KeyH');
  const dialog = app.locator('.harm-dlg');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.harm-roll').first()).toBeVisible();
  const before = await engine(app);
  // the shortcuts that would transpose or move the notes behind the dialog
  await app.keyboard.press('ArrowUp');
  await app.keyboard.press('Shift+ArrowLeft');
  await app.keyboard.press(`${MOD}+ArrowUp`);
  // Tab stays inside the dialog: focus never escapes to the roll window
  await app.keyboard.press('Tab');
  const focusInside = await app.evaluate(() => (document.activeElement?.closest?.('.harm-dlg') != null));
  expect(focusInside).toBe(true);
  // Escape still closes the dialog itself
  await app.keyboard.press('Escape');
  await expect(dialog).not.toBeVisible();
  // not one edit: the same revision, the melody's eight notes untouched
  const after = await engine(app);
  expect(after.revision).toBe(before.revision);
  expect(after.project.patterns.find(p => p.id === pattern)!.notes.filter(n => n.ch === channel)).toHaveLength(8);
  // and the selection survived the dialog: Delete removes the still-selected notes
  // (an empty selection is refused with a toast and deletes nothing)
  await app.keyboard.press('Delete');
  await pollEngine(app, async s => s.project.patterns.find(p => p.id === pattern)!.notes.filter(n => n.ch === channel).length).toBe(0);
  // one undo brings them back
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, async s => s.project.patterns.find(p => p.id === pattern)!.notes.filter(n => n.ch === channel).length).toBe(8);
  // and the dialog still works afterwards
  await app.keyboard.press('Alt+KeyH');
  await expect(app.locator('.harm-dlg .harm-roll').first()).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(app.locator('.harm-dlg')).not.toBeVisible();
});

test('a locked chord survives a re-plan', async ({ app }) => {
  await app.keyboard.press('F7');
  const { pattern, channel } = await seedMelody(app);
  await app.evaluate(async ({ pattern, channel }) => {
    const uiUrl = '/src/state/ui.ts', pUrl = '/src/state/pattern.ts';
    const ui = await import(uiUrl), p = await import(pUrl);
    ui.setU('pat', pattern);
    p.selectChannel(channel);
  }, { pattern, channel });
  const applyLabel = await t(app, 'b.pr.harm.apply');
  const jazzLabel = await t(app, 'b.pr.harm.styleJazz');
  await app.keyboard.press('Alt+KeyH');
  const dialog = app.locator('.harm-dlg');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.harm-nav span')).toHaveText('1 / 3');
  // lock the first chord card
  const card = dialog.locator('.harm-card').first();
  const firstName = await card.locator('b').textContent();
  const secondBefore = await dialog.locator('.harm-card').nth(1).locator('b').textContent();
  await card.locator('button').first().click();
  await expect(card).toHaveClass(/locked/);
  // re-plan through a style change: Jazz voices sevenths the basic plan does not, so the
  // replan provably changes the unlocked chords and a kept lock cannot be confused with
  // a dropped one
  await dialog.locator('.seg').first().getByRole('radio', { name: jazzLabel }).click();
  await expect(dialog.locator('.harm-card').first().locator('b')).toHaveText(firstName!);
  await expect(dialog.locator('.harm-card').first()).toHaveClass(/locked/);
  await expect(dialog.locator('.harm-card').nth(1).locator('b')).not.toHaveText(secondBefore!);
  // and the whole flow still applies and writes the Harmony channel notes
  await dialog.getByRole('button', { name: applyLabel }).click();
  await expect(dialog).not.toBeVisible();
  await pollEngine(app, s => {
    const pat = s.project.patterns.find(p => p.id === pattern);
    const harmCh = (s.project.channels ?? []).find(c => c.harmonyOf === pattern);
    return harmCh ? pat?.notes.filter(n => n.ch === harmCh.id).length ?? 0 : 0;
  }).toBeGreaterThan(0);
});

test('per-chord alternatives menu stays inside viewport and swaps a chord', async ({ app }) => {
  await app.keyboard.press('F7');
  const { pattern, channel } = await seedMelody(app);
  await app.evaluate(async ({ pattern, channel }) => {
    const uiUrl = '/src/state/ui.ts', pUrl = '/src/state/pattern.ts';
    const ui = await import(uiUrl), p = await import(pUrl);
    ui.setU('pat', pattern);
    p.selectChannel(channel);
  }, { pattern, channel });
  const applyLabel = await t(app, 'b.pr.harm.apply');
  await app.keyboard.press('Alt+KeyH');
  const dialog = app.locator('.harm-dlg');
  await expect(dialog).toBeVisible();
  const card = dialog.locator('.harm-card').first();
  const before = await card.locator('b').textContent();
  await card.locator('[data-slot-menu]').click();
  const menu = dialog.locator('.harm-slotmenu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('[role=option]').first()).toBeVisible();
  // Every option fits inside the viewport without clipping below the dialog fold
  const box = await menu.boundingBox();
  const vp = app.viewportSize()!;
  expect(box).toBeTruthy();
  expect(box!.y).toBeGreaterThanOrEqual(0);
  expect(box!.y + box!.height).toBeLessThanOrEqual(vp.height);
  expect(box!.x + box!.width).toBeLessThanOrEqual(vp.width);
  // First Escape closes only the slot menu, keeping the dialog open
  await app.keyboard.press('Escape');
  await expect(menu).not.toBeVisible();
  await expect(dialog).toBeVisible();
  // Reopen, pick the first option, verify card updates and Apply writes chords
  await card.locator('[data-slot-menu]').click();
  const firstOpt = menu.locator('[role=option]').first();
  const optName = await firstOpt.locator('b').textContent();
  expect(optName).not.toBe(before);
  await firstOpt.click();
  await expect(menu).not.toBeVisible();
  await expect(card.locator('b')).toHaveText(optName!);
  await dialog.getByRole('button', { name: applyLabel }).click();
  await expect(dialog).not.toBeVisible();
  await pollEngine(app, s => {
    const pat = s.project.patterns.find(p => p.id === pattern);
    const harmCh = (s.project.channels ?? []).find(c => c.harmonyOf === pattern);
    return harmCh ? pat?.notes.filter(n => n.ch === harmCh.id).length ?? 0 : 0;
  }).toBeGreaterThan(0);
});

test('Harmonize uses the global key picker and keeps optional controls in Advanced', async ({ app }) => {
  await app.keyboard.press('F7');
  const ids = await seedMelody(app);
  await app.setViewportSize({ width: 850, height: 600 });
  await app.evaluate(async ({ pattern, channel }) => {
    const uiUrl = '/src/state/ui.ts', pUrl = '/src/state/pattern.ts';
    (await import(uiUrl)).setU('pat', pattern);
    (await import(pUrl)).selectChannel(channel);
  }, ids);
  await app.keyboard.press('Alt+KeyH');
  const dialog = app.locator('.harm-dlg');
  await expect(dialog.locator('.harm-roll')).toBeVisible();
  await expect(dialog.locator('.harm-settings')).not.toBeVisible();
  await dialog.locator('.keybadge').click();
  await dialog.locator('.keypop .wedge.maj').nth(1).click();
  await app.keyboard.press('Escape');
  await expect(dialog.locator('.keypop')).not.toBeVisible();
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.kname')).toHaveText(/G major/i);
  await expect(dialog.locator('.harm-card b').last()).toHaveText('G');
  await expect(app.locator('.rollwin .keybadge .kname').first()).toHaveText(/G major/i);
  await dialog.locator('.harm-advanced').click();
  const choices = dialog.locator('.harm-settings [role=radio]');
  await expect(choices.first()).toHaveAttribute('aria-checked', 'true');
  await choices.last().click();
  await expect(dialog.locator('.harm-card')).toHaveCount(4);
  await dialog.locator('.harm-settings input').check();
  await expect(dialog.locator('.harm-roman')).toHaveCount(4);
});
