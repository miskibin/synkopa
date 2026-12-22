// Reverb: a new one opens on the picture of its room; dragging the room makes it bigger together
// with its decay, as one undo step; the Tone tab has the decay per frequency; a preset sets the place.
import { engine, expect, pollEngine, test } from './fixtures';

const ins = (id: number) => (s: Awaited<ReturnType<typeof engine>>) => s.project.inserts.find(m => m.id === id)!;

test('drag the room bigger, undo it, and pick another space', async ({ app }) => {
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  const n0 = ins(1)(await engine(app)).fx.length;
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search effects, presets and plugins');
  await search.fill('reverb');
  await search.press('Enter');
  await pollEngine(app, s => ins(1)(s).fx.length).toBe(n0 + 1);
  const added = ins(1)(await engine(app)).fx[n0];
  expect(added.type).toBe('reverb');
  expect(added.params.room).toBe(100);
  const param = (id: string) => pollEngine(app, s => ins(1)(s).fx[n0].params[id]);
  const win = app.locator(`[data-fxwin="${added.id}"]`), cv = win.locator('canvas.vizcv');
  const box = (await cv.boundingBox())!;

  // grab the room right of its middle and pull it outwards: bigger, and it rings longer
  const x = box.x + box.width / 2 + 60, y = box.y + 130;
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x + 25, y, { steps: 5 });
  await app.mouse.up();
  await param('room').toBeGreaterThan(120);
  await param('size').toBeGreaterThan(added.params.size * 1.2);
  await app.keyboard.press('Control+z');
  await param('room').toBe(100);
  await param('size').toBe(added.params.size);

  // the space's kind is a row of buttons above it
  await win.getByRole('button', { name: 'Hall', exact: true }).click();
  await param('space').toBe(2);

  // on the Tone tab the same spot is not the room any more
  await win.getByRole('button', { name: 'Tone', exact: true }).click();
  await app.mouse.move(x, y);
  await app.mouse.wheel(0, -300);
  await param('room').toBe(100);
  await win.getByRole('button', { name: 'Size', exact: true }).click();
  await app.mouse.move(x, y);
  await app.mouse.wheel(0, -300);
  await param('room').toBeGreaterThan(100);
});

test('the room records automation for its size and decay, and a drag wins over an envelope', async ({ app }) => {
  await app.locator('.strip[data-ins="1"] .nmrow').click();
  const n0 = ins(1)(await engine(app)).fx.length;
  await app.getByText('Add effect', { exact: true }).click();
  const search = app.getByPlaceholder('Search effects, presets and plugins');
  await search.fill('reverb');
  await search.press('Enter');
  await pollEngine(app, s => ins(1)(s).fx.length).toBe(n0 + 1);
  const added = ins(1)(await engine(app)).fx[n0];
  const box = (await app.locator(`[data-fxwin="${added.id}"] canvas.vizcv`).boundingBox())!;
  const x = box.x + box.width / 2 + 60, y = box.y + 130;
  const mock = (record: boolean) => app.evaluate(async rec => {
    const m = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await m.transportSet({ recAudio: false, recNotes: false, recAutomation: true, rec, countIn: false });
    await m.transportPlay(0);
  }, record);
  const stop = () => app.evaluate(() => (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock.transportStop());
  const lanes = (s: Awaited<ReturnType<typeof engine>>) => (s.project.automations ?? []).filter(a => a.target.kind === 'fx' && a.target.fxId === added.id);
  const params = (s: Awaited<ReturnType<typeof engine>>) => [ins(1)(s).fx[n0].params.room, ins(1)(s).fx[n0].params.size];
  const names = (s: Awaited<ReturnType<typeof engine>>) => lanes(s).map(a => a.target.kind === 'fx' ? a.target.param : '').sort();
  const drag = async () => {
    await app.mouse.move(x, y);
    await app.mouse.down();
    await app.mouse.move(x + 25, y, { steps: 5 });
    await app.mouse.up();
  };

  // recording: points for both, the saved values stay, one undo step; the wheel the same
  for (const edit of [drag, async () => { await app.mouse.move(x, y); await app.mouse.wheel(0, -300); await app.mouse.wheel(0, -300); }]) {
    await mock(true);
    await pollEngine(app, s => s.transport.playing && s.transport.rec).toBe(true);
    await edit();
    await pollEngine(app, names).toEqual(['room', 'size']);
    await app.waitForTimeout(500); // the wheel's take closes when it goes quiet
    await pollEngine(app, params).toEqual([added.params.room, added.params.size]);
    await stop();
    await app.keyboard.press('Control+z');
    await pollEngine(app, s => lanes(s).length).toBe(0);
  }

  // an envelope on both, played without recording: the drag overrides them
  await mock(true);
  await pollEngine(app, s => s.transport.playing && s.transport.rec).toBe(true);
  await drag();
  await pollEngine(app, names).toEqual(['room', 'size']);
  await stop();
  await mock(false);
  await pollEngine(app, s => s.transport.playing && !s.transport.rec).toBe(true);
  await drag();
  await pollEngine(app, s => lanes(s).every(a => (s.overriddenAutos ?? []).includes(a.id))).toBe(true);
  await pollEngine(app, s => params(s)[0]).toBeGreaterThan(added.params.room);
  await stop();
});
