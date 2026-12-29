import type { Page } from '@playwright/test';
import { centre, drag, engine, expect, MOD, playing, pollEngine, test } from './fixtures';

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

  // The gutter above the painted step still belongs to the same 32px row.
  await app.mouse.click(step0.x, step0.y - 12);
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
  // the whole burst goes out in ONE synchronous evaluate: four wheel dispatches back to back.
  // Each handler steps from the channel's current insert, and the previous step's op is already
  // applied to the store draft in place (applyLocal runs synchronously in wheelEdit), so the
  // walk is exact with no waiting between steps. The 450 ms quiet timer is a macrotask: it
  // cannot fire inside the synchronous burst, so the four updates ride one gesture however
  // loaded the runner is — the frames may only flush late, and the quiet's end() flushes the
  // rest; one begin, one end, one undo step.
  await app.evaluate(async want => {
    type Mock = { __waveMock: { getState(): Promise<{ project: { channels: { id: number; insert: number | null }[] } }>; endGesture(): Promise<void> } };
    const mock = (window as unknown as Mock).__waveMock;
    const insertOf = async () => (await mock.getState()).project.channels.find(c => c.id === want.kick)!.insert;
    // the burst is one undo step only while all four steps stay in one gesture, so wait for the
    // quiet's actual close (endGesture), not for a wall-clock guess — a stalled runner delays
    // timers and frames alike. While the gesture is open the landed state events are stashed
    // (edit.onStateEvent), so the store — and undo()'s canUndo guard with it — only settles
    // once the close is done: pressing Ctrl+Z earlier would silently undo nothing.
    let closed = false;
    const endGesture = mock.endGesture.bind(mock);
    mock.endGesture = async () => { await endGesture(); closed = true; };
    try {
      const tick = () => new Promise<void>(r => queueMicrotask(() => queueMicrotask(() => r())));
      for (const dy of [-100, -100, -100, 100]) {
        // re-query per step: a putChannel replaces the channel object, and the row may be
        // re-keyed with it — the fresh node's handler is the one that sees the stepped insert.
        // The between-step wait is microtasks only: they cannot let the quiet timer fire.
        const b = document.querySelector('.rackwin .cins')!;
        b.dispatchEvent(new WheelEvent('wheel', { deltaY: dy, bubbles: true, cancelable: true }));
        await tick();
      }
      const t0 = Date.now();
      while (!closed || (await insertOf()) !== want.walk[3]) {
        if (Date.now() - t0 > 3000) throw new Error('the wheel burst never settled');
        await new Promise(r => setTimeout(r, 10));
      }
    } finally { mock.endGesture = endGesture; }
  }, { kick: kick.id, walk: [ins[1].id, ins[2].id, ins[3].id, ins[2].id] });
  await expect(box).toHaveText('2');
  // the mixer selects the insert the box walked to
  await expect(app.locator('.strip.on').first()).toContainText(ins[2].name);
  await pollEngine(app, s => s.project.channels!.find(c => c.id === kick.id)!.insert).toBe(ins[2].id);
  // the burst is one undo step (the synchronous dispatch above kept it inside one gesture) and
  // the quiet has already closed it — undo() would end an open gesture first regardless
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
  await expect(menu.locator('.devicon.own')).toHaveCount(6);
  await expect(menu.getByRole('menuitem', { name: 'Synkopa Choir', exact: true })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Resonator', exact: true })).toBeVisible();
  await expect(menu.getByText('Kicks', { exact: true })).toHaveCount(0);

  await app.evaluate(() => window.dispatchEvent(new Event('finish-test-plugin-scan')));
  await expect(menu.locator('.devicon.ext.inst')).toHaveCount(18);
  await expect(menu.getByRole('menuitem', { name: 'Surge XT', exact: true })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Extra instrument 13', exact: true })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Serum FX', exact: true })).toHaveCount(0);
  await menu.getByRole('menuitem', { name: 'Serum', exact: true }).click();
  await pollEngine(app, s => s.project.channels?.some(c => c.kind === 'plugin' && c.plugin.name === 'Serum')).toBe(true);

  await add.click();
  await menu.getByRole('menuitem', { name: 'Browse Samples…', exact: true }).click();
  const library = app.locator('.browser');
  await expect(library.getByRole('textbox', { name: 'Search browser' })).toBeVisible();
  await expect(menu).toHaveCount(0);
});

