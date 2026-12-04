import type { Page } from '@playwright/test';
import { centre, drag, engine, expect, MOD, pollEngine, test } from './fixtures';

const stepsOf = async (page: Page, pattern: number, ch: number) =>
  (await engine(page)).project.patterns.find(p => p.id === pattern)!.notes.filter(n => n.ch === ch).map(n => n.step).sort((a, b) => a - b);

test('Channel rack: a click lights a step (again keeps it, FL), right-click clears it, a drag paints, undo restores', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  await expect(rack).toBeVisible();
  await expect(app.getByRole('button', { name: 'Channel rack' })).toHaveAttribute('aria-pressed', 'true');

  const s = await engine(app);
  const pat = s.project.patterns[0].id;
  const snare = s.project.channels!.find(c => c.name === 'Snare')!;
  const before = await stepsOf(app, pat, snare.id);
  expect(before).not.toContain(0);

  // the step grid is a canvas: the first step of the Snare row is at its left edge, level with the row's name
  const steps = await rack.locator('canvas').evaluateAll(cs => cs.map(c => c.getBoundingClientRect()).map(r => ({ x: r.x, w: r.width, h: r.height })).sort((a, b) => b.w * b.h - a.w * a.h)[0]);
  const row = await centre(rack.getByRole('button', { name: 'Drums Snare' }));
  const step0 = { x: steps.x + 6, y: row.y };

  await app.mouse.click(step0.x, step0.y);
  await expect.poll(() => stepsOf(app, pat, snare.id)).toEqual([0, ...before]);
  // a left press on a lit step keeps it: a drag from it extends a run, never erases one
  await app.mouse.click(step0.x, step0.y);
  // edits reach the engine in order: once a later one (Hat, step 0) has landed, so has this press
  const hat = s.project.channels!.find(c => c.name === 'Hat')!;
  const hatBefore = await stepsOf(app, pat, hat.id);
  expect(hatBefore).not.toContain(0);
  await app.mouse.click(step0.x, (await centre(rack.getByRole('button', { name: 'Drums Hat' }))).y);
  await expect.poll(() => stepsOf(app, pat, hat.id)).toEqual([0, ...hatBefore]);
  expect(await stepsOf(app, pat, snare.id)).toEqual([0, ...before]);

  await app.mouse.click(step0.x, step0.y, { button: 'right' });
  await expect.poll(() => stepsOf(app, pat, snare.id)).toEqual(before);
  await app.keyboard.press(`${MOD}+z`);
  await expect.poll(() => stepsOf(app, pat, snare.id)).toEqual([0, ...before]);
  await pollEngine(app, st => st.canRedo).toBe(true);

  // a right-drag clears a run; a left-drag paints one
  const kick = s.project.channels!.find(c => c.name === 'Kick')!;
  const kickRow = await centre(rack.getByRole('button', { name: 'Drums Kick' }));
  await drag(app, { x: steps.x + 6, y: kickRow.y }, { x: steps.x + steps.w - 6, y: kickRow.y }, { button: 'right' });
  await expect.poll(() => stepsOf(app, pat, kick.id)).toEqual([]);
  await drag(app, step0, { x: steps.x + steps.w * 0.2, y: step0.y });
  await expect.poll(async () => (await stepsOf(app, pat, snare.id)).length).toBeGreaterThan(before.length + 1);

  // Escape closes the window
  await rack.click({ position: { x: 20, y: 10 } });
  await app.keyboard.press('Escape');
  await expect(rack).toBeHidden();
  await expect(app.getByRole('button', { name: 'Channel rack' })).toHaveAttribute('aria-pressed', 'false');
});

test('Channel rack: keyboard shifts wrap inside the selected channel loop', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const s = await engine(app);
  const pat = s.project.patterns[0];
  const hat = s.project.channels!.find(c => c.name === 'Hat')!;
  // Seed a three-step cell with a hit at each edge. The shortcuts must rotate it, not the whole bar.
  await app.evaluate(async ({ pattern, ch }) => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await mock.applyOps([{ op: 'putPattern', pattern: {
      ...pattern,
      notes: [...pattern.notes.filter(n => n.ch !== ch), { ch, step: 0, len: 1, trig: true }, { ch, step: 2, len: 1, trig: true }],
      channelLoops: { ...pattern.channelLoops, [String(ch)]: 3 },
    } }]);
  }, { pattern: pat, ch: hat.id });
  await expect.poll(() => stepsOf(app, pat.id, hat.id)).toEqual([0, 2]);
  const grid = await rack.locator('canvas').first().boundingBox();
  const row = await centre(rack.getByRole('button', { name: 'Drums Hat' }));
  await app.mouse.click(grid!.x + 6, row.y);
  await app.keyboard.press(`${MOD}+Shift+ArrowRight`);
  await expect.poll(() => stepsOf(app, pat.id, hat.id)).toEqual([0, 1]);
  await app.keyboard.press(`${MOD}+Shift+ArrowLeft`);
  await expect.poll(() => stepsOf(app, pat.id, hat.id)).toEqual([0, 2]);
});

