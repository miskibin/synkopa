// Synkopa Guitar: added from the picker, played on its fretboard, the right hand moved on the
// picture, its presets loaded and undone.
import type { Page } from '@playwright/test';
import type { GuitarState, StateDto } from '../src/api/types';
import { fretAt, neck, xOf, yOf } from '../src/lib/fretboard';
import { expect, pollEngine, test } from './fixtures';

const guitar = (s: StateDto) => (s.project.channels ?? []).flatMap(c => (c.kind === 'guitar' ? [c.guitar] : []))[0] as GuitarState | undefined;
const play = (page: Page, notes: [number, number?][]) => page.evaluate(async notes => {
  const w = (window as unknown as { __waveMock: { getState(): Promise<StateDto>; typingNote(a: object): Promise<void> } }).__waveMock;
  const ch = (await w.getState()).project.channels!.find(c => c.kind === 'guitar')!.id;
  for (const [key, string] of notes) await w.typingNote({ ch, key, string, vel: 0.9, on: true });
}, notes);

test('a guitar is added, played on its fretboard and edited', async ({ app }) => {
  await app.keyboard.press('Shift+F6');
  await app.locator('.fxp-li', { hasText: 'Synkopa Guitar' }).click();
  const panel = app.locator('.gt-panel'), view = panel.locator('.gt-view');
  await expect(view).toBeVisible();
  await expect(panel.locator('.gt-beta')).toHaveText('Beta');
  await pollEngine(app, s => guitar(s)?.pluck).toBe(60);
  await app.waitForTimeout(300);
  await app.screenshot({ path: 'e2e/.results/guitar-rest.png' });

  // the fifth fret of the second string, then along it
  const b = (await view.boundingBox())!, n = neck(b.width, b.height), still = await view.screenshot();
  const spot = (string: number, fret: number) => { const x = (xOf(n, fret - 1) + xOf(n, fret)) / 2; return [b.x + x, b.y + yOf(n, string, x)] as const; };
  expect(fretAt(n, spot(4, 5)[0] - b.x, spot(4, 5)[1] - b.y)).toEqual({ string: 4, fret: 5 });
  await app.mouse.move(...spot(4, 5));
  await app.mouse.down();
  await expect.poll(async () => (await view.screenshot()).equals(still)).toBe(false);
  await expect(app.locator('body')).toContainText('string 2, fret 5');
  await app.mouse.move(...spot(4, 8), { steps: 6 });
  await expect(app.locator('body')).toContainText('string 2, fret 8');
  await app.screenshot({ path: 'e2e/.results/guitar-line.png' });
  await app.mouse.up();

  // one drag of a knob is one undo step
  const position = panel.locator('.gp-knobs .knob').nth(1), kb = (await position.boundingBox())!;
  await app.mouse.move(kb.x + kb.width / 2, kb.y + 22);
  await app.mouse.down();
  await app.mouse.move(kb.x + kb.width / 2, kb.y + 62, { steps: 5 });
  await app.mouse.up();
  await pollEngine(app, s => guitar(s)!.pluck < 60).toBe(true);
  await app.keyboard.press('Control+z');
  await pollEngine(app, s => guitar(s)?.pluck).toBe(60);

  await panel.locator('.gp-over .name').click();
  await app.locator('.gp-presets button', { hasText: 'Flamenco' }).click();
  await pollEngine(app, s => guitar(s)?.preset).toBe('Flamenco');
  const nail = panel.locator('.gp-knobs .knob').first(), k = (await nail.boundingBox())!;
  await app.mouse.move(k.x + k.width / 2, k.y + 22);
  await app.mouse.wheel(0, 120);
  await pollEngine(app, s => guitar(s)?.preset ?? null).toBe(null);
  await app.keyboard.press('Control+z');
  await pollEngine(app, s => guitar(s)?.preset).toBe('Flamenco');

  // a C major chord with its bass, as a hand holds it
  await play(app, [[48, 5], [52, 4], [55, 3], [60, 2], [64, 1]]);
  await app.waitForTimeout(150);
  await app.mouse.move(b.x + 5, b.y - 60);
  await app.screenshot({ path: 'e2e/.results/guitar-chord.png' });
  // the keys that choose how it is played are named under the panel
  await app.locator('[data-chan-keys]').click();
  await expect(app.locator('.chanwin').getByTitle(/Palm mute/).last()).toBeVisible();
  await app.screenshot({ path: 'e2e/.results/guitar-keys.png' });
});
