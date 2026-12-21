import { engine, expect, pollEngine, test as base } from './fixtures';

// the browser demo's phone view: opened as `?mobile`, on a phone held sideways or upright
const test = base.extend({});
test.use({ viewport: { width: 844, height: 390 }, hasTouch: true });
// the first tap asks for full screen (state/mobile.ts): a test browser that took it cannot be
// resized by the next test, so the request is refused here like a browser without full screen
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => { Element.prototype.requestFullscreen = () => Promise.reject(new Error('no full screen in tests')); });
});

test('Phone view: only the transport bar and the Channel Rack; a tap lights a step, tempo and play work', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  await expect(shell).toBeVisible();
  // nothing of the desktop window is on screen
  await expect(page.locator('.toolbar')).toHaveCount(0);
  await expect(page.locator('.stage')).toHaveCount(0);
  const rack = shell.locator('.rackwin');
  await expect(rack).toBeVisible();
  // the pattern and its length, mute and name: no knobs, swing, graph or status hints
  await expect(rack.locator('.miniknob').first()).toBeHidden();
  await expect(rack.locator('.numf')).toBeHidden();
  await expect(rack.locator('.pstatus')).toBeHidden();
  await expect(rack.locator('.patname')).toBeVisible();
  // the rack fills the width and stays inside the screen
  const box = (await rack.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(844);
  expect(box.y + box.height).toBeLessThanOrEqual(390);
  await page.screenshot({ path: process.env.MOBILE_SHOT ?? 'e2e/.results/mobile.png' });

  const s = await engine(page);
  const pat = s.project.patterns[0].id;
  const snare = s.project.channels!.find(c => c.name === 'Snare')!;
  const stepsOf = async () => (await engine(page)).project.patterns.find(p => p.id === pat)!.notes.filter(n => n.ch === snare.id).map(n => n.step);
  const before = await stepsOf();
  expect(before).not.toContain(0);
  const canvases = await rack.locator('canvas').evaluateAll(cs => cs.map(c => c.getBoundingClientRect()).map(r => ({ x: r.x, w: r.width })).sort((a, b) => b.w - a.w)[0]);
  const row = (await rack.getByRole('button', { name: 'Drums Snare' }).boundingBox())!;
  await page.touchscreen.tap(canvases.x + 16, row.y + row.height / 2);
  await expect.poll(stepsOf).toContain(0);

  // a tap on a lit step puts it out (a finger has no right button); the Kick's first step is lit
  const kick = s.project.channels!.find(c => c.name === 'Kick')!;
  const kickSteps = async () => (await engine(page)).project.patterns.find(p => p.id === pat)!.notes.filter(n => n.ch === kick.id).map(n => n.step);
  expect(await kickSteps()).toContain(0);
  const kickRow = (await rack.getByRole('button', { name: 'Drums Kick' }).boundingBox())!;
  await page.touchscreen.tap(canvases.x + 16, kickRow.y + kickRow.height / 2);
  await expect.poll(kickSteps).not.toContain(0);

  const bpm = s.project.bpm;
  await shell.getByRole('button', { name: 'Tempo +1 BPM' }).tap();
  await pollEngine(page, st => st.project.bpm).toBe(Math.round(bpm) + 1);
  await shell.getByRole('button', { name: 'Tempo −1 BPM' }).tap();
  await pollEngine(page, st => st.project.bpm).toBe(Math.round(bpm));

  const play = shell.locator('[data-act="play"]');
  await play.tap();
  await expect(play).toHaveClass(/play/);
  await expect(rack.locator('.crow[data-playing]:not(.muted) .cname').first()).toBeVisible();
  await play.tap();
  await expect(play).not.toHaveClass(/play/);
  expect(errors).toEqual([]);
});

test('Phone view: PAT shows the Channel rack, SONG the Playlist, MIX the Mixer; PAT / SONG set what Play plays', async ({ page }) => {
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  const pat = shell.getByRole('tab', { name: 'Channel rack' }), song = shell.getByRole('tab', { name: 'Playlist' });
  await expect(pat).toHaveAttribute('aria-selected', 'true');
  await expect(shell.locator('.rackwin')).toBeVisible();
  // one switch: PAT, SONG and MIX
  await expect(shell.getByRole('tab')).toHaveCount(3);

  await song.tap();
  await expect(song).toHaveAttribute('aria-selected', 'true');
  await expect(pat).toHaveAttribute('aria-selected', 'false');
  await expect(shell.locator('.plwrap')).toBeVisible();
  await expect(shell.locator('.rackwin')).toHaveCount(0);
  const wrap = (await shell.locator('.plwrap').boundingBox())!;
  expect(wrap.x + wrap.width).toBeLessThanOrEqual(844);
  expect(wrap.y + wrap.height).toBeLessThanOrEqual(390);
  // only Draw and Delete; no Snap or edge mode
  await expect(shell.locator('.pltools .seg button')).toHaveCount(2);
  await expect(shell.locator('.pltools .gridchip')).toHaveCount(0);
  // Play plays the song now
  const play = shell.locator('[data-act="play"]');
  await play.tap();
  await pollEngine(page, st => st.transport.playing).toBe(true);
  await play.tap();
  await pollEngine(page, st => st.transport.playing).toBe(false);

  // MIX shows the Mixer and keeps SONG as what Play plays; PAT goes back to the rack
  const mix = shell.getByRole('tab', { name: 'Mixer' });
  await mix.tap();
  await expect(mix).toHaveAttribute('aria-selected', 'true');
  await expect(shell.locator('.mixdock')).toBeVisible();
  await expect(shell.locator('.plwrap')).toHaveCount(0);
  const m = (await shell.locator('.mixdock').boundingBox())!;
  expect(m.x + m.width).toBeLessThanOrEqual(844);
  expect(m.y + m.height).toBeLessThanOrEqual(390);
  await expect(song).toHaveClass(/\bon\b/);
  // faders, mutes and the effects: no presets, routing or knobs
  await expect(shell.locator('.fxchain .chainbtn')).toBeHidden();
  await expect(shell.locator('.routelane')).toBeHidden();
  await expect(shell.locator('.strip .kn').first()).toBeHidden();

  await pat.tap();
  await expect(pat).toHaveAttribute('aria-selected', 'true');
  await expect(shell.locator('.rackwin')).toBeVisible();
  await expect(shell.locator('.plwrap, .mixdock')).toHaveCount(0);
});

