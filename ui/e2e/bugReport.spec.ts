// Report a bug: the toolbar's bug button is there at every width; the report carries what the
// dialog shows, becomes an issue, and is never lost when it cannot be sent. The server is faked:
// no test ever files a real issue.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

type Mock = { windowShot: string | null; lastIssue: number | null; lastNewIssue: { title: string; body: string } | null; appInfo: () => Promise<unknown> };
const mock = <T>(page: Page, f: (m: Mock) => T) => page.evaluate(`(${f.toString()})(window.__waveMock)`) as Promise<T>;
const PIXEL = 'data:image/jpeg;base64,' + 'QUJD';

/** Answers every report with `status` and `body`; the reports it got. */
async function server(page: Page, status: number, body: unknown) {
  const got: { title: string; text: string; details: string; image: string | null }[] = [];
  await page.route('**/report', r => {
    got.push(JSON.parse(r.request().postData()!));
    return r.fulfill({ status, json: body, headers: { 'Access-Control-Allow-Origin': '*' } });
  });
  return got;
}
const dialog = (page: Page) => page.getByRole('dialog', { name: 'Report a bug' });
const button = (page: Page) => page.locator('.toolbar').getByRole('button', { name: 'Report bug' });

test('the button stays in view on every window width, clear of its neighbours', async ({ app }) => {
  for (const width of [1920, 1366, 1100, 900]) {
    await app.setViewportSize({ width, height: 768 });
    await expect(button(app)).toBeInViewport({ ratio: 1 });
    // what is under its middle is the button itself: nothing covers it
    await button(app).click({ trial: true });
  }
});

test('a report carries the words, the screenshot and the facts, and links its issue', async ({ app }) => {
  const got = await server(app, 200, { number: 812 });
  await app.evaluate(p => { (window as unknown as { __waveMock: Mock }).__waveMock.windowShot = p; }, PIXEL);
  await button(app).click();
  const d = dialog(app), send = d.getByRole('button', { name: 'Send report' });
  await expect(d.getByRole('textbox')).toBeFocused();
  await expect(send).toBeDisabled();
  await d.getByRole('textbox').fill('Electric Bass plays as a piano');
  await d.getByText('Technical details that will be sent').click();
  await expect(d.locator('pre')).toContainText('Engine answered in');
  const shown = await d.locator('pre').textContent();
  await send.click();
  await expect(d.getByRole('status')).toContainText('issue 812');
  expect(got).toEqual([{ title: 'Electric Bass plays as a piano', text: 'Electric Bass plays as a piano', details: shown, image: 'QUJD' }]);
  await d.getByRole('button', { name: 'View on GitHub' }).click();
  await expect.poll(() => mock(app, m => m.lastIssue)).toBe(812);
});

test('what is unticked stays out, and Esc keeps what was written', async ({ app }) => {
  const got = await server(app, 200, { number: 1 });
  await app.getByRole('menuitem', { name: 'Help', exact: true }).click();
  await app.getByText('Report a bug…').click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('It hangs');
  await app.keyboard.press('Escape');
  await expect(d).toBeHidden();
  await button(app).click();
  await expect(d.getByRole('textbox')).toHaveValue('It hangs');
  await d.getByRole('checkbox', { name: 'System, audio and MIDI' }).uncheck();
  await d.getByRole('checkbox', { name: /^Project/ }).uncheck();
  await d.getByRole('checkbox', { name: /^Recent actions/ }).uncheck();
  await d.getByRole('textbox').press('Control+Enter');
  await expect(d.getByRole('status')).toBeVisible();
  expect(got[0]).toMatchObject({ text: 'It hangs', details: '', image: null });
});

test('with the engine stuck the report still goes out and says so', async ({ app }) => {
  const got = await server(app, 200, { number: 2 });
  await app.evaluate(() => {
    const m = (window as unknown as { __waveMock: Mock & { enginePing: () => Promise<never> } }).__waveMock;
    m.enginePing = () => new Promise<never>(() => {});
  });
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('Frozen');
  await d.getByRole('button', { name: 'Send report' }).click();
  await expect(d.getByRole('status')).toBeVisible();
  expect(got[0].details).toContain('The engine did not answer');
});

