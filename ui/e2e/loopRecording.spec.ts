import { engine, expect, test } from './fixtures';

type Mock = import('../src/api/mock').MockBackend;

test('audio loop passes stay visible while the next take grows, then land on Stop', async ({ app }) => {
  await app.evaluate(async () => {
    const m = (window as unknown as { __waveMock: Mock }).__waveMock;
    await m.projectNew();
    await m.applyOps([{ op: 'setLoop', loop: { a: 2, b: 18 } }]);
    await m.transportSet({ rec: true, recAudio: true, countIn: false });
    await m.transportPlay(6);
  });
  const advance = async (beats: number) => app.evaluate(async beats => {
    const m = (window as unknown as { __waveMock: Mock }).__waveMock;
    const { project } = await m.getState();
    const rec = (m as unknown as { rec: { t0: number } }).rec;
    rec.t0 = performance.now() - beats * 60000 / project.bpm;
  }, beats);
  const lanes = app.locator('.takeLane.livePass');
  const peaks = () => app.evaluate(async () => {
    const { recState } = await import(/* @vite-ignore */ String('/src/state/telemetry.ts'));
    return recState.nPeaks as number;
  });
  for (const [i, beat] of [6, 20, 36].entries()) {
    await advance(beat);
    await expect(lanes).toHaveCount(i + 1);
    await expect(lanes.last()).toContainText('T' + (i + 1));
    await expect(lanes.last().locator('.liveRec')).toBeVisible();
    await expect.poll(peaks).toBeGreaterThan(0);
  }
  await expect.poll(peaks).toBeGreaterThan(await peaks());
  await app.evaluate(() => (window as unknown as { __waveMock: Mock }).__waveMock.transportStop());
  await expect.poll(async () => (await engine(app)).project.comps?.[0]?.takes.length).toBe(3);
  await expect(lanes).toHaveCount(0);
  const saved = app.locator('.takes .takeLane');
  await expect(saved).toHaveCount(3);
  const project = (await engine(app)).project;
  const orig = project.comps![0], take = orig.takes[1];
  const grip = (await saved.nth(1).locator('.tknm').boundingBox())!;
  await app.mouse.move(grip.x + 5, grip.y + 5);
  await app.mouse.down();
  const last = (await saved.last().boundingBox())!;
  await app.mouse.move(grip.x + 5, last.y + last.height, { steps: 10 });
  await expect(app.locator('.laneDropLine')).toContainText(take.name);
  await app.mouse.up();
  await expect.poll(async () => (await engine(app)).project.clips.filter(c => c.kind === 'audio').length).toBe(1);
  const next = (await engine(app)).project;
  expect(next.comps![0]).toEqual(orig);
  expect(next.clips.find(c => c.kind === 'audio')).toMatchObject({
    track: 1, ref: take.ref, offset: take.offset, len: take.len, start: 2 + take.start,
  });
  await app.keyboard.press('Control+z');
  await expect.poll(async () => (await engine(app)).project.tracks.length).toBe(project.tracks.length);
  expect((await engine(app)).project.clips).toEqual(project.clips);
});
