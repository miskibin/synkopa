// The Sample editor's work on a Playlist clip: a typed length, and the selected part dragged to the Playlist.
import type { Page } from '@playwright/test';
import type { Clip } from '../src/api/types';
import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

type MockWindow = Window & { __waveMock: {
  importAudio(args: { paths: string[]; track: number; beat: number }): Promise<{ clipIds: number[]; sourceIds: number[] }>;
  applyOps(ops: unknown[]): Promise<unknown>;
} };

const clipOf = async (app: Page, id: number) => (await engine(app)).project.clips.find(c => c.id === id)!;

/** Page coordinates of `beat` on `track` in the Playlist. */
async function at(app: Page, track: number, beat: number) {
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => (JSON.parse(localStorage.getItem('wave.layout') ?? '{}') as { bw?: number }).bw ?? 22);
  const tracks = (await engine(app)).project.tracks;
  const top = tracks.slice(0, track).reduce((y, t) => y + t.h, 0);
  return { x: grid.x + beat * bw, y: grid.y + top + tracks[track].h / 2 };
}

/** A clip playing four beats from the middle of a longer recording, beside two other clips of it, open in the editor. */
async function openPart(app: Page) {
  const { clipIds: [id], sourceIds: [source] } = await app.evaluate(() =>
    (window as unknown as MockWindow).__waveMock.importAudio({ paths: ['Guitar Loop.wav'], track: 6, beat: 0 }));
  const whole = await clipOf(app, id);
  const part: Clip = { ...whole, offset: 2, len: 4 };
  const others: Clip[] = [{ ...whole, id: 70001, track: 7, start: 0 }, { ...whole, id: 70002, track: 7, start: 24, offset: 5, len: 3 }];
  await app.evaluate(clips => (window as unknown as MockWindow).__waveMock.applyOps([{ op: 'putClips', clips }]), [part, ...others]);
  await pollEngine(app, s => s.project.clips.filter(c => c.ref === source).length).toBe(3);
  const pos = await at(app, 6, 2);
  await app.mouse.dblclick(pos.x, pos.y);
  await expect(app.locator('.smpwin')).toBeVisible();
  return { id, source, part: await clipOf(app, id) };
}

test('Length takes any number of beats, refuses what is not one, and undoes (#929)', async ({ app }) => {
  const { id, part } = await openPart(app);
  const chip = app.locator('.smplen'), menu = app.locator('.ctxmenu');
  const other = async (text: string, key = 'Enter') => {
    await chip.click();
    await menu.getByRole('menuitemcheckbox', { name: /^Other length/ }).click();
    const input = menu.getByRole('textbox');
    await expect(input).toBeFocused();
    await input.fill(text);
    await input.press(key);
    await expect(menu).toHaveCount(0);
  };

  for (const [text, len, shown] of [['7', 7, '7 beats'], ['3', 3, '3 beats'], ['2,5', 2.5, '2.5 beats']] as const) {
    await other(text);
    await pollEngine(app, s => s.project.clips.find(c => c.id === id)?.len).toBe(len);
    const c = await clipOf(app, id);
    expect(c).toMatchObject({ start: part.start, followTempo: true });
    // the same audio, stretched
    expect(c.stretch).toBeCloseTo(len / 4, 8);
    expect(c.offset / c.stretch!).toBeCloseTo(part.offset, 6);
    await expect(chip).toContainText(shown);
  }
  // the menu marks it as the length in use, and the presets still work
  await chip.click();
  await expect(menu.getByRole('menuitemcheckbox', { name: /^Other length/ })).toContainText('2.5 beats');
  await menu.getByRole('menuitemcheckbox', { name: /^2 bars/ }).click();
  await pollEngine(app, s => s.project.clips.find(c => c.id === id)?.len).toBe(8);

  const before = (await engine(app)).project.clips;
  for (const bad of ['', '0', '-3', 'NaN', 'seven', '99999999', '200', '0.5']) await other(bad);
  await other('6', 'Escape');
  expect((await engine(app)).project.clips).toEqual(before);

  for (const len of [2.5, 3, 7]) {
    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.clips.find(c => c.id === id)?.len).toBe(len);
  }
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips.find(c => c.id === id)).toEqual(part);
  await expect(chip).toContainText('1 bar');
});

test('A Channel Rack sampler takes a typed length too (#929)', async ({ app }) => {
  await openPart(app);
  await app.locator('[data-to-sampler]').click();
  const sampler = () => engine(app).then(s => { const c = s.project.channels!.at(-1)!; return c.kind === 'sample' ? c.sampler.length ?? 0 : null; });
  await expect.poll(sampler).toBe(0);
  const chip = app.locator('.smplen'), menu = app.locator('.ctxmenu');
  for (const [text, len] of [['7', 7], ['129', 7], ['x', 7]] as const) {
    await chip.click();
    await menu.getByRole('menuitemcheckbox', { name: /^Other length/ }).click();
    await menu.getByRole('textbox').fill(text);
    await menu.getByRole('textbox').press('Enter');
    await expect.poll(sampler).toBe(len);
    await expect(chip).toContainText('7 beats');
  }
  await expect(app.locator('.tbstatus')).toContainText('up to 128');
  await app.keyboard.press(`${MOD}+z`);
  await expect.poll(sampler).toBe(0);
});