test('closed while sending, the report is not sent twice and says how it went', async ({ app }) => {
  let answer!: () => void, asked = 0;
  const wait = new Promise<void>(r => { answer = r; });
  await app.route('**/report', async r => {
    asked++; await wait;
    await r.fulfill({ status: 200, json: { number: 9 }, headers: { 'Access-Control-Allow-Origin': '*' } });
  });
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('First');
  await d.getByRole('button', { name: 'Send report' }).click();
  await app.keyboard.press('Escape');
  await expect(d).toBeHidden();
  await button(app).click();
  await expect(d.getByRole('textbox')).toBeDisabled(); // still going out: no edit to lose, no second send
  answer();
  await expect(d.getByRole('status')).toContainText('issue 9');
  expect(asked).toBe(1);
  await app.keyboard.press('Escape');
  await button(app).click();
  await expect(d.getByRole('textbox')).toHaveValue('');
});

test('a report that cannot be sent stays, and can be finished on GitHub', async ({ app }) => {
  await server(app, 503, { error: 'this server does not take reports right now' });
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('No sound');
  await d.getByRole('button', { name: 'Send report' }).click();
  await expect(d.getByRole('alert')).toContainText('does not take reports right now');
  await expect(d.getByRole('textbox')).toHaveValue('No sound');
  await d.getByRole('button', { name: 'Finish it on GitHub' }).click();
  await expect.poll(() => mock(app, m => m.lastNewIssue?.title)).toBe('No sound');
  expect(await mock(app, m => m.lastNewIssue?.body)).toContain('### Project');
});

test('a pasted picture becomes the screenshot', async ({ app }) => {
  const got = await server(app, 200, { number: 3 });
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('Look');
  await d.getByRole('textbox').evaluate(async el => {
    const c = document.createElement('canvas');
    c.width = 3000; c.height = 1500;
    const png = await new Promise<Blob>(r => c.toBlob(b => r(b!), 'image/png'));
    const data = new DataTransfer();
    data.items.add(new File([png], 'shot.png', { type: 'image/png' }));
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect(d.locator('.bugshot img')).toBeVisible();
  expect(await d.locator('.bugshot img').evaluate((i: HTMLImageElement) => i.decode().then(() => i.naturalWidth))).toBe(1920);
  await d.getByRole('button', { name: 'Send report' }).click();
  await expect(d.getByRole('status')).toBeVisible();
  expect(got[0].image!.length).toBeGreaterThan(100);
});

test('after restart, preview and send only the selected session, even after Escape', async ({ app }) => {
  const got = await server(app, 200, { number: 31 });
  await app.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { value: {
      writeText: async (s: string) => { document.body.dataset.copied = s; },
    } });
    Object.assign((window as unknown as { __waveMock: Mock }).__waveMock, {
      windowShot: 'data:image/jpeg;base64,QUJD',
      crashReport: async () => '- Synkopa NEW\n- Crash: segmentation fault\n- Crashed in: `/home/ann/Secret/Plugin.so`\n- While opening a project: `Song.synkopa`',
      reportContext: async () => ({ runtime: 'Synkopa NEW', previous: {
        saved: Date.parse('2026-03-01T22:17:09Z') / 1000, runtime: 'Synkopa OLD',
        activity: { events: [[8, 200, -1]], state: [1, 0, 0, 0, 21], audio: [1, 48000, 256, 2, 0, 0] },
      } }),
    });
  });
  await button(app).click();
  const d = dialog(app);
  await d.locator('summary').click();
  await expect(d.locator('pre')).toContainText('Synkopa NEW');
  await expect(d.locator('pre')).not.toContainText('segmentation fault');
  await d.getByRole('button', { name: 'Previous session' }).click();
  await d.getByRole('button', { name: 'Crash', exact: true }).click();
  await expect(d.locator('.bugshot')).toHaveCount(0);
  await expect(d.locator('pre')).toContainText('Open plugin editor (pending)');
  const saved = d.getByRole('checkbox', { name: /^Last saved activity/ });
  const stamp = '2026-03-01T22:17:09.000Z';
  await expect(d.locator('pre')).toContainText(stamp);
  await saved.uncheck();
  await expect(d.locator('pre')).not.toContainText(stamp);
  await saved.check();
  await d.getByRole('textbox').fill('Closed while opening editor');
  const trace = d.getByRole('checkbox', { name: /^Crash details/ });
  await trace.uncheck();
  await app.keyboard.press('Escape');
  await button(app).click();
  await expect(trace).not.toBeChecked();
  await d.locator('summary').click();
  await expect(d.locator('pre')).toContainText('Synkopa OLD');
  await expect(d.locator('pre')).not.toContainText('segmentation fault');
  await trace.check();
  const shown = await d.locator('pre').textContent();
  expect(shown).toContain('segmentation fault');
  expect(shown).toContain('Plugin.so');
  expect(shown).toContain(stamp);
  expect(shown).not.toMatch(/NEW|### Project|Engine answered|Song.synkopa|ann|Secret/);
  await d.getByRole('button', { name: 'Copy report' }).click();
  expect(await app.evaluate(() => document.body.dataset.copied)).toContain(stamp);
  await app.route('**/report', r => r.abort(), { times: 1 });
  await d.getByRole('textbox').press('Control+Enter');
  await d.getByRole('button', { name: 'Finish it on GitHub' }).click();
  await expect.poll(() => mock(app, m => m.lastNewIssue?.body)).toContain(stamp);
  await d.getByRole('textbox').press('Control+Enter');
  await expect(d.getByRole('status')).toContainText('issue 31');
  expect(got[0]).toMatchObject({ details: shown, image: null });
});

