// What a press and an open window cost the browser (#933): a press restyles what it touches, not
// the page, and a closed window leaves nothing of itself behind. Counts, not times: a busy machine
// does not change them.
import type { Page } from '@playwright/test';
import { centre, expect, test } from './fixtures';

/** The cursors that `page` shows for a drag, one for each element that carries it. */
const forced = (page: Page) => page.evaluate(() => [...document.querySelectorAll('[data-dragcur]')].map(e => getComputedStyle(e).cursor));
/** The cursor over the middle of what `page` shows at a point. */
const cursorAt = (page: Page, p: { x: number; y: number }) => page.evaluate(p => getComputedStyle(document.elementFromPoint(p.x, p.y)!).cursor, p);

test('a step click restyles a few elements, not the document', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin'), row = await centre(rack.getByRole('button', { name: 'Drums Snare' }));
  const left = await rack.locator('canvas').evaluateAll(cs => cs.map(c => c.getBoundingClientRect()).sort((a, b) => b.width * b.height - a.width * a.height)[0].x);
  await app.mouse.click(left + 6, row.y); // what only the first click does (focus, selection) is done
  await app.evaluate(() => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  const cdp = await app.context().newCDPSession(app);
  const passes: number[] = [];
  cdp.on('Tracing.dataCollected', ({ value }) => {
    for (const e of value as unknown as { name: string; args: { elementCount?: number } }[]) if (e.name === 'UpdateLayoutTree' && e.args.elementCount) passes.push(e.args.elementCount);
  });
  await cdp.send('Tracing.start', { transferMode: 'ReportEvents', traceConfig: { includedCategories: ['devtools.timeline'] } });
  for (let i = 0; i < 4; i++) {
    await app.mouse.down();
    await app.evaluate(() => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
    await app.mouse.up();
    await app.evaluate(() => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  }
  const done = new Promise(r => cdp.once('Tracing.tracingComplete', r));
  await cdp.send('Tracing.end');
  await done;
  const elements = await app.evaluate(() => document.getElementsByTagName('*').length);
  expect(passes.length).toBeGreaterThan(0);
  expect(Math.max(...passes)).toBeLessThan(elements / 4);
});

test('the cursor of a drag shows over elements with one of their own, and goes at the release', async ({ app }) => {
  const thumb = app.locator('.zthumb').first(), grab = await centre(thumb);
  const play = await centre(app.locator('.topbar button, .toolbar button').first());
  const own = await cursorAt(app, play);
  await app.mouse.move(grab.x, grab.y);
  await app.mouse.down();
  await expect.poll(() => forced(app)).toEqual(['grabbing']);
  await app.mouse.move(play.x, play.y, { steps: 5 });
  expect(await forced(app)).toEqual(['grabbing']); // on one element at a time
  expect(await cursorAt(app, play)).toBe('grabbing');
  await app.mouse.up();
  expect(await forced(app)).toEqual([]);
  expect(await cursorAt(app, play)).toBe(own);
});

test('the cursor of a drag shows in a detached window', async ({ app }) => {
  await app.locator('.mixhd').click({ button: 'right', position: { x: 400, y: 8 } });
  const popup = app.waitForEvent('popup');
  await app.getByText('Detached (own window)').click();
  const mixer = await popup;
  const cap = mixer.locator('.cap').nth(1);
  await expect(cap).toBeVisible();
  const grab = await centre(cap);
  await mixer.mouse.move(grab.x, grab.y);
  await mixer.mouse.down();
  await expect.poll(() => forced(mixer)).toHaveLength(1);
  const [cursor] = await forced(mixer);
  const knob = await centre(mixer.locator('button').first());
  await mixer.mouse.move(knob.x, knob.y, { steps: 5 });
  expect(await forced(mixer)).toEqual([cursor]);
  expect(await cursorAt(mixer, knob)).toBe(cursor);
  await mixer.mouse.up();
  expect(await forced(mixer)).toEqual([]);
});

for (const [name, key, selector] of [['Mixer', 'F9', '.mixhd'], ['Piano roll', 'F7', '.rollwin']] as const) {
  test(`opening and closing the ${name} leaves no nodes or listeners behind`, async ({ app }) => {
    const cdp = await app.context().newCDPSession(app), view = app.locator(selector).first();
    const toggle = async () => {
      const open = await view.isVisible();
      await app.keyboard.press(key);
      await expect(view).toBeVisible({ visible: !open });
      await app.evaluate(() => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
    };
    const cycles = async (n: number) => { for (let i = 0; i < 2 * n; i++) await toggle(); };
    const count = async () => {
      for (let i = 0; i < 3; i++) await cdp.send('HeapProfiler.collectGarbage');
      const { nodes, jsEventListeners } = await cdp.send('Memory.getDOMCounters');
      return { nodes, jsEventListeners };
    };
    await cycles(3); // what the first openings create once stays
    const before = await count();
    await cycles(6);
    // one view may still be held by a pending frame or timer; six closed ones may not
    await expect.poll(async () => { const now = await count(); return [now.nodes - before.nodes < 200, now.jsEventListeners - before.jsEventListeners < 8]; }).toEqual([true, true]);
  });
}
