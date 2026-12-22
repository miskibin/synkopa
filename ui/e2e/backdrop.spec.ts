import { expect, test } from './fixtures';

// The workspace background behind floating windows: the Customize panel on the backdrop picks a
// style (mouse or arrow keys), its look options apply at once and persist, and the panel closes
// with Escape.
test('customize the workspace background from the backdrop itself', async ({ app }) => {
  await app.getByRole('button', { name: 'Playlist', exact: true }).click();
  const bd = app.locator('[data-playlist-backdrop]');
  await expect(bd).toBeVisible();

  await bd.hover({ position: { x: 300, y: 200 } });
  const gear = app.locator('.bd-gear');
  await gear.click();
  const panel = app.getByRole('dialog', { name: 'Workspace background' });
  await expect(panel).toBeVisible();
  await expect(gear).toHaveAttribute('aria-expanded', 'true');

  // every scene drawn from the project, then the presets
  const tiles = panel.getByRole('radio');
  for (const name of ['Song map', 'Key & notes', 'Mix stage', 'Signal grid', 'Schematic', 'Night train', 'Lighthouse', 'Harmonic mesh', 'Note halo', 'Soft glow', 'Studio grid', 'Minimal'])
    await expect(panel.getByRole('radio', { name, exact: true })).toBeVisible();
  expect(await tiles.count()).toBeGreaterThanOrEqual(11);

  // a preset: the scene-only options say why they are off
  await expect(panel.getByRole('radio', { name: 'Studio grid' })).toHaveAttribute('aria-checked', 'true');
  await expect(panel.getByRole('switch', { name: 'Song info' })).toBeDisabled();

  await panel.getByRole('radio', { name: 'Night train' }).click();
  await expect(bd).toHaveAttribute('data-backdrop-style', 'train');
  await expect(panel.getByRole('switch', { name: 'Song info' })).toBeDisabled();
  await panel.getByRole('radio', { name: 'Lighthouse' }).click();
  await expect(bd).toHaveAttribute('data-backdrop-style', 'lighthouse');
  await expect(panel.getByRole('switch', { name: 'Song info' })).toBeDisabled();
  await panel.getByRole('radio', { name: 'Song map' }).click();
  await expect(bd).toHaveAttribute('data-backdrop-style', 'songmap');
  await expect(bd.locator('canvas.pl-backdrop-cv')).toBeVisible();
  await expect(panel.getByRole('switch', { name: 'Song info' })).toBeEnabled();

  // arrow keys walk the gallery like any radio group
  await app.keyboard.press('ArrowRight');
  await expect(bd).toHaveAttribute('data-backdrop-style', 'keys');
  await expect(panel.getByRole('radio', { name: 'Key & notes' })).toBeFocused();

  await panel.getByRole('radio', { name: 'Theme' }).click();
  await expect(panel.getByRole('radio', { name: 'Theme' })).toHaveAttribute('aria-checked', 'true');
  const range = panel.getByRole('slider');
  await range.fill('1.4');
  await expect(panel.getByText('140%')).toBeVisible();

  await app.keyboard.press('Escape');
  await expect(panel).toBeHidden();

  // saved with the other preferences (loading them back is covered by state/prefs.test.ts)
  const saved = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.prefs') ?? '{}'));
  expect(saved).toMatchObject({ backdrop: 'keys', backdropColors: 'theme', backdropIntensity: 1.4 });

  // the right-click menu opens the same panel
  await bd.click({ button: 'right', position: { x: 300, y: 200 } });
  await app.getByRole('menuitem', { name: 'Customize background…' }).click();
  await expect(panel).toBeVisible();
  await expect(panel.getByText('140%')).toBeVisible();
});