test('Resonator records Material and selector automation, and undoes a Material drag in one step', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  const rack = app.locator('.rackwin');
  await rack.locator('.addch').click();
  await app.getByRole('menuitem', { name: 'Resonator', exact: true }).click();
  const panel = app.locator('.res-panel');
  const material = panel.getByRole('slider', { name: 'Material' });
  await expect(material).toBeVisible();

  const state = await engine(app);
  const channel = state.project.channels!.find(c => c.kind === 'resonator')!;
  const materialNow = (s: typeof state) => {
    const ch = s.project.channels?.find(c => c.id === channel.id);
    return ch?.kind === 'resonator' ? ch.resonator.material : undefined;
  };
  const box = (await material.boundingBox())!;
  const y = box.y + box.height / 2;
  await drag(app, { x: box.x + box.width * 0.3, y }, { x: box.x + box.width * 0.85, y });
  await pollEngine(app, s => materialNow(s) ?? 0).toBeGreaterThan(70);
  await app.getByRole('button', { name: 'Channel rack', exact: true }).focus();
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, materialNow).toBe(materialNow(state));

  await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await mock.transportSet({ recAudio: false, recNotes: false, recAutomation: true, rec: true, countIn: false });
    await mock.transportPlay(0);
  });
  await playing(app, true);
  await drag(app, { x: box.x + box.width * 0.3, y }, { x: box.x + box.width * 0.7, y });
  await panel.getByRole('button', { name: 'Pluck', exact: true }).click();
  await panel.getByRole('button', { name: 'Shimmer', exact: true }).click();
  await pollEngine(app, s => (s.project.automations ?? []).flatMap(a =>
    a.target.kind === 'resonator' && a.target.chanId === channel.id ? [a.target.param] : []).sort())
    .toEqual(['exciter', 'material', 'motionTarget']);
  await pollEngine(app, materialNow).toBe(materialNow(state));
});

test('Channel rack lanes: drag the loop line, a step past it stretches the loop, a triplet step size from the row menu', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const s = await engine(app);
  const pat = s.project.patterns[0];
  const hat = s.project.channels!.find(c => c.name === 'Hat')!;
  const live = async () => (await engine(app)).project.patterns.find(p => p.id === pat.id)!;
  const hatSteps = async () => (await live()).notes.filter(n => n.ch === hat.id).map(n => n.step).sort((a, b) => a - b);
  await app.evaluate(async ({ pattern, ch }) => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await mock.applyOps([{ op: 'putPattern', pattern: { ...pattern, notes: [...pattern.notes.filter(n => n.ch !== ch), { ch, step: 0, len: 1, trig: true }, { ch, step: 2, len: 1, trig: true }, { ch, step: 9, len: 1, trig: true }] } }]);
  }, { pattern: pat, ch: hat.id });

  // the row's end is a handle: find it by its cursor, sweeping in from the right
  const canvas = rack.locator('.rackgrid canvas').first();
  const grid = (await canvas.boundingBox())!;
  const row = await centre(rack.getByRole('button', { name: 'Drums Hat' }));
  let end = -1;
  for (let x = grid.x + grid.width - 1; x > grid.x; x -= 2) {
    await app.mouse.move(x, row.y);
    if (await canvas.evaluate(c => (c as HTMLElement).style.cursor) === 'ew-resize') { end = x; break; }
  }
  expect(end).toBeGreaterThan(grid.x);
  const stepPx = (end - grid.x) / 16;
  // drag it back to about step 3: a 3-step loop; the step past it (9) goes
  await drag(app, { x: end, y: row.y }, { x: grid.x + stepPx * 3, y: row.y }, { steps: 12 });
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBe(3);
  expect(await hatSteps()).toEqual([0, 2]);
  // one undo step brings the loop and the trimmed note back
  await app.keyboard.press(`${MOD}+z`);
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBeUndefined();
  await expect.poll(hatSteps).toEqual([0, 2, 9]);
  await app.keyboard.press(`${MOD}+Shift+z`);
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBe(3);

  // FL: lighting a step past the loop stretches the loop to take it in (one undo step)
  await app.mouse.click(grid.x + stepPx * 5.5, row.y);
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBe(6);
  expect(await hatSteps()).toEqual([0, 2, 5]);

  // the row menu: 1/16 triplets — the steps keep their numbers, now 4/6 of a 16th apart
  await rack.getByRole('button', { name: 'Drums Hat', exact: true }).click({ button: 'right' });
  await app.getByRole('menuitem', { name: /^Loop and step size/ }).hover();
  await app.getByRole('group', { name: 'Step' }).getByRole('button', { name: '1/16T' }).click();
  await expect.poll(async () => (await live()).channelRates?.[String(hat.id)]).toBe(6);
  const tri = await hatSteps();
  expect(tri[0]).toBe(0);
  expect(tri[1]).toBeCloseTo(4 / 3, 3);
  expect(tri[2]).toBeCloseTo(10 / 3, 3);
  expect((await live()).channelLoops?.[String(hat.id)]).toBe(6);
});

