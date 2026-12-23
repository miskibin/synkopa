import { engine, expect, test } from './fixtures';

test('the Limiter\'s Ceiling is dragged in the picture, one undo step, and double-click brings it back', async ({ app }) => {
  const id = await app.evaluate(async () => {
    const A = await import('/src/state/actions.ts' as string), { S } = await import('/src/state/store.ts' as string);
    A.addFx(1, 'limit');
    return S.project.inserts.find((m: { id: number }) => m.id === 1).fx.at(-1).id as number;
  });
  const ceil = async () => (await engine(app)).project.inserts.flatMap(m => m.fx).find(f => f.id === id)?.params.ceil;
  const start = (await ceil())!;
  const cv = app.locator(`[data-fxwin="${id}"] canvas`).first(), box = (await cv.boundingBox())!;
  /** Where a level sits in the picture (limY). */
  const y = async (db: number) => app.evaluate(async ([d, h]) => (await import('/src/views/fx/limit.ts' as string)).limY(d, h), [db, box.height]) as Promise<number>;
  const x = box.x + 200;
  await app.mouse.move(x, box.y + await y(start));
  await app.mouse.down();
  await app.mouse.move(x, box.y + await y(start - 3), { steps: 4 });
  await app.mouse.move(x, box.y + await y(start - 6), { steps: 4 });
  await app.mouse.up();
  await expect.poll(async () => Math.abs((await ceil())! - (start - 6)) < 0.3).toBe(true);
  await app.keyboard.press('Control+z');
  await expect.poll(ceil).toBeCloseTo(start, 5);
  await app.waitForTimeout(500); // not a double click with the drag
  await app.mouse.move(x, box.y + await y(start));
  await app.mouse.down(); await app.mouse.move(x, box.y + await y(start - 6), { steps: 4 }); await app.mouse.up();
  await expect.poll(async () => (await ceil())! < start - 5).toBe(true);
  await app.waitForTimeout(500);
  await app.mouse.dblclick(x, box.y + await y((await ceil())!));
  await expect.poll(ceil).toBeCloseTo(-1, 5);
});
