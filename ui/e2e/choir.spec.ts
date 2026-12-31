// Synkopa Choir: added from the picker, its vowel moved by mouse and keyboard, its singers counted,
// its stage lit by the notes that play, its presets loaded and undone.
import type { Page } from '@playwright/test';
import type { ChoirState, StateDto } from '../src/api/types';
import { engine, expect, pollEngine, test } from './fixtures';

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
  await panel.getByRole('switch', { name: 'One line' }).click();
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

test('a line of Latin typed on one note goes on from note to note, and the notes show it', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Choir' }).click();
  // singing them is off until the switch below the pad is turned on, and a preset leaves it on
  const sings = app.locator('.ch-panel .ch-lyrics');
  await expect(sings).toHaveAttribute('aria-checked', 'false');
  await app.locator('.ch-panel').screenshot({ path: 'e2e/.results/choir-panel.png' });
  await sings.click();
  await pollEngine(app, s => choir(s)?.lyrics).toBe(1);
  await app.locator('.ch-panel .gp-over .arrow').last().click();
  await pollEngine(app, s => [choir(s)?.preset, choir(s)?.lyrics]).toEqual(['Soprano', 1]);
  await app.keyboard.press('Escape');
  const id = await app.evaluate(async () => {
    const w = (window as unknown as { __waveMock: { getState(): Promise<StateDto>; applyOps(o: object[]): Promise<unknown> } }).__waveMock;
    const url = '/src/state/pattern.ts';
    const { curPat, selectChannel } = await import(/* @vite-ignore */ url);
    const ch = (await w.getState()).project.channels!.find(c => c.kind === 'choir')!.id, pattern = curPat();
    selectChannel(ch);
    const chord = (step: number, keys: number[]) => keys.map(p => ({ ch, step, len: 4, p, trig: false }));
    const notes = [chord(0, [57, 64, 69]), chord(4, [57, 62, 66]), chord(8, [59, 64, 68]), chord(12, [57, 64, 69])].flat();
    await w.applyOps([{ op: 'putPattern', pattern: { ...pattern, len: 4, minLen: 4, notes } }]);
    return pattern.id as number;
  });
  await app.keyboard.press('F7');
  const roll = app.locator('.rollwin'), grid = roll.locator('.parea canvas').first();
  await expect(roll).toBeVisible();
  await roll.locator('.fitview').first().click();
  const words = async () => (await engine(app)).project.patterns.find(p => p.id === id)!.notes.map(n => n.lyric ?? '');
  const area = (await grid.boundingBox())!, keys = (await roll.locator('.rollruler .corner').boundingBox())!.width;
  // fitted, 19 rows show the notes from A3 to A4: the first chord's top note is in the fifth
  const top = { x: area.x + keys + 14, y: area.y + (area.height * 4) / 19 };
  await app.mouse.dblclick(top.x, top.y);
  const box = app.locator('.rollprops'), lyric = box.locator('input[name=lyric]');
  await expect(box.locator('input[name=key]')).toHaveValue('A4');
  await lyric.fill('Ave verum');
  await lyric.press('Enter');
  await expect(box).toBeHidden();
  await expect.poll(words).toEqual(['', '', 'A-', '', '', 've', '', '', 've-', '', '', 'rum']);
  await app.mouse.move(area.x + area.width - 4, area.y + area.height - 4);
  await roll.screenshot({ path: 'e2e/.results/choir-words.png' });

  // the whole line reads back, is one undo step, and a line too long says so
  await app.mouse.dblclick(top.x, top.y);
  await expect(lyric).toHaveValue('A-');
  await lyric.fill('Ave verum corpus');
  await lyric.press('Enter');
  await expect.poll(words).toEqual(['', '', 'A-', '', '', 've', '', '', 've-', '', '', 'rum']);
  await expect(app.getByText('Syllables that found no note: 2')).toBeVisible();
  await app.keyboard.press('Control+z');
  await expect.poll(async () => (await words()).join('')).toBe('');
});
