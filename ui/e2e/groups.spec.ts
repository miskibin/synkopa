// Playlist groups: clips grouped with Shift+G move and delete together (Ctrl+click picks one), Alt+G
// ungroups; tracks grouped with "Group with above track" fold to strips and their first track's light
// mutes the group.
import type { Page } from '@playwright/test';
import type { MockBackend } from '../src/api/mock';
import { FOLDED_H } from '../src/lib/trackGroups';
import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

type MockWindow = Window & { __waveMock: MockBackend };
const contextMenu = '.menu.ctxmenu:not(.submenu)';

/** Page point of beat `beat` on track `track`, `dy` px under the lane's top (lane heights as drawn). */
async function at(page: Page, track: number, beat: number, dy = 24) {
  const grid = (await page.locator('.gridArea').boundingBox())!;
  const bw: number = await page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const lanes = page.locator('.lanesCol .trackBlock');
  const lane = (await lanes.nth(track).boundingBox())!, first = (await lanes.nth(0).boundingBox())!;
  return { x: grid.x + beat * bw, y: grid.y + (lane.y - first.y) + dy };
}

test.describe('Playlist groups', () => {
  test('grouped clips select, move and delete together; Ctrl+click picks one; Alt+G ungroups', async ({ app }) => {
    const track = 6;
    // two pattern clips of the song's first pattern, on neighbouring tracks
    const ids = await app.evaluate(async track => {
      const mock = (window as unknown as MockWindow).__waveMock;
      const { project } = await mock.getState();
      const pat = project.patterns[0].id, id = project.nextId;
      const clip = (k: number, start: number) => ({ id: id + k, track: track + k, start, len: 4, offset: 0, kind: 'pat' as const, ref: pat, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false });
      await mock.applyOps([{ op: 'putClips', clips: [clip(0, 8), clip(1, 16)] }]);
      return [id, id + 1];
    }, track);
    const clipOf = (id: number) => engine(app).then(s => s.project.clips.find(c => c.id === id)!);

    // select both (click, Ctrl+click) and group them
    let p = await at(app, track, 9);
    await app.mouse.click(p.x, p.y);
    p = await at(app, track + 1, 17);
    await app.keyboard.down(MOD); await app.mouse.click(p.x, p.y); await app.keyboard.up(MOD);
    await app.keyboard.press('Shift+G');
    await pollEngine(app, s => s.project.clips.filter(c => ids.includes(c.id)).map(c => c.group ?? null)).toEqual([expect.any(Number), expect.any(Number)]);
    const g = (await clipOf(ids[0])).group;
    expect((await clipOf(ids[1])).group).toBe(g);

    // Esc drops the selection; dragging one clip of the group moves both
    await app.keyboard.press('Escape');
    await drag(app, await at(app, track, 9), await at(app, track, 13));
    await pollEngine(app, s => s.project.clips.filter(c => ids.includes(c.id)).map(c => c.start)).toEqual([12, 20]);

    // Ctrl+click picks one clip of the group: dragging it moves it alone
    await app.keyboard.press('Escape');
    p = await at(app, track + 1, 21);
    await app.keyboard.down(MOD); await app.mouse.click(p.x, p.y); await app.keyboard.up(MOD);
    await drag(app, await at(app, track + 1, 21), await at(app, track + 1, 25));
    await pollEngine(app, s => s.project.clips.filter(c => ids.includes(c.id)).map(c => c.start)).toEqual([12, 24]);

    // Alt+G dissolves the group: a drag moves one clip again
    await app.keyboard.press('Escape');
    p = await at(app, track, 13);
    await app.mouse.click(p.x, p.y);
    await app.keyboard.press('Alt+G');
    await pollEngine(app, s => s.project.clips.filter(c => ids.includes(c.id)).map(c => c.group ?? null)).toEqual([null, null]);
    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.clips.find(c => c.id === ids[0])?.group).toBe(g);

    // deleting one clip of the group (right-click) deletes the group
    await app.keyboard.press('Escape');
    p = await at(app, track, 13);
    await app.mouse.click(p.x, p.y, { button: 'right' });
    await pollEngine(app, s => s.project.clips.filter(c => ids.includes(c.id)).length).toBe(0);
  });

  test('grouped tracks fold to strips, keep their clips, and the first track\'s light mutes the group', async ({ app }) => {
    const lane = (i: number) => app.locator('.lanesCol .trackBlock').nth(i).locator('.lane');
    const menu = app.locator(contextMenu);
    // tracks 3 and 4 join track 2's group
    for (const i of [3, 4]) {
      await lane(i).locator('.nm').click({ button: 'right' });
      await menu.getByRole('menuitem', { name: 'Group with above track' }).click();
    }
    await pollEngine(app, s => s.project.tracks.slice(2, 6).map(t => !!t.grouped)).toEqual([false, true, true, false]);
    await expect(lane(3)).toHaveClass(/\bsub\b/);

    // the fold arrow on the group's first track folds its sub-tracks to strips; not an undo step
    const before = (await engine(app)).project.clips.length;
    await lane(2).locator('.mini.fold').click();
    await pollEngine(app, s => s.project.tracks[2].collapsed).toBe(true);
    await expect.poll(async () => Math.round((await lane(3).boundingBox())!.height)).toBe(FOLDED_H);
    await expect(lane(3)).toHaveClass(/folded/);
    expect((await engine(app)).project.clips.length).toBe(before);

    // the group's light mutes every track of it
    await lane(2).locator('.laneled').click();
    await pollEngine(app, s => s.project.tracks.slice(2, 6).map(t => t.muted)).toEqual([true, true, true, false]);
    // one undo takes back the mute (one step), not the fold
    await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.tracks.slice(2, 5).map(t => t.muted)).toEqual([false, false, false]);
    expect((await engine(app)).project.tracks[2].collapsed).toBe(true);

    // a click on a folded strip opens the group again
    await lane(3).click();
    await pollEngine(app, s => !!s.project.tracks[2].collapsed).toBe(false);
    await expect.poll(async () => Math.round((await lane(3).boundingBox())!.height)).toBeGreaterThan(FOLDED_H);
  });
});
