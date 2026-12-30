import { engine, expect, MOD, pollEngine, test } from './fixtures';

// A track too low for the volume slider keeps its volume in the header, as a knob.
test('a low track has a volume knob: drag, wheel, double-click and right-click, one undo step per drag', async ({ app }, testInfo) => {
  const head = app.locator('[data-track-header="1"]'), knob = head.locator('.miniknob');
  await expect(head.locator('.lvol')).toBeVisible();
  await expect(knob).toHaveCount(0);
  const vol = (s: Awaited<ReturnType<typeof engine>>) => s.project.tracks[1].vol;
  const names = (await engine(app)).project.tracks.map(t => t.name), unity = vol(await engine(app));
  await app.evaluate(async () => {
    const m = (window as unknown as { __waveMock: { p: { tracks: object[] }; applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock;
    await m.applyOps(m.p.tracks.map(t => ({ op: 'putTrack', track: { ...t, h: 28 } })));
  });
  await expect(knob).toBeVisible();
  await expect(head.locator('.lvol')).toHaveCount(0);
  const h = (await head.boundingBox())!, k = (await knob.boundingBox())!;
  expect(k.y).toBeGreaterThanOrEqual(h.y);
  expect(k.y + k.height).toBeLessThanOrEqual(h.y + h.height);

  const x = k.x + k.width / 2, y = k.y + k.height / 2;
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x, y + 20, { steps: 4 });
  await app.mouse.move(x, y + 40, { steps: 4 });
  await app.mouse.up();
  await expect.poll(async () => vol(await engine(app))).toBeLessThan(unity - 0.05);
  expect((await engine(app)).project.tracks.map(t => t.name)).toEqual(names); // the drag did not reorder the tracks
  await app.locator('.playlist, .tbstatus').first().screenshot({ path: testInfo.outputPath('low-tracks.png') });
  await app.screenshot({ path: testInfo.outputPath('low-tracks-app.png') });
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, vol).toBe(unity);

  await knob.hover();
  await app.mouse.wheel(0, 100);
  await expect.poll(async () => vol(await engine(app))).toBeLessThan(unity);
  await app.waitForTimeout(500); // the wheel gesture closes
  await knob.dblclick();
  await pollEngine(app, vol).toBe(unity);
  await expect(app.locator('.menu input')).toHaveCount(0);
  await knob.click({ button: 'right' });
  await expect(app.locator('.menu')).toContainText('Automate on the playlist');
});
