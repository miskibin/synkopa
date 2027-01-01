// The Sample editor's work on a Playlist clip: a typed length.
import type { Page } from '@playwright/test';
import type { Clip } from '../src/api/types';
import { engine, expect, MOD, pollEngine, test } from './fixtures';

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