// Calm motion belongs to each style: on for Key & notes it stays off for Song map, the backdrop
// takes it at once, and a background that never moves has nothing to calm.
test('calm motion is remembered per background', async ({ app }) => {
  await app.getByRole('button', { name: 'Playlist', exact: true }).click();
  const bd = app.locator('[data-playlist-backdrop]');
  await bd.hover({ position: { x: 300, y: 200 } });
  await app.locator('.bd-gear').click();
  const panel = app.getByRole('dialog', { name: 'Workspace background' });
  const calm = panel.getByRole('switch', { name: 'Calm motion' });

  await expect(panel.getByRole('radio', { name: 'Studio grid' })).toHaveAttribute('aria-checked', 'true');
  await expect(calm).toBeDisabled();

  await panel.getByRole('radio', { name: 'Key & notes' }).click();
  await expect(calm).toBeEnabled();
  await expect(calm).toHaveAttribute('aria-checked', 'false');
  await calm.click();
  await expect(calm).toHaveAttribute('aria-checked', 'true');
  await expect(bd).toHaveClass(/bd-calm/);

  await panel.getByRole('radio', { name: 'Song map' }).click();
  await expect(calm).toHaveAttribute('aria-checked', 'false');
  await expect(bd).not.toHaveClass(/bd-calm/);

  await panel.getByRole('radio', { name: 'Key & notes' }).click();
  await expect(calm).toHaveAttribute('aria-checked', 'true');
  await expect(bd).toHaveClass(/bd-calm/);
});

// A flat photo stays flat (no rings from a vignette over it), and the photo can be changed again
// and again: the file input stays in the document, or WebKitGTK collects it with its dialog open.
test('a photo background is even and can be changed repeatedly', async ({ app }) => {
  await app.getByRole('button', { name: 'Playlist', exact: true }).click();
  const bd = app.locator('[data-playlist-backdrop]');
  await bd.hover({ position: { x: 300, y: 200 } });
  await app.locator('.bd-gear').click();
  const panel = app.getByRole('dialog', { name: 'Workspace background' });
  const flat = (color: string) => app.evaluate(c => {
    const cv = document.createElement('canvas');
    cv.width = 64; cv.height = 36;
    const g = cv.getContext('2d')!;
    g.fillStyle = c; g.fillRect(0, 0, 64, 36);
    return cv.toDataURL('image/png').split(',')[1];
  }, color);
  const image = app.locator('.pl-backdrop-img').last();
  let last = '';
  for (const [button, color] of [['Choose photo…', '#141820'], ['Change photo…', '#402020'], ['Change photo…', '#204020']]) {
    const chooser = app.waitForEvent('filechooser');
    await panel.getByRole(button === 'Choose photo…' ? 'radio' : 'button', { name: button }).click();
    const fc = await chooser;
    expect(await fc.element().evaluate(el => el.isConnected)).toBe(true);
    await fc.setFiles({ name: 'flat.png', mimeType: 'image/png', buffer: Buffer.from(await flat(color), 'base64') });
    await expect(bd).toHaveAttribute('data-backdrop-style', 'image');
    await expect.poll(() => image.evaluate(el => (el as HTMLElement).style.backgroundImage)).not.toBe(last);
    last = await image.evaluate(el => (el as HTMLElement).style.backgroundImage);
  }
  await expect(app.locator('input[data-backdrop-file]')).toHaveCount(1);
  await app.keyboard.press('Escape');
  await app.mouse.move(5, 5);

  const box = (await bd.boundingBox())!;
  const colours = async () => {
    const shot = await app.screenshot({ clip: { x: box.x + 10, y: box.y + 60, width: box.width - 20, height: box.height - 70 } });
    return app.evaluate(async b64 => {
      const img = new Image();
      img.src = 'data:image/png;base64,' + b64;
      await img.decode();
      const cv = document.createElement('canvas');
      cv.width = img.width; cv.height = img.height;
      const g = cv.getContext('2d')!;
      g.drawImage(img, 0, 0);
      return new Set(new Uint32Array(g.getImageData(0, 0, cv.width, cv.height).data.buffer)).size;
    }, shot.toString('base64'));
  };
  expect(await colours()).toBe(1);
  // while the music plays too: the photo lifts evenly
  await bd.evaluate(el => (el as HTMLElement).style.setProperty('--bd-energy', '1'));
  await expect.poll(colours).toBe(1);
  await bd.click({ button: 'right', position: { x: 300, y: 200 } });
  await app.getByRole('menuitemcheckbox', { name: 'Minimal' }).click();
  await app.mouse.move(5, 5);
  await expect.poll(colours).toBe(1);
});