test('Phone view: the Playlist scrollbars scroll but do not zoom, and nothing resizes', async ({ page }) => {
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  await shell.getByRole('tab', { name: 'Playlist' }).tap();
  const bar = shell.locator('.zbar.plv'), thumb = bar.locator('.zthumb');
  await expect(bar).toBeVisible();
  // a finger-wide bar
  expect((await bar.boundingBox())!.width).toBeGreaterThanOrEqual(30);
  await expect(shell.locator('.zgrip').first()).toBeHidden();
  await expect(shell.locator('.hsplit')).toBeHidden();
  const before = (await thumb.boundingBox())!;
  // a drag from the very top of the thumb, where the zoom end is on a desktop: it scrolls, the thumb keeps its size
  await bar.evaluate((el, b) => {
    const x = b.x + b.width / 2;
    const grip = el.querySelector('.zgrip.lo') as HTMLElement;
    const ev = (type: string, y: number) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 3, pointerType: 'touch', isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y });
    grip.dispatchEvent(ev('pointerdown', b.y + 1));
    for (const dy of [10, 30, 60]) window.dispatchEvent(ev('pointermove', b.y + 1 + dy));
    window.dispatchEvent(ev('pointerup', b.y + 61));
  }, before);
  const after = (await thumb.boundingBox())!;
  expect(Math.abs(after.height - before.height)).toBeLessThan(1);
  expect(after.y).toBeGreaterThan(before.y);
});

test('Phone view: rows that do not fit get a wide scrollbar beside the rack', async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 250 }); // five rows do not fit under the bar
  await page.goto('/?mobile');
  const rack = page.getByTestId('mobile-shell').locator('.rackwin');
  await expect(rack).toBeVisible();
  await expect(rack.locator('.rackdivider')).toBeHidden(); // the name column does not resize
  const list = rack.locator('.rackleft > div').first();
  const offset = () => list.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).m42);
  const bar = rack.getByRole('scrollbar', { name: 'Scroll the channels' });
  const b = (await bar.boundingBox())!;
  expect(b.width).toBeGreaterThanOrEqual(28);
  // a tap low on the track jumps there
  await page.touchscreen.tap(b.x + b.width / 2, b.y + b.height - 4);
  await expect.poll(offset).toBeLessThan(0);
});

test('Phone view: works upright; a swipe on the steps scrolls the pattern instead of painting', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  const rack = shell.locator('.rackwin');
  await expect(rack).toBeVisible();
  // the bar wraps instead of running off the screen, and the names leave room for the steps
  const overflow = await shell.evaluate(el => [...el.querySelectorAll('.mobbar *')].filter(c => c.getBoundingClientRect().right > innerWidth + 0.5).length);
  expect(overflow).toBe(0);
  await expect(shell.getByRole('button', { name: 'Tempo +1 BPM' })).toBeInViewport();
  expect((await rack.locator('.rackleft').boundingBox())!.width).toBeLessThanOrEqual(390 * 0.3 + 1);
  await page.screenshot({ path: process.env.MOBILE_UPRIGHT_SHOT ?? 'e2e/.results/mobile-upright.png' });

  const notes = async () => JSON.stringify((await engine(page)).project.patterns.map(p => p.notes));
  const before = await notes();
  const grid = rack.locator('canvas').first();
  const g = (await grid.boundingBox())!;
  const thumb = rack.locator('.hbar > div');
  const left = () => thumb.evaluate(el => parseFloat((el as HTMLElement).style.left));
  expect(await left()).toBe(0);
  // a finger swiping left and down across the steps: the grid scrolls, nothing is drawn
  await grid.evaluate((el, at) => {
    const ev = (type: string, dx: number, dy: number) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 9, pointerType: 'touch', isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: at.x + dx, clientY: at.y + dy });
    el.dispatchEvent(ev('pointerdown', 0, 0));
    for (const d of [-6, -30, -80, -140]) window.dispatchEvent(ev('pointermove', d, d / 4));
    window.dispatchEvent(ev('pointerup', -140, -35));
  }, { x: g.x + g.width - 20, y: g.y + 30 });
  await expect.poll(left).toBeGreaterThan(0);
  expect(await notes()).toBe(before);
  // the scrollbar's thumb follows a finger too (the browser no longer takes the touch for a pan)
  expect(await thumb.evaluate(el => getComputedStyle(el).touchAction)).toBe('none');
});

