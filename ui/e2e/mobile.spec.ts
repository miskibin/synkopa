import { engine, expect, pollEngine, test as base } from './fixtures';

// the browser demo's phone view: opened as `?mobile`, sideways on a phone
const test = base.extend({});
test.use({ viewport: { width: 844, height: 390 }, hasTouch: true });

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

test('Phone view: tabs switch between Channel rack, Playlist and Mixer; PAT / SONG sets what Play plays', async ({ page }) => {
  await page.goto('/?mobile');
  const shell = page.getByTestId('mobile-shell');
  const tab = (name: string) => shell.getByRole('tab', { name, exact: true });
  await expect(tab('Channel rack')).toHaveAttribute('aria-selected', 'true');
  await expect(shell.locator('.rackwin')).toBeVisible();

  await tab('Playlist').tap();
  await expect(tab('Playlist')).toHaveAttribute('aria-selected', 'true');
  await expect(shell.locator('.plwrap')).toBeVisible();
  await expect(shell.locator('.rackwin')).toHaveCount(0);
  const wrap = (await shell.locator('.plwrap').boundingBox())!;
  expect(wrap.x + wrap.width).toBeLessThanOrEqual(844);
  expect(wrap.y + wrap.height).toBeLessThanOrEqual(390);

  await tab('Mixer').tap();
  await expect(shell.locator('.mixdock')).toBeVisible();
  await expect(shell.locator('.plwrap')).toHaveCount(0);
  const mix = (await shell.locator('.mixdock').boundingBox())!;
  expect(mix.x + mix.width).toBeLessThanOrEqual(844);
  expect(mix.y + mix.height).toBeLessThanOrEqual(390);

  await tab('Channel rack').tap();
  await expect(shell.locator('.rackwin')).toBeVisible();

  const song = shell.getByRole('button', { name: 'SONG', exact: true }), pat = shell.getByRole('button', { name: 'PAT', exact: true });
  await song.tap();
  await expect(song).toHaveAttribute('aria-pressed', 'true');
  await expect(pat).toHaveAttribute('aria-pressed', 'false');
  await pat.tap();
  await expect(pat).toHaveAttribute('aria-pressed', 'true');
});

test('Phone view: held upright it asks to turn the phone', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/?mobile');
  await expect(page.locator('.mobturn')).toBeVisible();
  await page.setViewportSize({ width: 844, height: 390 });
  await expect(page.locator('.mobturn')).toBeHidden();
});