test('missing past data never substitutes the new project or screenshot', async ({ app }) => {
  const got = await server(app, 200, { number: 14 });
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('button', { name: 'Previous session' }).click();
  await expect(d.getByText(/^No saved details/)).toBeVisible();
  await d.getByRole('button', { name: 'Freeze', exact: true }).click();
  await expect(d.getByRole('textbox')).toHaveAttribute('placeholder', /sound keep playing/);
  await d.getByRole('textbox').fill('I had to restart');
  await d.getByRole('button', { name: 'Send report' }).click();
  await expect(d.getByRole('status')).toBeVisible();
  expect(got[0]).toMatchObject({ details: 'Symptom: Freeze\n\n### Previous session', image: null });
});

test('a slow pointer handler survives recovery and the later fast engine ping', async ({ app }) => {
  const got = await server(app, 200, { number: 15 });
  await app.getByRole('button', { name: 'SONG', exact: true }).click();
  await app.evaluate(() => {
    window.addEventListener('pointerdown', () => {
      const start = performance.now();
      while (performance.now() - start < 350) { /* simulate a blocked UI thread */ }
    }, { capture: true, once: true });
  });
  const play = app.locator('[data-act="play"]');
  await play.click();
  await expect(play).toHaveAttribute('title', /^Pause here/);
  await play.click();
  await button(app).click();
  const d = dialog(app);
  await d.getByRole('textbox').fill('It stopped responding');
  await d.getByRole('button', { name: 'Send report' }).click();
  await expect(d.getByRole('status')).toBeVisible();
  expect(got[0].details).toMatch(/Play song[\s\S]*Pause/);
  expect(got[0].details).toMatch(/Input to frame \(\d+ ms\)/);
  expect(got[0].details).toContain('Engine answered');
});

test('a slow click in a newly detached Mixer is in the main window report', async ({ app }) => {
  await app.locator('.mixhd').click({ button: 'right', position: { x: 400, y: 8 } });
  const popup = app.waitForEvent('popup');
  await app.getByText('Detached (own window)').click();
  const mixer = await popup;
  await expect(mixer.locator('.fxchain')).toBeVisible();
  // Let the main window finish detaching. Use Play to separate the click from any slow startup frames.
  await app.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => resolve())));
  await mixer.keyboard.press('Space');
  await mixer.evaluate(() => {
    window.addEventListener('pointerdown', () => {
      const start = performance.now();
      while (performance.now() - start < 350) { /* block only this press */ }
    }, { capture: true, once: true });
  });
  await mixer.mouse.click(100, 100);
  await mixer.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => resolve())));
  await mixer.close();
  await button(app).click();
  const d = dialog(app);
  await d.locator('summary').click();
  await expect(d.locator('pre')).toContainText(/Play (song|pattern)[\s\S]*Input to frame \(\d+ ms\)/);
});