test('Phone view: a finger on empty Playlist lanes scrolls it; a tap there still places the pattern', async ({ page }) => {
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  await shell.getByRole('tab', { name: 'Playlist' }).tap();
  const grid = shell.locator('.gridCanvas:not(.gridOverlay)');
  await expect(grid).toBeVisible();
  const clips = async () => (await engine(page)).project.clips.length;
  const n = await clips();
  const view = shell.locator('.plscroll');
  const pos = () => view.evaluate(el => [el.scrollLeft, el.scrollTop]);
  const g = (await view.boundingBox())!;
  // the lowest lane of the demo is empty: a swipe up and left there
  const at = { x: g.x + g.width - 60, y: g.y + g.height - 30 };
  await grid.evaluate((el, at) => {
    const ev = (type: string, d: number) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 11, pointerType: 'touch', isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: at.x - d, clientY: at.y - d / 3 });
    el.dispatchEvent(ev('pointerdown', 0));
    for (const d of [5, 30, 90, 180]) window.dispatchEvent(ev('pointermove', d));
    window.dispatchEvent(ev('pointerup', 180));
  }, at);
  await expect.poll(async () => (await pos())[0]).toBeGreaterThan(100);
  expect(await clips()).toBe(n);
  await page.touchscreen.tap(at.x, at.y);
  await expect.poll(clips).toBe(n + 1);
});

test('Phone view: swiping the channel list scrolls rows that do not fit; tapping a name opens its window over the whole screen', async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 250 }); // five rows do not fit under the bar
  await page.goto('/?mobile');
  const rack = page.getByTestId('mobile-shell').locator('.rackwin');
  await expect(rack).toBeVisible();
  const list = rack.locator('.rackleft > div').first();
  const offset = () => list.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).m42);
  expect(await offset()).toBe(0);
  const name = rack.locator('button.cname', { hasText: 'Bass' });
  // a swipe: pointer events of a finger, up the list
  await name.evaluate(el => {
    const r = el.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2;
    const ev = (type: string, dy: number) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: 'touch', isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y + dy });
    el.dispatchEvent(ev('pointerdown', 0));
    for (const dy of [-8, -20, -40]) window.dispatchEvent(ev('pointermove', dy));
    window.dispatchEvent(ev('pointerup', -40));
  });
  await expect.poll(offset).toBeLessThan(0);
  // FL: a tap on the name opens the channel's window, here over the whole screen; no Piano roll
  await name.tap();
  await expect(name).toHaveClass(/sel/);
  const w = page.locator('.mobwins .win.chanwin');
  await expect(w).toBeVisible();
  const r = (await w.boundingBox())!;
  expect(r.x).toBe(0); expect(r.y).toBe(0); expect(r.width).toBe(844); expect(r.height).toBe(250);
  await expect(page.locator('.rollwin')).toHaveCount(0);
  // what does not fit the phone's height scrolls inside the window
  expect(await w.evaluate(el => { const b = el.querySelector(':scope > :not(.winhd)') as HTMLElement; return getComputedStyle(b).overflowY; })).toBe('auto');
  await w.locator('.closebtn').first().tap();
  await expect(page.locator('.mobwins .win')).toHaveCount(0);
});

test('Phone view: an effect in the Mixer opens over the whole screen, one window at a time', async ({ page }) => {
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  await shell.getByRole('tab', { name: 'Mixer' }).tap();
  // the demo's Vocal strip has an effect on it
  await shell.locator('.strip .nm', { hasText: 'Vocal' }).first().tap();
  const slot = shell.locator('.fxchain .slot:not(.addslot)').first();
  await expect(slot).toBeVisible();
  await slot.locator('.fxart').tap();
  const fx = page.locator('.mobwins .win.fxwin');
  await expect(fx).toBeVisible();
  const r = (await fx.boundingBox())!;
  expect(r.x).toBe(0); expect(r.width).toBe(844);
  await page.evaluate(() => (document.querySelector('.mobwins .fxwin .closebtn') as HTMLElement).click());
  await expect(page.locator('.mobwins .win')).toHaveCount(0);
});

test.describe('on a phone', () => {
  test.use({ isMobile: true });
  test('opens straight into the phone view, without the guided start', async ({ page }) => {
    await page.goto('/');
    await expect(page.getByTestId('mobile-shell')).toBeVisible();
    await expect(page.locator('.toolbar')).toHaveCount(0);
    await expect(page.locator('.guide')).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.dataset.mobile)).toBe('');
    expect(await page.evaluate(() => document.querySelector('meta[name="viewport"]')!.getAttribute('content'))).toContain('user-scalable=no');
  });
});