test('Channel rack lights (FL): a click turns a channel off, a right-click solos it, another right-click brings all back', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const leds = rack.locator('.rkled');
  const n = await leds.count();
  expect(n).toBeGreaterThan(2);
  const mutes = async () => (await engine(app)).project.channels!.map(c => !!c.mute);
  await expect(rack.locator('.rkled.on')).toHaveCount(n);

  await leds.nth(0).click();
  await expect(leds.nth(0)).not.toHaveClass(/\bon\b/);
  await expect.poll(mutes).toEqual(Array.from({ length: n }, (_, i) => i === 0));
  await leds.nth(0).click();
  await expect.poll(mutes).toEqual(Array(n).fill(false));

  // solo: only this light stays on
  await leds.nth(1).click({ button: 'right' });
  await expect(rack.locator('.rkled.on')).toHaveCount(1);
  await expect(leds.nth(1)).toHaveClass(/\bon\b/);
  await expect(leds.nth(1)).toHaveClass(/\bsolo\b/);
  await expect.poll(mutes).toEqual(Array(n).fill(false));
  // a second sound joins it
  await leds.nth(2).click();
  await expect(rack.locator('.rkled.on')).toHaveCount(2);
  // Ctrl+click solos too; then right-click on the soloed one: everything back on
  await leds.nth(1).click({ modifiers: ['Control'] });
  await expect(rack.locator('.rkled.on')).toHaveCount(1);
  await leds.nth(1).click({ button: 'right' });
  await expect(rack.locator('.rkled.on')).toHaveCount(n);
  await expect.poll(mutes).toEqual(Array(n).fill(false));
  // no context menu came up on the way
  await expect(app.locator('.ctxmenu')).toHaveCount(0);
});

// FL's mixer track selector: the wheel over a row's mixer box steps its insert (up = higher), the mixer
// follows, one undo step per wheel burst.
test('Channel rack: the mouse wheel over a row\'s mixer box steps its insert; one Ctrl+Z undoes the burst', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const box = rack.locator('.cins').first();
  await expect(box).toHaveText('—');
  const kick = (await engine(app)).project.channels![0];
  const ins = (await engine(app)).project.inserts;
  // the whole burst goes out inside ONE evaluate, each step awaited in-page: a step reads the
  // channel's current insert, so un-awaited steps would all read the same stale value — while
  // waiting node-side (one CDP round trip per step) could straddle the wheel gesture's 450 ms
  // quiet window under a loaded runner and split the burst into two undo steps. In-page there
  // is no CDP between steps, so the four land together however loaded the machine is.
  await app.evaluate(async want => {
    type Mock = { __waveMock: { getState(): Promise<{ project: { channels: { id: number; insert: number | null }[] } }> } };
    const b = document.querySelector('.rackwin .cins')!;
    const mock = (window as unknown as Mock).__waveMock;
    const insertOf = async () => (await mock.getState()).project.channels.find(c => c.id === want.kick)!.insert;
    for (const [dy, to] of [[-100, want.walk[0]], [-100, want.walk[1]], [-100, want.walk[2]], [100, want.walk[3]]]) {
      b.dispatchEvent(new WheelEvent('wheel', { deltaY: dy, bubbles: true, cancelable: true }));
      const t0 = Date.now();
      while ((await insertOf()) !== to) {
        if (Date.now() - t0 > 3000) throw new Error(`the wheel step never landed (wanted ${to})`);
        await new Promise(r => setTimeout(r, 10));
      }
    }
  }, { kick: kick.id, walk: [ins[1].id, ins[2].id, ins[3].id, ins[2].id] });
  await expect(box).toHaveText('2');
  // the mixer selects the insert the box walked to
  await expect(app.locator('.strip.on').first()).toContainText(ins[2].name);
  await pollEngine(app, s => s.project.channels!.find(c => c.id === kick.id)!.insert).toBe(ins[2].id);
  // the burst is one undo step (the in-page waits above kept it inside one gesture); Ctrl+Z
  // closes an open wheel gesture before it undoes regardless (undo() runs endWheelGestures)
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.channels!.find(c => c.id === kick.id)!.insert).toBe(null);
});

test('Add Channel lists every VST3 instrument and opens the sample library separately', async ({ app }) => {
  // A slow first scan with enough instruments to trigger the old vendor submenus.
  await app.evaluate(() => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    const pluginScan = mock.pluginScan.bind(mock);
    mock.pluginScan = async rescan => {
      await new Promise<void>(resolve => window.addEventListener('finish-test-plugin-scan', () => resolve(), { once: true }));
      const result = await pluginScan(rescan);
      const instruments = result.instruments!;
      const extra = Array.from({ length: 13 }, (_, i) => ({
        ...instruments[0], cid: 'extra-' + i, name: 'Extra instrument ' + (i + 1),
      }));
      return { ...result, instruments: [...instruments, ...extra] };
    };
  });

  await app.getByRole('button', { name: 'Browser', exact: true }).click();
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  const add = app.locator('.rackwin .addch');
  await add.click();
  const menu = app.locator('.ctxmenu').first();
  await expect(menu.getByText('Looking for installed instruments…')).toBeVisible();
  await expect(menu.locator('.devicon.own')).toHaveCount(4);
  await expect(menu.getByText('Kicks', { exact: true })).toHaveCount(0);

  await app.evaluate(() => window.dispatchEvent(new Event('finish-test-plugin-scan')));
  await expect(menu.locator('.devicon.ext.inst')).toHaveCount(17);
  await expect(menu.getByRole('menuitem', { name: 'Extra instrument 13', exact: true })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Serum FX', exact: true })).toHaveCount(0);
  await menu.getByRole('menuitem', { name: 'Serum', exact: true }).click();
  await pollEngine(app, s => s.project.channels?.some(c => c.kind === 'plugin' && c.plugin.name === 'Serum')).toBe(true);

  await add.click();
  await menu.getByRole('menuitem', { name: 'Browse Samples…', exact: true }).click();
  const library = app.locator('.browser');
  await expect(library.getByRole('textbox', { name: 'Search samples' })).toBeVisible();
  await expect(menu).toHaveCount(0);
});
