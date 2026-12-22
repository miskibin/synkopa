// The Patcher (#679): found in the picker, it opens on its map (From Synkopa → To Synkopa); an effect
// added from the map is wired by dragging from an outlet to an inlet, a box moves by dragging, a
// cable's level and mute are set from the controls on the cable, a loop is refused without a cable left
// behind, and a double-click opens the effect's own window, which names its Patcher.
import { centre, drag, engine, expect, pollEngine, test } from './fixtures';

type S = Awaited<ReturnType<typeof engine>>;
const ins1 = (s: S) => s.project.inserts.find(m => m.id === 1)!;

test('make a Patcher, wire an effect into it, set a cable, refuse a loop, open the effect', async ({ app }) => {
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  const n0 = ins1(await engine(app)).fx.length;
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search effects, presets and plugins');
  // found by what people call it
  await search.fill('parallel');
  await expect(app.locator('[data-i]').getByText('Patcher', { exact: true }).first()).toBeVisible();
  await search.fill('patcher');
  await search.press('Enter');
  await pollEngine(app, s => ins1(s).fx.length).toBe(n0 + 1);
  const p = ins1(await engine(app)).fx[n0];
  expect(p.type).toBe('patcher');
  expect(p.patch!.cables).toHaveLength(1); // From → To

  const win = app.locator(`[data-fxwin="${p.id}"]`);
  const map = win.locator('[data-patchmap]');
  await expect(map).toBeVisible();
  await expect(map.locator('[data-cable]')).toHaveCount(1);

  // add a Saturator through the effect picker, which puts it inside this Patcher
  await map.locator('[data-patch-add]').click();
  await app.getByText('Effect…', { exact: true }).click();
  const picker = app.locator('.fxpick');
  await expect(picker.locator('.fxp-dest')).toContainText('Patcher');
  await picker.getByLabel('Search effects, presets and plugins').fill('Saturator');
  await picker.getByLabel('Search effects, presets and plugins').press('Enter');
  await expect(picker).toHaveCount(0);
  await pollEngine(app, s => ins1(s).fx[n0].patch!.modules.length).toBe(1);
  const sat = ins1(await engine(app)).fx[n0].patch!.modules[0].fx.id;
  const box = map.locator(`[data-module="${sat}"]`);
  await expect(box).toBeVisible();

  // wire it: From → Saturator, Saturator → To
  await drag(app, await centre(map.locator('[data-port-out="input"]')), await centre(box.locator(`[data-port-in="${sat}"]`)));
  await drag(app, await centre(box.locator(`[data-port-out="${sat}"]`)), await centre(map.locator('[data-port-in="output"]')));
  await pollEngine(app, s => ins1(s).fx[n0].patch!.cables.length).toBe(3);
  await expect(map.locator('[data-cable]')).toHaveCount(3);

  // a loop (its outlet into its own inlet) is refused: no cable in the engine or on the map
  await drag(app, await centre(box.locator(`[data-port-out="${sat}"]`)), await centre(box.locator(`[data-port-in="${sat}"]`)));
  await expect(map.locator('[data-cable]')).toHaveCount(3);
  expect(ins1(await engine(app)).fx[n0].patch!.cables).toHaveLength(3);

  // move the box: one edit when it is let go
  const x0 = ins1(await engine(app)).fx[n0].patch!.modules[0].x;
  const c = await centre(box.locator('rect').first());
  await drag(app, c, { x: c.x + 60, y: c.y + 40 });
  await pollEngine(app, s => ins1(s).fx[n0].patch!.modules[0].x).toBeGreaterThan(x0 + 30);

  // the direct cable From → To: select it, mute it, then turn its level down
  const direct = ins1(await engine(app)).fx[n0].patch!.cables.find(k => k.from.kind === 'input' && k.to.kind === 'output')!;
  await map.locator(`[data-cable="${direct.id}"] .hit`).click({ force: true });
  await expect(map.locator('[data-patch-level]')).toBeVisible();
  await map.locator('[data-patch-mute]').click();
  await pollEngine(app, s => ins1(s).fx[n0].patch!.cables.find(k => k.id === direct.id)!.mute).toBe(true);
  const lv = await centre(map.locator('[data-patch-level]'));
  await drag(app, lv, { x: lv.x, y: lv.y + 50 });
  await pollEngine(app, s => ins1(s).fx[n0].patch!.cables.find(k => k.id === direct.id)!.gain ?? 1).toBeLessThan(0.6);

  // pointing at another cable moves the controls to it; they leave with the pointer
  const other = ins1(await engine(app)).fx[n0].patch!.cables.find(k => k.id !== direct.id)!;
  const on = map.locator('[data-patch-controls]');
  await map.locator(`[data-cable="${other.id}"] .hit`).hover({ force: true });
  await expect(on).toHaveAttribute('data-patch-controls', String(other.id));
  await map.locator('[data-patch-add]').hover();
  await expect(on).toHaveAttribute('data-patch-controls', String(direct.id));

  // double-click: the Saturator's own window, which says which Patcher it is in
  await box.locator('rect').first().dblclick();
  const inner = app.locator(`[data-fxwin="${sat}"]`);
  await expect(inner).toBeVisible();
  await expect(inner.locator('.winhd .sub')).toContainText('Patcher');
});

