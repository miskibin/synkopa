import { expect, MOD, test } from './fixtures';

const layout = (page: import('@playwright/test').Page) => page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}'));

test.describe('Windows', () => {
  test('the command palette identifies each dock target and moves the named panel', async ({ app }) => {
    await app.keyboard.press(`${MOD}+k`);
    const query = app.getByRole('searchbox', { name: 'Find a command' });
    await query.fill('dock');
    const options = app.getByRole('option', { name: /^Dock / });
    const labels = ['Channel rack', 'Piano roll', 'Mixer', 'Undo history'].flatMap(panel => [
      `Dock ${panel} left`, `Dock ${panel} right`, `Dock ${panel} at the bottom`,
    ]);
    await expect(options.locator('.name')).toHaveText(labels);
    await query.fill('rack right dock');
    await app.getByRole('option', { name: /^Dock Channel rack right\b/ }).click();

    const rack = app.locator('.rackwin');
    await expect(rack).toHaveClass(/\bdocked\b/);
    await expect.poll(async () => JSON.stringify((await layout(app)).dock.right)).toContain('rack');
    await rack.locator('.winhd').getByText('Channel rack', { exact: true }).click({ button: 'right' });
    await expect(app.getByRole('menuitemcheckbox', { name: 'Dock right', exact: true })).toHaveAttribute('aria-checked', 'true');
    await app.keyboard.press('Escape');

    await app.keyboard.press(`${MOD}+k`);
    await query.fill('float rack');
    await app.getByRole('option', { name: /^Float Channel rack as a window\b/ }).click();
    await expect(rack).toBeVisible();
    await expect(rack).not.toHaveClass(/\bdocked\b/);
  });

  test('the Channel rack opens floating, docks, floats again and closes', async ({ app }) => {
    const toggle = app.getByRole('button', { name: 'Channel rack' });
    const rack = app.locator('.rackwin');
    await expect(rack).toBeHidden();
    await toggle.click();
    await expect(rack).toBeVisible();
    await expect(rack).not.toHaveClass(/\bdocked\b/);

    await rack.getByRole('button', { name: /^Dock on the left/ }).click();
    await expect(rack).toHaveClass(/\bdocked\b/);
    await expect(rack.getByRole('button', { name: /^Float as a window/ })).toHaveAttribute('aria-pressed', 'true');
    // the layout survives a restart
    await expect.poll(async () => JSON.stringify((await layout(app)).dock.left)).toContain('rack');

    await rack.getByRole('button', { name: /^Float as a window/ }).click();
    await expect(rack).not.toHaveClass(/\bdocked\b/);
    await expect.poll(async () => JSON.stringify((await layout(app)).dock.left)).not.toContain('rack');

    await rack.getByRole('button', { name: 'Close (Esc)' }).click();
    await expect(rack).toBeHidden();
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  });

  test('the Mixer hides and shows from its own button, the toolbar and F9', async ({ app }) => {
    const mixer = app.getByRole('button', { name: 'Mixer', exact: true });
    const strips = app.locator('.strip[data-ins="0"]');
    await expect(strips).toBeVisible();
    await app.getByRole('button', { name: /^Hide the mixer/ }).click();
    await expect(strips).toBeHidden();
    await expect(mixer).toHaveAttribute('aria-pressed', 'false');
    await mixer.click();
    await expect(strips).toBeVisible();
    await app.keyboard.press('F9');
    await expect(strips).toBeHidden();
    await app.keyboard.press('F9');
    await expect(strips).toBeVisible();
    await expect(mixer).toHaveAttribute('aria-pressed', 'true');
  });

  test('the Piano roll opens maximised and restores to a window', async ({ app }) => {
    await app.keyboard.press('F7');
    const roll = app.locator('.rollwin');
    await expect(roll).toBeVisible();
    const full = (await roll.boundingBox())!;
    const restore = roll.getByRole('button', { name: /^Restore the window size/ });
    await expect(restore).toHaveAttribute('aria-pressed', 'true');
    await restore.click();
    await expect.poll(async () => (await roll.boundingBox())!.width).toBeLessThan(full.width);
    await roll.getByRole('button', { name: /^Maximize/ }).click();
    await expect.poll(async () => (await roll.boundingBox())!.width).toBe(full.width);
    await roll.getByRole('button', { name: 'Close (Esc)' }).click();
    await expect(roll).toBeHidden();
  });

  test('a window dragged to the top edge snaps to maximized, and a drag off the top restores it', async ({ app }) => {
    await app.keyboard.press('F7');
    const roll = app.locator('.rollwin');
    await expect(roll).toBeVisible();
    const full = (await roll.boundingBox())!;
    await roll.getByRole('button', { name: /^Restore the window size/ }).click();
    await expect.poll(async () => (await roll.boundingBox())!.width).toBeLessThan(full.width);
    const small = (await roll.boundingBox())!;
    // the empty part of the title bar (the spacer between its tools and the window buttons)
    const grab = (await roll.locator('.winhd > div[style*="flex"]').first().boundingBox())!;
    const gx = grab.x + grab.width / 2, gy = grab.y + grab.height / 2;
    await app.mouse.move(gx, gy);
    await app.mouse.down();
    await app.mouse.move(gx + 40, gy + 40, { steps: 4 });
    // not at the top yet: no maximize preview
    await expect(app.locator('.maxpreview')).toHaveCount(0);
    await app.mouse.move(gx + 40, 2, { steps: 6 });
    await expect(app.locator('.maxpreview')).toBeVisible();
    await app.mouse.up();
    await expect(app.locator('.maxpreview')).toHaveCount(0);
    await expect(roll.getByRole('button', { name: /^Restore the window size/ })).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(async () => (await roll.boundingBox())!.width).toBe(full.width);
    // a maximized window dragged comes off at its window size; snapped back, restore still knows that size
    const g2 = (await roll.locator('.winhd > div[style*="flex"]').first().boundingBox())!;
    await app.mouse.move(g2.x + g2.width / 2, g2.y + g2.height / 2);
    await app.mouse.down();
    await app.mouse.move(g2.x + g2.width / 2 + 30, g2.y + 120, { steps: 6 });
    await expect.poll(async () => Math.round((await roll.boundingBox())!.width)).toBe(Math.round(small.width));
    await app.mouse.move(g2.x + g2.width / 2 + 30, 2, { steps: 6 });
    await app.mouse.up();
    await expect.poll(async () => (await roll.boundingBox())!.width).toBe(full.width);
    // restore goes back to the size and place it had before the drag
    await roll.getByRole('button', { name: /^Restore the window size/ }).click();
    await expect.poll(async () => { const b = (await roll.boundingBox())!; return [b.width, b.height].map(Math.round); })
      .toEqual([small.width, small.height].map(Math.round));
  });

  test('Esc works the same in every window: first the selection, then the window itself', async ({ app }) => {
    const plBtn = app.getByRole('button', { name: 'Playlist', exact: true });
    await expect(plBtn).toHaveAttribute('aria-pressed', 'true');
    // the Piano roll: Esc closes it (it has the keyboard when it opens)
    await app.keyboard.press('F7');
    await expect(app.locator('.rollwin')).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(app.locator('.rollwin')).toBeHidden();
    // the Playlist: a press on its grid gives it the keyboard; Esc lets go of the selection first …
    const view = (await app.locator('.plscroll').first().boundingBox())!;
    await app.mouse.click(view.x + view.width - 80, view.y + view.height - 40, { button: 'middle' });
    await app.keyboard.press(`${MOD}+a`);
    await app.keyboard.press('Escape');
    await expect(plBtn).toHaveAttribute('aria-pressed', 'true');
    // … then hides the Playlist, saying how to get it back
    await app.keyboard.press('Escape');
    await expect(plBtn).toHaveAttribute('aria-pressed', 'false');
    await expect(app.getByText(/Playlist hidden — F5/)).toBeVisible();
    await app.keyboard.press('F5');
    await expect(plBtn).toHaveAttribute('aria-pressed', 'true');
  });

  for (const added of [0, 3]) test(`a window dragged to any part of an edge docks there, as on the desktop${added ? ', a rack with more channels too' : ''}`, async ({ app }) => {
    await app.keyboard.press('F6');
    // the rack grows to show all its rows, so the preview has to say so
    for (let i = 0; i < added; i++) {
      await app.locator('.rackwin .addch').click();
      await app.getByRole('menuitem', { name: 'Resonator', exact: true }).click();
      await app.locator('.chanwin').last().locator('.closebtn').click();
      await expect(app.locator('.chanwin')).toHaveCount(0);
    }
    const rack = app.locator('.rackwin'), preview = app.locator('.dockpreview');
    const grip = async () => { const b = (await rack.locator('.winhd > div[style*="flex"]').first().boundingBox())!; return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
    const inDock = async () => { const d = (await layout(app)).dock ?? {}; return ['left', 'right', 'bottom'].filter(e => (d[e] ?? []).flat().some((p: { id: string }) => p.id === 'rack')); };
    // far from the arrows, which sit at the middle of each edge
    for (const [edge, x, y] of [['right', 1596, 180], ['left', 3, 200], ['bottom', 300, 897]] as const) {
      const g = await grip();
      await app.mouse.move(g.x, g.y);
      await app.mouse.down();
      await app.mouse.move(800, 300, { steps: 5 });
      await expect(preview).toHaveCount(0);
      await app.mouse.move(x, y, { steps: 5 });
      await expect(preview).toBeVisible();
      const area = (await preview.boundingBox())!;
      await app.mouse.up();
      await expect(preview).toHaveCount(0);
      await expect(rack).toHaveClass(/docked/);
      await expect.poll(inDock).toEqual([edge]);
      // it lands where the preview showed it (within the preview's border and the splitter)
      const b = (await rack.boundingBox())!;
      expect(Math.abs(b.x - area.x)).toBeLessThanOrEqual(8);
      expect(Math.abs(b.y - area.y)).toBeLessThanOrEqual(8);
    }
    // dropped away from the edges it floats
    const g = await grip();
    await app.mouse.move(g.x, g.y);
    await app.mouse.down();
    await app.mouse.move(800, 300, { steps: 5 });
    await app.mouse.up();
    await expect(rack).not.toHaveClass(/docked/);
  });

  test('a drag that begins at an edge docks there only after leaving it', async ({ app }) => {
    await app.keyboard.press('F6');
    const rack = app.locator('.rackwin'), preview = app.locator('.dockpreview');
    const b = (await rack.locator('.winhd > div[style*="flex"]').first().boundingBox())!;
    const x = b.x + b.width / 2, y = b.y + b.height / 2, box = (await rack.boundingBox())!;
    // park the window with its title bar's grip just inside the left edge, then grab it at the edge
    await app.mouse.move(x, y);
    await app.mouse.down();
    await app.mouse.move(40, 300, { steps: 6 });
    await app.mouse.up();
    await expect(rack).not.toHaveClass(/docked/);
    await app.mouse.move(20, 300);
    await app.mouse.down();
    await app.mouse.move(15, 400, { steps: 6 });
    await expect(app.locator('.dockguide')).toHaveCount(3);
    await expect(preview).toHaveCount(0);
    await app.mouse.move(200, 400, { steps: 4 });
    await app.mouse.move(5, 400, { steps: 4 });
    await expect(preview).toBeVisible();
    await app.mouse.move(400, 400, { steps: 4 });
    await expect(preview).toHaveCount(0);
    await app.mouse.up();
    await expect(rack).not.toHaveClass(/docked/);
    // leaving through the arrow, which reaches further in than the edge does, counts as leaving too
    const grab = (await rack.locator('.winhd > div[style*="flex"]').first().boundingBox())!;
    await app.mouse.move(grab.x + grab.width / 2, grab.y + grab.height / 2);
    await app.mouse.down();
    await app.mouse.move(40, 300, { steps: 6 });
    await app.mouse.up();
    await app.mouse.move(20, 300);
    await app.mouse.down();
    await app.mouse.move(20, 480, { steps: 6 });
    await app.mouse.move(40, 480, { steps: 4 });
    await app.mouse.move(20, 480, { steps: 4 });
    await app.mouse.move(5, 400, { steps: 4 });
    await expect(preview).toBeVisible();
    await app.mouse.move(400, 400, { steps: 4 });
    await app.mouse.up();
    await expect(rack).not.toHaveClass(/docked/);
    expect((await rack.boundingBox())!.width).toBe(box.width);
  });

  test("the Playlist's grip strips beside its overview drag it out as a window", async ({ app }) => {
    const gaps = app.locator('.plbar > .plgap');
    await expect(gaps).toHaveCount(2);
    for (const g of await gaps.all()) expect((await g.boundingBox())!.width).toBeGreaterThanOrEqual(14);
    const r = (await gaps.nth(1).boundingBox())!;
    await app.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
    await app.mouse.down();
    await app.mouse.move(r.x - 200, r.y + 160, { steps: 8 });
    await app.mouse.up();
    await expect(app.locator('.plwin:not(.docked)')).toBeVisible();
  });
});