test('Channel rack loop button (FL): every channel loops at the next bar after its notes, again turns loops off', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const s = await engine(app);
  const pat = s.project.patterns[0];
  const hat = s.project.channels!.find(c => c.name === 'Hat')!;
  const live = async () => (await engine(app)).project.patterns.find(p => p.id === pat.id)!;
  // two bars: the Hat has one bar of notes, the kick a note in bar 2
  await app.evaluate(async ({ pattern, ch }) => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await mock.applyOps([{ op: 'putPattern', pattern: { ...pattern, minLen: 8, notes: [...pattern.notes.filter(n => n.ch !== ch), { ch, step: 2, len: 1, trig: true }] } }]);
  }, { pattern: pat, ch: hat.id });
  const button = rack.getByRole('button', { name: /^Loop every channel/ });
  await expect(button).toHaveAttribute('aria-pressed', 'false');
  await button.click();
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBe(16);
  expect((await live()).channelLoopModes?.[String(hat.id)]).toBe('bar');
  await expect(button).toHaveAttribute('aria-pressed', 'true');
  // a hat lit in bar 2 (past the loop) makes it a two-bar loop
  const grid = (await rack.locator('.rackgrid canvas').first().boundingBox())!;
  const row = await centre(rack.getByRole('button', { name: 'Drums Hat' }));
  await app.mouse.click(grid.x + grid.width * 0.6, row.y);
  await expect.poll(async () => (await live()).channelLoops?.[String(hat.id)]).toBe(32);
  await button.click();
  await expect.poll(async () => (await live()).channelLoops).toBeUndefined();
  expect((await live()).channelLoopModes).toBeUndefined();
});

test('Channel rack shows playing rows and clears them when playback stops', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const playing = app.locator('.rackwin .crow[data-playing]:not(.muted) .cname');
  await expect(playing).toHaveCount(0);
  const play = app.locator('[data-act="play"]');
  await play.click();
  await expect(playing.first()).toBeVisible();
  await play.click();
  await expect(playing).toHaveCount(0);
});

test('Channel rack stays inside the viewport when the studio narrows', async ({ app }) => {
  await app.setViewportSize({ width: 1600, height: 900 });
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  await expect(rack).toBeVisible();
  await app.setViewportSize({ width: 1024, height: 680 });
  await expect.poll(() => rack.evaluate(el => el.getBoundingClientRect().right)).toBeLessThanOrEqual(1024);
  expect(await rack.evaluate(el => el.getBoundingClientRect().left)).toBeGreaterThanOrEqual(0);
});

test('Channel rack divider previews without resizing the grid, remembers the width and resets', async ({ app }) => {
  const toggle = app.getByRole('button', { name: 'Channel rack' });
  await toggle.click();
  const rack = app.locator('.rackwin');
  const divider = rack.locator('.rackdivider');
  const grid = rack.locator('.rackgrid');
  const width = () => rack.locator('.rackleft').evaluate(el => el.clientWidth);
  const start = await width();
  const x = (await grid.boundingBox())!.x;
  const grip = await centre(divider);
  await app.mouse.move(grip.x, grip.y);
  await app.mouse.down();
  await app.mouse.move(grip.x + 48, grip.y, { steps: 12 });
  expect((await grid.boundingBox())!.x).toBe(x);
  expect((await centre(divider)).x).toBe(grip.x + 48);
  await app.mouse.up();
  await expect.poll(width).toBe(start + 48);
  expect((await grid.boundingBox())!.x).toBe(x + 48);

  const pat = (await engine(app)).project.patterns[0].id;
  const snare = (await engine(app)).project.channels!.find(c => c.name === 'Snare')!;
  const row = await centre(rack.getByRole('button', { name: 'Drums Snare' }));
  await app.mouse.click(x + 48 + 6, row.y);
  await expect.poll(() => stepsOf(app, pat, snare.id)).toContain(0);

  await toggle.click();
  await toggle.click();
  await expect.poll(width).toBe(start + 48);
  await divider.press('ArrowLeft');
  await expect.poll(width).toBe(start + 40);
  await divider.dblclick();
  await expect.poll(width).toBe(start);
});

