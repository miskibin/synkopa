import { engine, expect, pollEngine, test } from './fixtures';

// the motion itself is what this file checks
test.use({ stillWindows: false });

for (const reducedMotion of ['reduce', 'no-preference'] as const) {
  test(`stamping a chord confirms the written notes with motion set to ${reducedMotion}`, async ({ app }) => {
    await app.emulateMedia({ reducedMotion });
    await app.keyboard.press('F7');
    const roll = app.locator('.rollwin');
    await roll.getByTitle(/Click = the chord rooted/).click();
    const grid = roll.locator('.parea');
    await grid.evaluate(el => {
      // Observe additions so the assertion does not depend on sampling a 140 ms effect.
      const observer = new MutationObserver(records => {
        for (const { addedNodes } of records) for (const node of addedNodes) {
          if (node instanceof HTMLElement && node.matches('.edit-mark'))
            el.dataset.accents = String(Number(el.dataset.accents ?? 0) + 1);
        }
      });
      observer.observe(el, { childList: true });
    });
    const pattern = (await engine(app)).project.patterns[0];
    const box = (await grid.boundingBox())!;
    await app.mouse.click(box.x + box.width * .42, box.y + box.height * .58);
    await expect(roll.locator('.ptools .note')).toContainText(' sel.');
    await pollEngine(app, s => {
      const notes = s.project.patterns.find(p => p.id === pattern.id)!.notes;
      return notes.filter(n => !pattern.notes.some(old => old.ch === n.ch && old.step === n.step && old.p === n.p)).length;
    }).toBe(3);
    if (reducedMotion === 'reduce') expect(await grid.getAttribute('data-accents')).toBeNull();
    else await expect.poll(() => grid.getAttribute('data-accents').then(Number)).toBeGreaterThanOrEqual(3);
    await expect(grid.locator('.edit-mark')).toHaveCount(0);
  });
}

for (const reducedMotion of ['reduce', 'no-preference'] as const) {
  test(`Snap reflects its open state with motion set to ${reducedMotion}`, async ({ app }) => {
    await app.emulateMedia({ reducedMotion });
    const chip = app.locator('.pltools .gridchip .chip');
    const arrow = chip.locator('svg');
    const pop = app.locator('.pltools .gcpop');
    // Compare the same typeface before and after opening, even on a cold font cache.
    await expect(chip).toBeVisible();
    await app.evaluate(() => document.fonts.ready.then(() => undefined));
    const bounds = await chip.boundingBox();
    await expect(arrow).toHaveCSS('transform', 'none');
    await chip.click();
    await expect(chip).toHaveAttribute('aria-expanded', 'true');
    await expect(pop).toHaveCSS('animation-name', reducedMotion === 'reduce' ? 'none' : 'editor-pop');
    await expect(arrow).toHaveCSS('transition-duration', reducedMotion === 'reduce' ? '0s' : '0.11s');
    await expect(arrow).toHaveCSS('transform', 'matrix(-1, 0, 0, -1, 0, 0)');
    expect(await chip.boundingBox()).toEqual(bounds);
    await app.keyboard.press('Escape');
    await expect(pop).toHaveCount(0);
    await expect(chip).toBeFocused();
    await expect(arrow).toHaveCSS('transform', 'none');
  });
}

for (const reducedMotion of ['reduce', 'no-preference'] as const) {
  test(`windows, the Mixer, dialogs and mode switches move only with motion set to ${reducedMotion}`, async ({ app }) => {
    await app.emulateMedia({ reducedMotion });
    /** The opening motion runs (a named animation that takes time) and is over soon after; none at all when reduced. */
    const opens = async (selector: string, n: string) => {
      const el = app.locator(selector).first();
      await expect(el).toHaveCSS('animation-name', reducedMotion === 'reduce' ? 'none' : n);
      const ms = await el.evaluate(e => parseFloat(getComputedStyle(e).animationDuration) * 1000);
      if (reducedMotion === 'reduce') expect(ms).toBe(0); else { expect(ms).toBeGreaterThan(50); expect(ms).toBeLessThanOrEqual(150); }
      await expect.poll(() => el.evaluate(e => e.getAnimations().length)).toBe(0);
      await expect(el).toHaveCSS('opacity', '1');
    };
    const songLight = () => app.locator('.toolbar .patsong').evaluate(el => {
      const s = getComputedStyle(el, '::before'), on = el.querySelector<HTMLElement>('button.on')!;
      // where the light stands, relative to the half that is on
      return Math.abs(parseFloat(s.left) + new DOMMatrix(s.transform).m41 - on.offsetLeft) < 1 && Math.abs(parseFloat(s.width) - on.offsetWidth) < 1;
    });
    for (const mode of ['PAT', 'SONG']) {
      await app.locator('.toolbar .patsong').getByRole('button', { name: mode, exact: true }).click();
      await expect.poll(songLight).toBe(true);
    }
    for (const i of [1, 2, 0]) {
      await app.locator('.btabs > button').nth(i).click();
      await expect.poll(() => app.locator('.btabs').evaluate(el => {
        const s = getComputedStyle(el, '::after'), on = el.querySelector<HTMLElement>('button.on')!;
        return Math.abs(new DOMMatrix(s.transform).m41 - on.offsetLeft) < 1.5 && Math.abs(parseFloat(s.width) - on.offsetWidth) < 1.5;
      })).toBe(true);
    }
    await app.keyboard.press('F7');
    await opens('.rollwin', 'win-in');
    await app.keyboard.press('F7');
    await expect(app.locator('.rollwin')).toHaveCount(0);
    await opens('.mixdock > *', 'mix-in');
    await app.keyboard.press('Control+k');
    await opens('.overlay > .dialog', 'dialog-in');
  });
}

test('Snap uses vertical choices and keeps triplets in their own keyboard column', async ({ app }) => {
  const chip = app.locator('.pltools .gridchip .chip');
  await chip.click();
  const pop = app.locator('.pltools .gcpop');
  await pop.getByRole('radio', { name: '1/8', exact: true }).click();
  await chip.click();
  await app.keyboard.press('ArrowRight');
  await expect(pop.getByRole('radio', { name: '1/24', exact: true })).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(chip).toContainText('1/24');

  await app.keyboard.press('F7');
  await app.locator('.rollwin .gridchip .chip').click();
  const roll = app.locator('.rollwin .gcpop');
  await roll.getByRole('radio', { name: '1/16', exact: true }).focus();
  await app.keyboard.press('ArrowRight');
  const triplet = roll.getByRole('radio', { name: '1/48', exact: true });
  await expect(triplet).toBeFocused();
  await app.keyboard.press('ArrowDown');
  await expect(triplet).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(app.locator('.rollwin .gridchip .chip')).toContainText('1/48');
});
