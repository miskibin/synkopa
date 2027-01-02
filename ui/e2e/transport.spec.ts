import type { Locator } from '@playwright/test';
import { VOL_UNITY } from '../src/api/types';
import { boxStays, centre, drag, expect, MOD, playing, pollEngine, test, toolbarSettled } from './fixtures';

test.describe('Transport', () => {
  test('the playheads, the position slider and the meters stand where the song and its level are', async ({ app }) => {
    await app.getByRole('button', { name: 'SONG', exact: true }).click();
    const slider = app.locator('.songpos');
    await slider.focus();
    await app.keyboard.press('Home');
    const head = app.locator('.phtile .phead').last();
    const at = async () => {
      const bw = await app.evaluate(async () => { const url = '/src/state/ui.ts'; return ((await import(/* @vite-ignore */ url)) as { U: { bw: number } }).U.bw; });
      const h = (await head.boundingBox())!, tile = (await app.locator('.phtile').last().boundingBox())!;
      return (h.x - tile.x) / bw;
    };
    const handle = async () => {
      const s = (await slider.boundingBox())!, c = await centre(slider.locator('.sphead'));
      const [now, max] = [Number(await slider.getAttribute('aria-valuenow')), Number(await slider.getAttribute('aria-valuemax'))];
      return Math.abs((c.x - s.x - 6) / (s.width - 12) - now / max);
    };
    await expect.poll(at).toBeCloseTo(0, 1);
    for (let i = 0; i < 3; i++) await app.keyboard.press('ArrowRight');
    await expect.poll(at).toBeCloseTo(12, 1);
    await expect.poll(handle).toBeLessThan(0.01);
    // past the end the slider's handle never widens the toolbar
    await app.keyboard.press('End');
    await expect.poll(handle).toBeLessThan(0.01);
    expect(await app.locator('.toolbar').evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);

    // silent, a cover hides the meter's colour and the peak line is out; playing, the line rides the peak
    const meter = app.locator('.strip[data-ins="0"] .meter').first(), cap = meter.locator('.peakcap');
    const top = async (of: Locator) => { const m = (await meter.boundingBox())!, c = (await of.boundingBox())!; return (c.y - m.y) / m.height; };
    await expect.poll(() => top(meter.locator('.mcover'))).toBeCloseTo(0, 2);
    await expect(cap).toHaveCSS('opacity', '0');
    await app.keyboard.press('Home');
    await app.keyboard.press('Space');
    await expect(cap).toHaveCSS('opacity', '1');
    await expect.poll(() => top(cap)).toBeLessThan(0.9);
    await app.keyboard.press('Space');
    await expect(cap).toHaveCSS('opacity', '0');
  });

  test('Main volume turns with a vertical drag only (FL); a double click or Alt+click resets it', async ({ app }) => {
    const knob = app.locator('.mainvol .miniknob');
    const current = () => app.evaluate(() => {
      const mock = (window as unknown as { __waveMock: { programVolume(): Promise<number> } }).__waveMock;
      return mock.programVolume();
    });
    const from = await centre(knob);
    // 150 px is the whole travel: 30 px up = +20 %
    await drag(app, from, { x: from.x, y: from.y - 30 }, { steps: 6 });
    await expect.poll(current).toBeCloseTo(VOL_UNITY + 0.2, 5);
    await drag(app, from, { x: from.x, y: from.y + 60 }, { steps: 6 });
    await expect.poll(current).toBeCloseTo(VOL_UNITY - 0.2, 5);
    // sideways does nothing
    await drag(app, from, { x: from.x + 40, y: from.y });
    await expect.poll(current).toBeCloseTo(VOL_UNITY - 0.2, 5);
    // the quick drags above were nudges, never a reset; a double click is
    await knob.dblclick();
    await expect.poll(current).toBe(VOL_UNITY);
    // a drag straight after it turns the knob again; Alt+click resets too
    await drag(app, from, { x: from.x, y: from.y + 30 }, { steps: 6 });
    await expect.poll(current).toBeCloseTo(VOL_UNITY - 0.2, 5);
    await knob.click({ modifiers: ['Alt'] });
    await expect.poll(current).toBe(VOL_UNITY);
  });

  test('Play stays put while the unsaved mark comes and goes (save, edit, save)', async ({ app }) => {
    await app.setViewportSize({ width: 1920, height: 900 });
    await app.evaluate(() => document.fonts.ready.then(() => undefined));
    const play = app.locator('.tbtransport');
    const mark = app.locator('.toolbar .projName');
    await app.keyboard.press(`${MOD}+s`);
    await pollEngine(app, s => s.dirty).toBe(false);
    await expect(mark).toBeHidden(); // hidden, yet keeping its room in the menus' column
    await toolbarSettled(app);
    const box = await play.boundingBox();

    const bpm = app.locator('.clockbox .bpm[role="button"]');
    const input = app.getByRole('textbox', { name: 'BPM' });
    await bpm.dblclick();
    await input.fill('97');
    await input.press('Enter');
    await pollEngine(app, s => s.dirty).toBe(true);
    await expect(app.locator('.toolbar .dirty')).toBeVisible();
    await toolbarSettled(app);
    await boxStays(play, box!);

    await app.keyboard.press(`${MOD}+s`);
    await pollEngine(app, s => s.dirty).toBe(false);
    await expect(mark).toBeHidden();
    await toolbarSettled(app);
    await boxStays(play, box!);
  });

  test('manual BPM accepts decimals and TAP stays under the cursor across digit counts', async ({ app }) => {
    // Keep the toolbar at its full layout. Responsive breakpoints have their own tests.
    await app.setViewportSize({ width: 1920, height: 900 });
    await app.evaluate(() => document.fonts.ready.then(() => undefined));
    const bpm = app.locator('.clockbox .bpm[role="button"]');
    const input = app.getByRole('textbox', { name: 'BPM' });
    const tap = app.locator('[data-tap]');

    await bpm.dblclick();
    await expect(input).toBeFocused();
    await input.fill('90');
    await input.press('Enter');
    await pollEngine(app, s => s.project.bpm).toBe(90);
    // the edit made the project dirty: its dot may refit the toolbar (not what this test is about)
    await expect(app.locator('.toolbar .dirty')).toBeVisible();
    await toolbarSettled(app);
    const tapBox = await tap.boundingBox();
    await bpm.dblclick();
    await expect(input).toBeFocused();
    await toolbarSettled(app); // the input's opening may itself refit: let it land before measuring
    await boxStays(tap, tapBox!);
    const openBox = await input.boundingBox();
    await input.fill('100,25');
    await boxStays(input, openBox!); // more digits, same box: the input never grows with its text
    await input.press('Enter');
    await pollEngine(app, s => s.project.bpm).toBe(100.25);
    await expect(bpm).toHaveText('100.25');
    await toolbarSettled(app);
    await boxStays(tap, tapBox!);
    await tap.click();
    await expect(tap).toHaveClass(/\bon\b/);

    await bpm.dblclick();
    await input.fill('1000');
    await input.press('Enter');
    await expect(input).toBeFocused();
    await input.press('Escape');
    await expect(input).toBeHidden();
    await pollEngine(app, s => s.project.bpm).toBe(100.25);

    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.bpm).toBe(90);
  });

  test('right-click changes the metronome sound and remembers it across reloads', async ({ app }) => {
    // reloading the app costs a second cold page load, which can take 20 s+ on a CI runner
    test.slow();
    const metro = app.locator('.metrobtn');
    const classic = app.getByRole('menuitemcheckbox', { name: 'Classic' });
    const wood = app.getByRole('menuitemcheckbox', { name: 'Wood' });
    await metro.click({ button: 'right' });
    await expect(classic).toBeChecked();
    await wood.click();
    await expect(metro).toHaveAttribute('aria-pressed', 'false');
    await metro.click({ button: 'right' });
    await expect(wood).toBeChecked();

    await app.reload();
    await metro.click({ button: 'right' });
    await expect(wood).toBeChecked();
    await app.keyboard.press('Escape');
    await metro.click();
    await expect(metro).toHaveAttribute('aria-pressed', 'true');
  });

  test('in SONG mode play runs the song clock, stop returns it to the start', async ({ app }) => {
    const play = app.locator('[data-act="play"]');
    const clock = app.getByText('1:1:1', { exact: true });
    await expect(clock).toBeVisible();
    await app.getByRole('button', { name: 'SONG', exact: true }).click();
    await expect(play).toHaveAttribute('title', 'Play / Stop (Space)');
    await play.click();
    await expect(play).toHaveClass(/\bplay\b/);
    await expect(clock).toBeHidden(); // the position moved on
    await app.getByRole('button', { name: /^Stop \(back to the start marker/ }).click();
    await expect(play).not.toHaveClass(/\bplay\b/);
    await expect(clock).toBeVisible();
    await pollEngine(app, s => s.transport.playing).toBe(false);
  });

  test('Space loops the pattern in PAT mode and plays the song in SONG mode', async ({ app }) => {
    const play = app.locator('[data-act="play"]');
    await expect(play).toHaveAttribute('title', /PAT mode/);
    await app.keyboard.press('Space');
    await expect(play).toHaveClass(/\bplay\b/);
    await expect(app.getByText(/Beat looping/)).toBeVisible();
    await app.keyboard.press('Space');
    await expect(play).not.toHaveClass(/\bplay\b/);
    await app.getByRole('button', { name: 'SONG', exact: true }).click();
    await expect(play).toHaveAttribute('title', 'Play / Stop (Space)');
    await app.keyboard.press('Space');
    await expect(play).toHaveClass(/\bplay\b/);
    await pollEngine(app, s => s.transport.playing).toBe(true);
    await app.keyboard.press('Space');
    await pollEngine(app, s => s.transport.playing).toBe(false);
  });

  test('Play keeps its pause bars when Record is armed mid-song', async ({ app }) => {
    const play = app.locator('[data-act="play"]'), icon = play.locator('path');
    await app.getByRole('button', { name: 'SONG', exact: true }).click();
    const triangle = await icon.getAttribute('d');
    await play.click();
    await playing(app, false);
    const bars = await icon.getAttribute('d');
    expect(bars).not.toBe(triangle);

    await app.locator('.toolbar button.rec').click();
    await playing(app, true);
    await expect(icon).toHaveAttribute('d', bars!);
    await play.click();
    await pollEngine(app, s => s.transport.playing).toBe(false);
    await expect(icon).toHaveAttribute('d', triangle!);
  });

  test('Play pauses the song in place and goes on from there; Stop goes back to the start marker', async ({ app }) => {
    const play = app.locator('[data-act="play"]'), slider = app.locator('.songpos');
    const at = async () => Number(await slider.getAttribute('aria-valuenow'));
    const sign = () => play.locator('path').getAttribute('d');
    await app.getByRole('button', { name: 'SONG', exact: true }).click();
    const triangle = await sign();
    await play.click();
    await expect(play).toHaveAttribute('title', /^Pause here/);
    expect(await sign()).not.toBe(triangle);
    await expect.poll(at).toBeGreaterThan(1);
    await play.click();
    await pollEngine(app, s => s.transport.playing).toBe(false);
    expect(await sign()).toBe(triangle);
    await expect(app.getByText(/^Paused/)).toBeVisible();
    const held = await at();
    expect(held).toBeGreaterThan(1);
    // Ctrl+Space goes on from there, and pauses again
    await app.keyboard.press('Control+Space');
    await pollEngine(app, s => s.transport.playing).toBe(true);
    await pollEngine(app, s => s.transport.startBeat).toBeGreaterThan(1);
    await expect.poll(at).toBeGreaterThan(held);
    await app.keyboard.press('Control+Space');
    await pollEngine(app, s => s.transport.playing).toBe(false);
    await expect.poll(at).toBeGreaterThan(held);
    await app.getByRole('button', { name: /^Stop \(back to the start marker/ }).click();
    await expect.poll(at).toBe(0);
  });
});
