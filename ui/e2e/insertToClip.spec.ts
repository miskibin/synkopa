// A mixer strip dragged by its name onto a recording in the Playlist routes the recording to that insert.
import type { Page } from '@playwright/test';
import { centre, engine, expect, MOD, pollEngine, test } from './fixtures';

const TRACK = 2;
/** Two clips of one recording on an emptied track, and the point of a clip's body. */
async function setUp(app: Page) {
  const ids = await app.evaluate(async track => {
    const mock = (window as unknown as { __waveMock: import('../src/api/backend').Backend }).__waveMock;
    const old = (await mock.getState()).project.clips.filter(c => c.track === track).map(c => c.id);
    if (old.length) await mock.applyOps([{ op: 'removeClips', ids: old }]);
    const { clipIds } = await mock.importAudio({ paths: ['Vocal take.wav'], track, beat: 4 });
    const { project } = await mock.getState();
    const c = project.clips.find(x => x.id === clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, len: 4 }, { ...c, id: project.nextId, start: 12, len: 4 }] }]);
    return [c.id, project.nextId];
  }, TRACK);
  const { project } = await engine(app);
  const point = async (track: number, beat: number) => {
    const grid = (await app.locator('.gridArea').boundingBox())!;
    const bw: number = await app.evaluate(async () => { const url = '/src/state/ui.ts'; return (await import(/* @vite-ignore */ url)).U.bw; });
    return { x: grid.x + beat * bw, y: grid.y + project.tracks.slice(0, track).reduce((y, t) => y + t.h, 0) + project.tracks[track].h / 2 };
  };
  const strip = app.locator('.strip[data-ins="1"] .nmrow');
  await expect(strip).toBeVisible();
  const grab = async (to: { x: number; y: number }) => {
    const p = await centre(strip);
    await app.mouse.move(p.x, p.y); await app.mouse.down(); await app.mouse.move(to.x, to.y, { steps: 12 });
  };
  const routes = (s: Awaited<ReturnType<typeof engine>>) => ids.map(id => s.project.clips.find(c => c.id === id)!.insert ?? null);
  return { point, grab, routes, order: project.inserts.map(m => m.id) };
}

test('drop on a recording routes every clip of it, one undo step, the mixer keeps its order', async ({ app }, info) => {
  const { point, grab, routes, order } = await setUp(app);
  await grab(await point(TRACK, 6));
  await expect(app.locator('.insdrop')).toHaveCount(2);
  await expect(app.locator('.ghost')).toContainText('→');
  await info.attach('drag', { body: await app.screenshot({ path: process.env.SHOT }), contentType: 'image/png' });
  await app.mouse.up();
  await pollEngine(app, routes).toEqual([1, 1]);
  await expect(app.locator('.insdrop')).toHaveCount(0);
  await expect(app.locator('.ghost')).toHaveCount(0);
  expect((await engine(app)).project.inserts.map(m => m.id)).toEqual(order);
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, routes).toEqual([null, null]);
});

test('Esc, empty space and a pattern clip route nothing', async ({ app }) => {
  const { point, grab, routes, order } = await setUp(app);
  await grab(await point(TRACK, 6));
  await app.keyboard.press('Escape');
  await expect(app.locator('.insdrop')).toHaveCount(0);
  await app.mouse.up();
  await grab(await point(TRACK, 10));
  await expect(app.locator('.insdrop')).toHaveCount(0);
  await app.mouse.up();
  const pat = (await engine(app)).project.clips.find(c => c.kind === 'pat' && c.start < 20 && c.track < 4)!;
  await grab(await point(pat.track, pat.start + pat.len / 2));
  await expect(app.locator('.insdrop.no')).toHaveCount(1);
  await app.mouse.up();
  const s = await engine(app);
  expect(routes(s)).toEqual([null, null]);
  expect(s.project.inserts.map(m => m.id)).toEqual(order);
});
