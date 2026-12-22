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
