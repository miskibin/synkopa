// Chords on the typing keyboard (#912): with an instrument's editor in front and its keyboard shown, the
// keys of a chord reach the engine together, as they do with the editor closed, and every key comes up.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

interface Sent { key: number; on: boolean; at: number }
const CHORD = [['z', 'KeyZ', 90], ['c', 'KeyC', 67], ['b', 'KeyB', 66]] as const;

/** Records the notes that reach the engine. */
const record = (app: Page) => app.evaluate(() => {
  const w = window as unknown as { __waveMock: { typingNote(a: { key: number; on: boolean }): Promise<void> }; __sent: Sent[] };
  const mock = w.__waveMock, send = mock.typingNote.bind(mock);
  w.__sent = [];
  mock.typingNote = a => { const at = performance.now(); w.__sent.push({ key: a.key, on: a.on, at }); return send(a); };
});
const median = (a: number[]) => [...a].sort((x, y) => x - y)[a.length >> 1];

for (const name of ['Synkopa Instruments', 'Synkopa Piano', 'Resonator', 'Synthesizer', 'Hybrid', 'Music Box']) {
  test(`${name}: a chord stays together with its editor open`, async ({ app }) => {
    await app.keyboard.press('Shift+F6');
    await app.locator('.fxp-li', { hasText: name }).first().click();
    const editor = app.locator('.chanwin');
    await expect(editor).toBeVisible();
    await app.locator('[data-chan-keys]').click();
    await expect(app.locator('.chanwin .pkeys')).toBeVisible();
    // a search field keeps its letters: the keyboard back to the window, as a click on it does
    await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await app.keyboard.press('Control+t');
    await record(app);
    const cdp = await app.context().newCDPSession(app);
    const keys = (type: 'keyDown' | 'keyUp') => Promise.all(CHORD.map(([key, code, windowsVirtualKeyCode]) => cdp.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode })));
    /** The chord played over and over, quickly: how far apart its notes reach the engine (the median chord). */
    const play = async (times: number) => {
      const spread: number[] = [];
      for (let i = 0; i < times; i++) {
        await app.evaluate(() => { (window as unknown as { __sent: Sent[] }).__sent.length = 0; });
        await keys('keyDown');
        await keys('keyUp');
        const sent = await app.evaluate(() => (window as unknown as { __sent: Sent[] }).__sent);
        // nothing dropped, nothing stuck: each key went down once, then came up once
        expect(sent.map(n => [n.key, n.on])).toEqual([[60, true], [64, true], [67, true], [60, false], [64, false], [67, false]]);
        spread.push(sent[2].at - sent[0].at);
      }
      return median(spread);
    };
    await play(2);
    const open = await play(9);
    await expect(app.locator('.chanwin .pkeys .on')).toHaveCount(0);
    await editor.locator('.closebtn').first().click();
    await expect(editor).toHaveCount(0);
    const closed = await play(9);
    test.info().annotations.push({ type: 'chord spread', description: `open ${open.toFixed(1)} ms, closed ${closed.toFixed(1)} ms` });
    // it was 100-220 ms; the margin is for a busy machine, not for the page's own work
    expect(open - closed).toBeLessThan(40);
  });
}
