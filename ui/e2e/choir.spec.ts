// Synkopa Choir: added from the picker, its vowel moved by mouse and keyboard, its singers counted,
// its stage lit by the notes that play, its presets loaded and undone.
import type { Page } from '@playwright/test';
import type { ChoirState, StateDto } from '../src/api/types';
import { expect, pollEngine, test } from './fixtures';

const choir = (s: StateDto) => (s.project.channels ?? []).flatMap(c => (c.kind === 'choir' ? [c.choir] : []))[0] as ChoirState | undefined;
const sing = (page: Page, keys: number[], on = true) => page.evaluate(async ([keys, on]) => {
  const w = (window as unknown as { __waveMock: { getState(): Promise<StateDto>; typingNote(a: object): Promise<void> } }).__waveMock;
  const ch = (await w.getState()).project.channels!.find(c => c.kind === 'choir')!.id;
  for (const key of keys) await w.typingNote({ ch, key, vel: 0.8, on });
}, [keys, on] as const);

test('a choir is added, its vowel and singers are set, and the stage shows who sings', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Choir' }).click();
  const panel = app.locator('.ch-panel'), pad = panel.locator('.ch-pad'), stage = panel.locator('.ch-stage');
  await expect(panel).toBeVisible();
  await pollEngine(app, s => choir(s)?.voices).toBe(12);

  // a letter is magnetic, and one drag is one undo step
  const b = (await pad.boundingBox())!;
  await app.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await app.mouse.down();
  await app.mouse.move(b.x + b.width * 0.8, b.y + b.height * 0.2, { steps: 4 });
  await app.mouse.move(b.x + b.width - 3, b.y + 3, { steps: 4 });
  await app.mouse.up();
  await pollEngine(app, s => [choir(s)?.front, choir(s)?.open]).toEqual([0, 0]);
  await app.keyboard.press('ArrowLeft');
  await app.keyboard.press('ArrowDown');
  await pollEngine(app, s => [choir(s)?.front, choir(s)?.open]).toEqual([5, 5]);
  await app.keyboard.press('Control+z');
  await app.keyboard.press('Control+z');
  await app.keyboard.press('Control+z');
  await pollEngine(app, s => [choir(s)?.front, choir(s)?.open]).toEqual([50, 95]);

  // each axis of the pad has a knob's menu
  await pad.click({ button: 'right', position: { x: 60, y: 60 } });
  await app.locator('.ctxmenu').getByText(/^Mouth/).click();
  await expect(app.locator('.ctxmenu')).toContainText('Link to controller');
  await app.keyboard.press('Escape');

  const still = await stage.screenshot();
  await sing(app, [48, 55, 64, 72]);
  await expect.poll(async () => (await stage.screenshot()).equals(still)).toBe(false);
  await app.waitForTimeout(700);
  await app.screenshot({ path: 'e2e/.results/choir.png' });
  await sing(app, [48, 55, 64, 72], false);

  await panel.locator('.gp-over .name').click();
  await panel.locator('.gp-presets button', { hasText: 'Soprano' }).click();
  await pollEngine(app, s => [choir(s)?.preset, choir(s)?.voices, choir(s)?.section, choir(s)?.solo]).toEqual(['Soprano', 1, 3, 1]);
  await expect(panel.locator('.ch-step')).toHaveCount(2);
  await sing(app, [74]);
  await app.waitForTimeout(700);
  await app.screenshot({ path: 'e2e/.results/choir-solo.png' });
  await sing(app, [74], false);

  await panel.getByRole('radio', { name: 'Women' }).click();
  await panel.getByRole('spinbutton').first().press('ArrowUp');
  await pollEngine(app, s => [choir(s)?.preset ?? null, choir(s)?.voices, choir(s)?.section]).toEqual([null, 2, 1]);
  await expect(panel.locator('.ch-step')).toHaveCount(1);
  await panel.getByRole('switch').click();
  await pollEngine(app, s => choir(s)?.solo).toBe(0);
});

test('a soloist of another choir channel stands in front and lights up with their own notes', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Choir' }).click();
  const stage = app.locator('.ch-panel .ch-stage');
  await expect(stage).toBeVisible();
  const alone = await stage.screenshot();
  await app.evaluate(async () => {
    const w = (window as unknown as { __waveMock: { getState(): Promise<StateDto>; applyOps(o: object[]): Promise<unknown> } }).__waveMock;
    const c = (await w.getState()).project.channels!.find(x => x.kind === 'choir') as { choir: ChoirState };
    await w.applyOps([{ op: 'putChannel', channel: { ...c, id: 9000, name: 'Solo', choir: { ...c.choir, voices: 1, section: 3, solo: 1 } } }]);
  });
  await expect.poll(async () => (await stage.screenshot()).equals(alone)).toBe(false);
  await app.waitForTimeout(300);
  const waiting = await stage.screenshot();
  await app.evaluate(() => (window as unknown as { __waveMock: { typingNote(a: object): Promise<void> } }).__waveMock.typingNote({ ch: 9000, key: 77, vel: 0.9, on: true }));
  await expect.poll(async () => (await stage.screenshot()).equals(waiting)).toBe(false);
});