test('Instrument Patcher splits a keyboard, connects a rack channel and edits the common map', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  await app.locator('.rackwin [title="Add an instrument or browse samples"]').click();
  await app.getByText('Instrument Patcher', { exact: true }).hover();
  await app.getByText('Left Bank', { exact: true }).click();
  const layers = app.locator('[data-layer]');
  await expect(layers).toHaveCount(3);
  const channel = (s: S) => s.project.channels!.find(c => c.name === 'Left Bank')!;
  expect(channel(await engine(app)).func!.layer!.keyHi).toBe(59);
  await expect(app.locator('[data-module]')).toHaveCount(2);
  await layers.last().locator('rect').first().click();
  const transpose = app.getByLabel('Analog Brass Transpose');
  await transpose.fill('12');
  await transpose.press('Tab');
  await pollEngine(app, s => s.project.channels!.find(c => c.name === 'Analog Brass')?.func?.layer?.transpose).toBe(12);
  const port = await centre(app.getByText('MIDI out', { exact: true }));
  await app.mouse.move(port.x, port.y);
  await app.mouse.down();
  await app.mouse.move(port.x + 18, port.y + 12, { steps: 4 });
  const target = await centre(app.locator('.iptargets button').first());
  await app.mouse.move(target.x, target.y, { steps: 6 });
  await app.mouse.up();
  await expect(layers).toHaveCount(4);
  await layers.first().locator('rect').first().click();
  await app.getByTitle('Mute layer').click();
  await pollEngine(app, s => s.project.inserts.find(m => m.id === channel(s).insert)?.muted).toBe(true);
  const source = channel(await engine(app)).insert!;
  const dest = app.locator('[data-module]').last().locator('[data-port-in]');
  const id = Number(await dest.getAttribute('data-port-in'));
  await drag(app, await centre(layers.first().locator('[data-port-out]')), await centre(dest));
  await pollEngine(app, s => s.project.inserts.find(m => m.id === channel(s).func!.layer!.bus)!.fx[0].patch!.cables
    .some(c => c.from.kind === 'instrument' && c.from.id === source && c.to.kind === 'module' && c.to.id === id)).toBe(true);
  await expect(layers).toHaveCount(4);
});

test('Mixer Patcher adds one playable rack row while keeping independent audio and MIDI', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const rows = app.locator('.rackwin .crow[data-ch]');
  await expect(rows.first()).toBeVisible();
  const count = await rows.count();
  const strips = app.locator('.strip[data-ins]');
  const before = await strips.count();
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search effects, presets and plugins');
  await search.fill('patcher');
  await search.press('Enter');
  const map = app.locator('[data-patchmap]');
  for (const [i, name] of ['Music Box', 'Resonator'].entries()) {
    await map.locator('[data-patch-add]').click();
    await app.getByText('Instrument', { exact: true }).last().hover();
    await app.getByText(name, { exact: true }).last().click();
    await expect(map.locator('[data-layer]')).toHaveCount(i + 1);
    await expect(rows).toHaveCount(count + 1);
    await expect(strips).toHaveCount(before);
    await expect(map.locator('[data-port-out="input"]')).toBeVisible();
    await expect(map.locator('[data-cable]')).toHaveCount(i + 2);
  }
  await map.getByRole('button', { name: 'Piano roll' }).click();
  await expect(app.locator('.rollwin')).toBeVisible();
});
