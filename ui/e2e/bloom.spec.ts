// Bloom: found in the picker by what people call this kind of effect, its window opens on the
// first preset with the macros and one section per stage, the tuning shows what "Song" resolved
// to, a macro and a preset change reach the engine, and the cloud's spray edge can be dragged.
import { engine, expect, pollEngine, test } from './fixtures';

const ins = (id: number) => (s: Awaited<ReturnType<typeof engine>>) => s.project.inserts.find(m => m.id === id)!;

test('add Bloom from the picker, move a macro, drag the spray, change preset', async ({ app }) => {
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  const n0 = ins(1)(await engine(app)).fx.length;
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search for an effect, plugin or tool…');
  // the name of a well-known granular plugin finds it
  await search.fill('portal');
  await search.press('Enter');
  await pollEngine(app, s => ins(1)(s).fx.length).toBe(n0 + 1);
  const added = ins(1)(await engine(app)).fx[n0];
  expect(added.type).toBe('bloom');
  expect(added.preset).toBe(0);

  const win = app.locator(`[data-fxwin="${added.id}"]`);
  await expect(win).toBeVisible();
  // one row per stage, each named; Song is the default tuning, and the row says what it resolved to
  for (const st of ['gmix', 'rmix', 'smix']) await expect(win.locator(`[data-stage="${st}"]`)).toBeVisible();
  await expect(win.locator('[data-param="rkey"]')).toContainText('Song');
  await expect(win.locator('[data-bloom-tuned]')).toContainText('Rings on:');

  // drag the spray edge in the cloud to the left: grains start further back
  const cv = win.locator('canvas').first();
  const box = (await cv.boundingBox())!;
  const before = ins(1)(await engine(app)).fx[n0].params.gspray;
  // the edge sits at x = cloud start + width · (1 − (spray + 15 ms) / 4 s)
  const cloudW = Math.round(box.width * 0.58) - 8;
  const edgeX = box.x + 8 + cloudW * (1 - (before + 0.015) / 4);
  await app.mouse.move(edgeX, box.y + box.height / 2);
  await app.mouse.down();
  await app.mouse.move(edgeX - cloudW * 0.25, box.y + box.height / 2, { steps: 6 });
  await app.mouse.up();
  await pollEngine(app, s => ins(1)(s).fx[n0].params.gspray).toBeGreaterThan(before + 0.5);

  // the macro pad: drag up and right = more Density and Motion, one gesture for both
  const pad = win.locator('[data-bloom-pad]');
  const pb = (await pad.boundingBox())!;
  await app.mouse.move(pb.x + pb.width / 2, pb.y + pb.height / 2);
  await app.mouse.down();
  await app.mouse.move(pb.x + pb.width * 0.8, pb.y + pb.height * 0.2, { steps: 5 });
  await app.mouse.up();
  await pollEngine(app, s => ins(1)(s).fx[n0].params.density).toBeGreaterThan(40);
  await pollEngine(app, s => ins(1)(s).fx[n0].params.motion).toBeGreaterThan(40);

  // a scrub field: drag up = more (Spray)
  const size = win.locator(".bl-field[data-param=\"gspray\"]");
  const sb = (await size.boundingBox())!;
  const size0 = ins(1)(await engine(app)).fx[n0].params.gspray;
  await app.mouse.move(sb.x + sb.width / 2, sb.y + sb.height / 2);
  await app.mouse.down();
  await app.mouse.move(sb.x + sb.width / 2, sb.y - 40, { steps: 4 });
  await app.mouse.up();
  await pollEngine(app, s => ins(1)(s).fx[n0].params.gspray).toBeGreaterThan(size0);

  // the stage name switches it off and back on
  await win.locator('[data-stage="smix"]').click();
  await pollEngine(app, s => ins(1)(s).fx[n0].params.smix).toBe(0);
  await win.locator('[data-stage="smix"]').click();
  await pollEngine(app, s => ins(1)(s).fx[n0].params.smix).toBe(40);

  // play, so the cloud and the strings light up
  await app.getByRole('button', { name: 'SONG', exact: true }).click();
  await app.locator('[data-act="play"]').click();
  await pollEngine(app, s => s.transport.playing).toBe(true);
  await app.waitForTimeout(1500);
  if (process.env.BLOOM_SHOT) await win.screenshot({ path: process.env.BLOOM_SHOT });
  await app.locator('[data-act="play"]').click();

  // the next preset replaces the whole set
  await win.locator('.presetbar .arrow').last().click();
  await pollEngine(app, s => ins(1)(s).fx[n0].preset).toBe(1);
  await pollEngine(app, s => ins(1)(s).fx[n0].params.sdamp).toBe(4500);
  if (process.env.BLOOM_SHOT2) await win.screenshot({ path: process.env.BLOOM_SHOT2 });
});
