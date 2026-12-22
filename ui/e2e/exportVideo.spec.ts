import { expect, test } from './fixtures';
import type { ExportVideoOptions } from '../src/api/types';

// The video export's dialog: the scenes are previewed from the open project in the video's
// own look (dark, whatever the app theme), picked by mouse or arrow keys, and the scene, colours
// and accent ride into the export together with the file settings.
test('pick a scene and colours for the video export', async ({ app }) => {
  // record what the dialog asks the backend for
  await app.evaluate(() => {
    const w = window as unknown as { __waveMock: { exportVideo(o: unknown): Promise<unknown> }; __videoOpts?: unknown };
    const real = w.__waveMock.exportVideo.bind(w.__waveMock);
    w.__waveMock.exportVideo = o => { w.__videoOpts = o; return real(o); };
  });
  await app.locator('.menubar').getByText('File', { exact: true }).click();
  await app.getByRole('menuitem', { name: /^Export/ }).first().hover();
  await app.getByRole('menuitem', { name: /^Video/ }).click();
  const dlg = app.getByRole('dialog', { name: 'Export video' });
  await expect(dlg).toBeVisible();

  const scenes = dlg.getByRole('radiogroup', { name: 'Scene' });
  for (const name of ['Horizon', 'Song map', 'Key & notes', 'Mix stage', 'Signal grid', 'Schematic', 'Night train', 'Lighthouse'])
    await expect(scenes.getByRole('radio', { name, exact: true })).toBeVisible();
  await expect(scenes.getByRole('radio', { name: 'Horizon' })).toHaveAttribute('aria-checked', 'true');

  // every preview is drawn, on the video's dark background
  const drawn = await scenes.locator('canvas').evaluateAll(cvs => cvs.map(c => {
    const cv = c as HTMLCanvasElement;
    const d = cv.getContext('2d')!.getImageData(0, 0, cv.width, cv.height).data;
    let lit = 0, sum = 0;
    for (let i = 0; i < d.length; i += 4) { const v = d[i] + d[i + 1] + d[i + 2]; sum += v; if (v > 200) lit++; }
    return { lit, mean: sum / (d.length / 4) / 3 };
  }));
  expect(drawn).toHaveLength(8);
  for (const s of drawn) {
    expect(s.lit, 'something is drawn').toBeGreaterThan(20);
    expect(s.mean, 'on a dark background').toBeLessThan(60);
  }

  await scenes.getByRole('radio', { name: 'Mix stage' }).click();
  await app.keyboard.press('ArrowRight');
  await expect(scenes.getByRole('radio', { name: 'Signal grid' })).toHaveAttribute('aria-checked', 'true');
  await expect(scenes.getByRole('radio', { name: 'Signal grid' })).toBeFocused();

  await scenes.getByRole('radio', { name: 'Lighthouse' }).click();
  await dlg.getByRole('radio', { name: 'Accent', exact: true }).click();
  await dlg.getByRole('radio', { name: 'Amber' }).click();
  await dlg.getByRole('radio', { name: /^720/ }).click();
  await dlg.getByRole('button', { name: 'Export…' }).click();
  await expect(dlg).toBeHidden({ timeout: 10_000 });
  const opts = await app.evaluate(() => (window as unknown as { __videoOpts: ExportVideoOptions }).__videoOpts);
  expect(opts).toMatchObject({ style: 'lighthouse', colors: 'accent', accent: 'amber', resolution: 720 });
});
