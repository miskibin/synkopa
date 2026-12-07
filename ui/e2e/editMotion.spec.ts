import { engine, expect, pollEngine, test } from './fixtures';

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