test('Channel rack shows a pattern recording as it is played, past the end of the pattern', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const grid = app.locator('.rackwin canvas[data-rec-notes]');
  await expect(grid).toHaveAttribute('data-rec-notes', '0');
  const s = await engine(app);
  const pat = s.project.patterns[0], ch = s.project.channels!.find(c => !pat.notes.some(n => n.ch === c.id)) ?? s.project.channels![0];
  const mock = (f: string, a: unknown) => app.evaluate(([f, a]) => {
    const m = (window as unknown as { __waveMock: Record<string, (x: unknown) => Promise<unknown>> }).__waveMock;
    return m[f as string](a).then(() => {});
  }, [f, a] as const);
  await mock('transportSet', { recAudio: false, recNotes: true, rec: true, countIn: false });
  await mock('patternPlay', pat.id);
  for (const [i, key] of [60, 64, 67, 72].entries()) {
    await mock('typingNote', { ch: ch.id, key, vel: 0.8, on: true });
    await expect(grid).toHaveAttribute('data-rec-notes', String(i + 1)); // held, before it is let go
    await app.waitForTimeout(500);
    await mock('typingNote', { ch: ch.id, key, on: false });
  }
  // the row shows notes, not steps: a click opens the Piano roll and lights no step underneath
  const row = await centre(app.locator('.rackwin').getByRole('button', { name: ch.name }).first());
  const gridBox = (await grid.boundingBox())!;
  await app.mouse.click(gridBox.x + 6, row.y);
  await expect.poll(() => app.locator('.rollwin').count()).toBeGreaterThan(0);
  expect((await engine(app)).project.patterns[0].notes.filter(n => n.ch === ch.id && n.trig !== false)).toEqual([]);
  if (process.env.RACK_REC_SCREENSHOT) await app.screenshot({ path: process.env.RACK_REC_SCREENSHOT });
  await mock('patternPlay', null);
  await expect(grid).toHaveAttribute('data-rec-notes', '0');
  await pollEngine(app, st => st.project.patterns[0].notes.filter(n => n.ch === ch.id && n.trig === false).length).toBe(4);
});

test('Channel rack: + Channel stands in the name column, and the select light sits between the name and the steps', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rack = app.locator('.rackwin');
  const box = async (sel: string) => (await rack.locator(sel).first().boundingBox())!;
  const name = await box('.crow .cname'), add = await box('.addch');
  expect(Math.abs(add.x - name.x)).toBeLessThanOrEqual(1);
  expect(Math.abs(add.width - name.width)).toBeLessThanOrEqual(1);
  // a selected row stands exactly where the others do
  const xs = await rack.locator('.crow .cname').evaluateAll(els => els.map(e => e.getBoundingClientRect().x));
  expect(new Set(xs).size).toBe(1);
  const light = await box('.rksel'), grid = await box('.rackgrid');
  expect(light.x).toBeGreaterThanOrEqual(name.x + name.width);
  expect(light.x + light.width).toBeLessThanOrEqual(grid.x);
  // the light selects its channel, the divider beside it does not take the click
  const lights = rack.locator('.rksel');
  for (const x of [2, light.width - 2]) {
    await lights.nth(0).click();
    await lights.nth(2).click({ position: { x, y: 18 } });
    await expect(lights.nth(2)).toHaveAttribute('aria-pressed', 'true');
    await expect(lights.nth(0)).toHaveAttribute('aria-pressed', 'false');
  }
  // the graph's columns stand under the steps
  await rack.getByTitle(/graph/i).first().click();
  expect(Math.abs((await box('.lanecv')).x - grid.x)).toBeLessThanOrEqual(1);
});
