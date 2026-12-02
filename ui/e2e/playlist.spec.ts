import type { Page } from '@playwright/test';
import type { Clip } from '../src/api/types';
import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

/** Page coordinates of beat `beat` on track `track`, from the grid's box, the zoom and the lane heights. */
async function at(page: Page, track: number, beat: number) {
  const grid = (await page.locator('.gridArea').boundingBox())!;
  const bw: number = await page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const tracks = (await engine(page)).project.tracks;
  const top = tracks.slice(0, track).reduce((y, t) => y + t.h, 0);
  return { x: grid.x + beat * bw, y: grid.y + top + tracks[track].h / 2 };
}
const clipsOn = (page: Page, track: number) => engine(page).then(s => s.project.clips.filter(c => c.track === track));
const only = (cs: Clip[]) => cs.map(c => ({ start: c.start, kind: c.kind }));

test.describe('Playlist', () => {
  test('automation clip: double-click adds a point, right-click off the points deletes the clip', async ({ app }) => {
    const master = (await engine(app)).project.inserts[0].id;
    await app.evaluate(async id => {
      const url = '/src/state/automation.ts';
      ((await import(/* @vite-ignore */ url)) as { automate(t: unknown): void }).automate({ kind: 'insertVol', id });
    }, master);
    await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'auto').length).toBe(1);
    const { project } = await engine(app);
    const clip = project.clips.find(c => c.kind === 'auto')!;
    const pointsOf = async () => (await engine(app)).project.automations!.find(a => a.id === clip.ref)!.points.length;
    const n0 = await pointsOf();
    const h = project.tracks[clip.track].h;
    // below the clip's header band, away from the points (at its edges) and the bend dots (mid-segment)
    const mid = await at(app, clip.track, clip.start + clip.len * 0.5);
    await app.mouse.dblclick(mid.x, mid.y + h / 2 - 8);
    await pollEngine(app, () => pointsOf()).toBe(n0 + 1);
    expect((await engine(app)).project.clips.some(c => c.id === clip.id)).toBe(true);
    const off = await at(app, clip.track, clip.start + clip.len * 0.4);
    await app.mouse.click(off.x, off.y + h / 2 - 5, { button: 'right' });
    await pollEngine(app, s => s.project.clips.some(c => c.id === clip.id)).toBe(false);
  });

  test('draw a clip, move it, delete it, with undo and redo', async ({ app }) => {
    const T = 6; // "Track 7": empty in the sketch
    expect(await clipsOn(app, T)).toEqual([]);
    const ref = (await engine(app)).project.patterns[0];

    // Draw tool click on an empty lane: a clip of the current pattern at the snapped beat
    const p = await at(app, T, 8.2);
    await app.mouse.click(p.x, p.y);
    await pollEngine(app, s => only(s.project.clips.filter(c => c.track === T))).toEqual([{ start: 8, kind: 'pat' }]);
    const [made] = await clipsOn(app, T);
    expect(made.ref).toBe(ref.id);

    // drag it 8 beats later
    const from = await at(app, T, made.start + made.len / 2);
    const to = await at(app, T, made.start + made.len / 2 + 8);
    await drag(app, from, to);
    await pollEngine(app, s => s.project.clips.find(c => c.id === made.id)?.start).toBe(16);
    await expect.poll(async () => (await engine(app)).undoLabel).toBe('Move clips');

    // Ctrl+Z puts it back, Ctrl+Y moves it again
    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.clips.find(c => c.id === made.id)?.start).toBe(8);
    await app.keyboard.press(`${MOD}+y`);
    await pollEngine(app, s => s.project.clips.find(c => c.id === made.id)?.start).toBe(16);

    // the moved clip is selected: Delete removes it, undo brings it back
    await app.keyboard.press('Delete');
    await pollEngine(app, s => s.project.clips.some(c => c.id === made.id)).toBe(false);
    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.clips.find(c => c.id === made.id)?.start).toBe(16);
  });

  test('a pattern clip\'s right edge stops at the pattern\'s end (#245)', async ({ app }) => {
    const T = 6; // "Track 7": empty in the sketch
    const pat = (await engine(app)).project.patterns[0];
    const p = await at(app, T, 8);
    await app.mouse.click(p.x + 2, p.y);
    await pollEngine(app, s => s.project.clips.filter(c => c.track === T).length).toBe(1);
    const [made] = await clipsOn(app, T);
    expect(made.len).toBe(pat.len);
    // dragged far past the pattern's end: it stays one pass long, and the hint says why
    const edge = await at(app, T, made.start + made.len - 0.1);
    const far = await at(app, T, made.start + made.len + 12);
    await app.mouse.move(edge.x, edge.y);
    await app.mouse.down();
    await app.mouse.move(far.x, far.y, { steps: 8 });
    await expect(app.getByText(`the clip ends where “${pat.name}” ends`)).toBeVisible();
    await app.mouse.up();
    await expect.poll(async () => (await clipsOn(app, T))[0].len).toBe(pat.len);
    // shortened, it grows back only up to the pattern's end
    await drag(app, await at(app, T, made.start + made.len - 0.1), await at(app, T, made.start + 1));
    await expect.poll(async () => (await clipsOn(app, T))[0].len).toBe(1);
    await drag(app, await at(app, T, made.start + 0.95), await at(app, T, made.start + 20));
    await expect.poll(async () => (await clipsOn(app, T))[0].len).toBe(pat.len);
  });

  test('trims a clip at bar one independently of the track header width', async ({ app }) => {
    const track = 6;
    const headerWidth = async () => (await app.locator('.lanesCol').boundingBox())!.width;
    const width = await headerWidth();
    const start = await at(app, track, 0);
    await app.mouse.click(start.x + 5, start.y);
    await expect.poll(async () => (await clipsOn(app, track)).length).toBe(1);
    const [clip] = await clipsOn(app, track);
    const beatOne = await at(app, track, 1);

    await drag(app, { x: start.x + 1, y: start.y }, { x: beatOne.x + 1, y: start.y });
    await expect.poll(async () => (await clipsOn(app, track))[0].start).toBe(1);
    expect(await headerWidth()).toBe(width);

    const end = await at(app, track, clip.len);
    const shorter = await at(app, track, clip.len - 1);
    // Ten pixels inside the displayed right edge is part of the wider body grip.
    await drag(app, { x: end.x - 11, y: end.y }, { x: shorter.x - 11, y: shorter.y });
    await expect.poll(async () => (await clipsOn(app, track))[0].len).toBe(clip.len - 2);

    await drag(app, { x: start.x - 2, y: start.y }, { x: start.x + 22, y: start.y });
    await expect.poll(headerWidth).toBe(width + 24);
    expect((await clipsOn(app, track))[0].len).toBe(clip.len - 2);
  });

  test('double-clicking the left edge of a sample at bar one opens the Sample editor', async ({ app }) => {
    const track = 6;
    await app.evaluate(track => {
      const mock = (window as unknown as { __waveMock: { importAudio(a: { paths: string[]; track: number; beat: number }): Promise<unknown> } }).__waveMock;
      return mock.importAudio({ paths: ['Drum Loop.wav'], track, beat: 0 });
    }, track);
    const pos = await at(app, track, 0);
    await app.mouse.dblclick(pos.x + 1, pos.y);
    await expect(app.locator('.smpwin')).toBeVisible();
  });

  test('a longer pattern grows its clips up to the next clip, says so, and undoes in one step (#245)', async ({ app }) => {
    const T = 6;
    const pat = (await engine(app)).project.patterns[0];
    const L = pat.len;
    // two clips of the current pattern, two beats apart (separate clicks, not a double-click)
    for (const [i, b] of [0.2, L + 2.2].entries()) {
      const q = await at(app, T, b);
      await app.mouse.click(q.x, q.y);
      await pollEngine(app, s => s.project.clips.filter(c => c.track === T).length).toBe(i + 1);
      await app.keyboard.press('Escape');
    }
    expect((await clipsOn(app, T)).map(c => [c.start, c.len]).sort((a, b) => a[0] - b[0])).toEqual([[0, L], [L + 2, L]]);
    // "+ bar" in the Channel Rack
    await app.getByRole('button', { name: 'Channel rack' }).click();
    await app.locator('.rackwin').getByTitle('Add an empty bar at the end (kept even while empty)').click();
    await pollEngine(app, s => s.project.clips.filter(c => c.track === T).sort((a, b) => a.start - b.start).map(c => c.len)).toEqual([L + 2, L + 4]);
    const note = app.getByText(`“${pat.name}” is now`);
    await expect(note).toBeVisible();
    await expect(note).toContainText('stopped at the next clip: 1');
    await app.getByRole('button', { name: 'Undo', exact: true }).click();
    await pollEngine(app, s => [s.project.patterns[0].len, ...s.project.clips.filter(c => c.track === T).map(c => c.len)]).toEqual([L, L, L]);
    await expect(note).toHaveCount(0);
  });

  test('clicking a pattern clip makes its pattern the current one', async ({ app }) => {
    const { patterns, clips } = (await engine(app)).project;
    const sel = app.locator('.patselbtn');
    await expect(sel).toContainText(patterns[0].name);
    const other = clips.find(c => c.kind === 'pat' && c.ref !== patterns[0].id)!;
    const name = patterns.find(p => p.id === other.ref)!.name;
    const p = await at(app, other.track, other.start + Math.min(1, other.len / 2));
    await app.mouse.click(p.x, p.y);
    await expect(sel).toContainText(name);
  });

  test('right-click deletes a clip; the Delete tool does too', async ({ app }) => {
    const before = (await engine(app)).project.clips;
    const victim = before.find(c => c.track === 0)!;
    const p = await at(app, 0, victim.start + 1);
    await app.mouse.click(p.x, p.y, { button: 'right' });
    await pollEngine(app, s => s.project.clips.some(c => c.id === victim.id)).toBe(false);

    await app.getByRole('radio', { name: /^Delete \(D\)/ }).click();
    await expect(app.getByRole('radio', { name: /^Delete \(D\)/ })).toBeChecked();
    const next = before.find(c => c.track === 1)!;
    const q = await at(app, 1, next.start + 1);
    await app.mouse.click(q.x, q.y);
    await pollEngine(app, s => s.project.clips.some(c => c.id === next.id)).toBe(false);
    expect((await engine(app)).project.clips).toHaveLength(before.length - 2);
  });

  test('right-click on the name bar of a clip opens its menu and keeps the clip; on its body it deletes', async ({ app }) => {
    const victim = (await engine(app)).project.clips.find(c => c.track === 0)!;
    const p = await at(app, 0, victim.start + 1);
    const tracks = (await engine(app)).project.tracks;
    // the name bar: the top 15 px of the clip (one px below the lane's top edge)
    const head = { x: p.x, y: p.y - tracks[0].h / 2 + 8 };
    await app.mouse.click(head.x, head.y, { button: 'right' });
    await expect(app.getByText('Rename pattern…', { exact: true })).toBeVisible();
    expect((await engine(app)).project.clips.some(c => c.id === victim.id)).toBe(true);
    await app.keyboard.press('Escape');
    await app.mouse.click(p.x, p.y, { button: 'right' });
    await pollEngine(app, s => s.project.clips.some(c => c.id === victim.id)).toBe(false);
  });

  test('dragging a lane header reorders the lanes with their clips; Esc cancels; undo restores', async ({ app }) => {
    const names = () => engine(app).then(s => s.project.tracks.map(t => t.name));
    const start = await names();
    const firstClips = (await clipsOn(app, 0)).map(c => c.id).sort();
    const lane = (i: number) => app.locator('.lanesCol .lane').nth(i);
    const b0 = (await lane(0).boundingBox())!, b2 = (await lane(2).boundingBox())!;
    const from = { x: b0.x + 60, y: b0.y + 12 }, to = { x: b0.x + 60, y: b2.y + b2.height - 4 };

    // lift past a few px: the lane shows lifted and the drop line where it lands; Esc puts it back
    await app.mouse.move(from.x, from.y);
    await app.mouse.down();
    await app.mouse.move(to.x, to.y, { steps: 10 });
    await expect(lane(0)).toHaveClass(/lifted/);
    await expect(app.locator('.laneDropLine')).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(app.locator('.laneDropLine')).toBeHidden();
    await app.mouse.up();
    expect(await names()).toEqual(start);

    // a drag to below the third lane moves the first there, with its clips
    await drag(app, from, to, { steps: 10 });
    await expect.poll(names).toEqual([start[1], start[2], start[0], ...start.slice(3)]);
    expect((await clipsOn(app, 2)).map(c => c.id).sort()).toEqual(firstClips);
    await app.keyboard.press(`${MOD}+z`);
    await expect.poll(names).toEqual(start);
    expect((await clipsOn(app, 0)).map(c => c.id).sort()).toEqual(firstClips);
  });
});