test('The selected part dragged onto the Playlist becomes a clip of exactly that part (#928)', async ({ app }) => {
  const { id, source, part } = await openPart(app);
  const before = (await engine(app)).project;
  const wave = (await app.locator('.smpwave').boundingBox())!, win = app.locator('.smpwin'), ghost = app.locator('.ghost');
  const file = before.sources.find(s => s.id === source)!, beats = file.dur * before.bpm / 60;
  const inPart = { x: wave.x + wave.width * (part.offset + part.len / 2) / beats, y: wave.y + wave.height / 2 };
  const clips = () => engine(app).then(s => s.project.clips);

  // nothing changes: a click (it plays the sound), a drop on the window itself, one beside the Playlist,
  // Escape over the Playlist, and a drag from outside the selected part
  const target = await at(app, 1, 37.4);
  await app.mouse.click(inPart.x, inPart.y);
  const lift = async (from: { x: number; y: number }, to: { x: number; y: number }) => {
    await app.mouse.move(from.x, from.y);
    await app.mouse.down();
    await app.mouse.move(to.x, to.y, { steps: 6 });
  };
  const header = (await app.locator('[data-track-header="1"]').boundingBox())!;
  for (const to of [{ x: inPart.x + 40, y: inPart.y + 150 }, { x: header.x + 20, y: header.y + 20 }]) {
    await lift(inPart, to);
    await expect(ghost).toHaveText('Guitar Loop');
    await app.mouse.up();
    await expect(ghost).toHaveCount(0);
  }
  await lift(inPart, target);
  await expect(ghost).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(ghost).toHaveCount(0);
  await app.mouse.up();
  await expect(win).toBeVisible();
  await lift({ x: wave.x + wave.width * 0.9, y: inPart.y }, target);
  await expect(ghost).toHaveCount(0);
  await app.mouse.up();
  expect(await clips()).toEqual(before.clips);

  // over the Playlist beside the window: on that track, snapped to the grid like a Browser sound
  const box = (await win.boundingBox())!;
  expect(target.x > box.x + box.width, 'the Playlist shows beside the window there').toBe(true);
  await lift(inPart, target);
  await app.mouse.up();
  await expect.poll(async () => (await clips()).length).toBe(before.clips.length + 1);
  const made = (await clips()).find(c => !before.clips.some(b => b.id === c.id))!;
  expect(made).toEqual({ ...part, id: made.id, track: 1, start: 37 });
  await expect(app.locator('.tbstatus')).toContainText('Guitar Loop → 10:2');
  // the clip it came from, the other clips and the recording are as they were; one undo takes it back
  expect((await clips()).filter(c => c.id !== made.id)).toEqual(before.clips);
  expect((await engine(app)).project.sources).toEqual(before.sources);
  await app.keyboard.press(`${MOD}+z`);
  await expect.poll(clips).toEqual(before.clips);

  // the markers still set the part
  const end = (await app.locator('[data-sample-handle="end"]').boundingBox())!;
  await lift({ x: end.x + end.width / 2, y: inPart.y }, { x: end.x + end.width / 2 + wave.width / beats, y: inPart.y });
  await expect(ghost).toHaveCount(0);
  await app.mouse.up();
  await expect.poll(async () => (await clipOf(app, id)).len).toBeCloseTo(part.len + 1, 1);
});

test('A sampler\'s selected part dragged onto the Playlist plays that part (#928)', async ({ app }) => {
  const { source, part } = await openPart(app);
  await app.locator('[data-to-sampler]').click();
  await expect(app.locator('.smptabs')).toBeVisible();
  const before = (await engine(app)).project, wave = (await app.locator('.smpwave').boundingBox())!;
  const s = before.channels!.at(-1)!;
  if (s.kind !== 'sample') throw new Error('not a sampler');
  const mid = (s.sampler!.start + s.sampler!.end) / 2, target = await at(app, 1, 37.4);
  await drag(app, { x: wave.x + wave.width * mid, y: wave.y + wave.height / 2 }, target);
  await pollEngine(app, x => x.project.clips.length).toBe(before.clips.length + 1);
  const made = (await engine(app)).project.clips.find(c => !before.clips.some(b => b.id === c.id))!;
  expect(made).toMatchObject({ kind: 'audio', ref: source, track: 1, start: 37 });
  expect(made.offset).toBeCloseTo(part.offset, 1);
  expect(made.len).toBeCloseTo(part.len, 1);
  expect((await engine(app)).project.channels).toEqual(before.channels);
});
