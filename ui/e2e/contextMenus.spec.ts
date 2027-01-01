import type { MockBackend } from '../src/api/mock';
import { DEFAULT_TRACK_HEIGHT } from '../src/lib/clipOps';
import { centre, drag, engine, expect, pollEngine, test, MOD } from './fixtures';

type MockWindow = Window & { __waveMock: MockBackend };
const contextMenu = '.menu.ctxmenu:not(.submenu)';

test('Playlist track menu: rename, pick a less common icon, and reset a resized lane', async ({ app }) => {
  const track = (await engine(app)).project.tracks[0];
  const lane = app.locator('.lanesCol .lane').first();
  const menu = app.locator(contextMenu);
  const open = () => lane.locator('.nm').click({ button: 'right' });

  await open();
  await expect(menu.getByRole('menuitem', { name: 'Height: default' })).toHaveCount(0);
  const icons = menu.getByRole('group', { name: 'Track icons' });
  const more = icons.getByRole('button', { name: 'Show all track icons' });
  await expect(icons.getByRole('button')).toHaveCount(5);
  await more.click();
  await expect(icons.getByRole('button', { name: 'Show suggested track icons' })).toHaveAttribute('aria-expanded', 'true');
  await icons.getByRole('button', { name: 'Guitar', exact: true }).click();
  await pollEngine(app, s => s.project.tracks.find(t => t.id === track.id)?.icon).toBe('guitar');

  await open();
  await expect(icons.getByRole('button', { name: 'Guitar', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await menu.getByRole('button', { name: 'Rename track…' }).click();
  const name = menu.getByRole('textbox');
  await expect(name).toBeFocused();
  await name.fill('Guitar layers');
  await name.press('Enter');
  await pollEngine(app, s => s.project.tracks.find(t => t.id === track.id)?.name).toBe('Guitar layers');

  const handle = await centre(lane.locator('.lresize'));
  await drag(app, handle, { ...handle, y: handle.y + 20 });
  await pollEngine(app, s => s.project.tracks.find(t => t.id === track.id)?.h).toBe(DEFAULT_TRACK_HEIGHT + 20);
  await open();
  await menu.getByRole('menuitem', { name: 'Height: default' }).click();
  await pollEngine(app, s => s.project.tracks.find(t => t.id === track.id)?.h).toBe(DEFAULT_TRACK_HEIGHT);
});

test('Channel Rack menu: fill steps directly, then burn an active loop', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  const rack = app.locator('.rackwin');
  const { project } = await engine(app);
  const hat = project.channels!.find(c => c.name === 'Hat')!;
  const patternId = project.patterns[0].id;
  const menu = app.locator(contextMenu);
  const open = () => rack.getByRole('button', { name: 'Drums Hat', exact: true }).click({ button: 'right' });
  const burn = menu.getByRole('menuitem', { name: 'Burn repeats into steps' });

  await open();
  await expect(burn).toHaveCount(0);
  const fill = menu.getByRole('group', { name: 'Fill every … steps' });
  await expect(fill.getByRole('button')).toHaveCount(3);
  await fill.getByRole('button', { name: 'Fill every 4 steps' }).click();
  const steps = () => pollEngine(app, ({ project }) => project.patterns.find(p => p.id === patternId)!
    .notes.filter(n => n.ch === hat.id).map(n => n.step).sort((a, b) => a - b));
  await steps().toEqual([0, 4, 8, 12]);

  // Seed the same one-hit, four-step loop a user can set with Loop → 4 steps.
  await app.evaluate(async ({ patternId, channelId }) => {
    const mock = (window as unknown as MockWindow).__waveMock;
    const pattern = (await mock.getState()).project.patterns.find(p => p.id === patternId)!;
    await mock.applyOps([{ op: 'putPattern', pattern: {
      ...pattern,
      notes: pattern.notes.filter(n => n.ch !== channelId || n.step < 4),
      channelLoops: { ...pattern.channelLoops, [channelId]: 4 },
    } }]);
  }, { patternId, channelId: hat.id });
  await open();
  await burn.click();
  await steps().toEqual([0, 4, 8, 12]);
  await pollEngine(app, s => s.project.patterns.find(p => p.id === patternId)?.channelLoops?.[hat.id]).toBeFalsy();
  await open();
  await expect(burn).toHaveCount(0);
  await menu.getByRole('button', { name: 'Rename channel…' }).click();
  const name = menu.getByRole('textbox');
  await expect(name).toBeFocused();
  await name.fill('Closed 808');
  await name.press('Enter');
  await pollEngine(app, s => s.project.channels?.find(c => c.id === hat.id)?.name).toBe('Closed 808');
});

test('Audio clip menu keeps pitch and analysis handy, with export and vocal actions grouped', async ({ app }) => {
  const { clipIds } = await app.evaluate(() => (window as unknown as MockWindow).__waveMock.importAudio({
    paths: ['Loop.wav'], track: 0, beat: 18,
  }));
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  await app.mouse.click(grid.x + 19 * bw, grid.y + 8, { button: 'right' });
  const root = app.locator(contextMenu);
  await expect(root.getByRole('menuitem', { name: 'Edit pitch…' })).toBeVisible();
  await expect(root.getByRole('menuitem', { name: 'Detect tempo, key and chords…' })).toBeVisible();
  await expect(root.getByRole('menuitem', { name: /Smart Variations…\s*ALPHA/ })).toBeVisible();
  await expect(root.getByRole('menuitem', { name: 'Smart Transitions…', exact: true })).toBeVisible();
  await expect(root.getByRole('menuitem', { name: /Duplicate|Auto vocal|Export in place|Select all from this source/ })).toHaveCount(0);
  await root.getByRole('menuitem', { name: 'Audio tools' }).hover();
  const sub = app.locator('.ctxmenu.submenu');
  await expect(sub.getByRole('menuitem', { name: /Auto vocal/ })).toHaveCount(2);
  await root.getByRole('menuitem', { name: 'Sample & export' }).hover();
  await expect(sub.getByRole('menuitem', { name: /Export in place/ })).toBeVisible();
  await sub.getByRole('menuitem', { name: 'Select all from this source' }).click();
  const source = (await engine(app)).project.clips.find(c => c.id === clipIds[0])!.ref;
  await app.keyboard.press(`${MOD}+b`);
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'audio' && c.ref === source)).toHaveLength(2);
});

test('Make unique as sample gives one clip a file of only its part (#930)', async ({ app }) => {
  const track = 3, start = 18;
  const { clipIds, sourceIds } = await app.evaluate(({ track, start }) =>
    (window as unknown as MockWindow).__waveMock.importAudio({ paths: ['Guitar Loop.wav'], track, beat: start }), { track, start });
  // a part from the middle of the recording, and two more clips of it
  const whole = (await engine(app)).project.clips.find(c => c.id === clipIds[0])!;
  const others = [{ ...whole, id: 70001, track: 4 }, { ...whole, id: 70002, track: 5, offset: 3, len: 5 }];
  await app.evaluate(clips => (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock
    .applyOps([{ op: 'putClips', clips }]), [{ ...whole, offset: 4, len: 6 }, ...others]);
  await pollEngine(app, s => s.project.clips.find(c => c.id === whole.id)?.len).toBe(6);
  const before = (await engine(app)).project;

  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const top = before.tracks.slice(0, track).reduce((y, t) => y + t.h, 0);
  await app.mouse.click(grid.x + (start + 2) * bw, grid.y + top + 8, { button: 'right' });
  const menu = app.locator(contextMenu);
  await expect(menu.getByRole('menuitem', { name: 'Make unique', exact: true })).toBeVisible();
  await menu.getByRole('menuitem', { name: 'Make unique as sample' }).click();

  await pollEngine(app, s => s.project.sources.length).toBe(before.sources.length + 1);
  const p = (await engine(app)).project, clip = p.clips.find(c => c.id === whole.id)!;
  const made = p.sources.find(s => s.id === clip.ref)!, old = p.sources.find(s => s.id === sourceIds[0])!;
  expect(made.dur).toBeCloseTo(6 * 60 / p.bpm, 6);
  expect(made.path).not.toBe(old.path);
  expect(clip).toMatchObject({ track, start, len: 6 });
  expect(clip.offset).toBeCloseTo(0, 6);
  expect(p.tracks).toEqual(before.tracks);
  expect(p.clips.filter(c => c.ref === sourceIds[0])).toEqual(others);
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips).toEqual(before.clips);
  await pollEngine(app, s => s.project.sources).toEqual(before.sources);
});

test('Audio clip menu: rename the source and split at either position', async ({ app }) => {
  const track = 3, start = 18;
  const { clipIds, sourceIds } = await app.evaluate(({ track, start }) =>
    (window as unknown as MockWindow).__waveMock.importAudio({ paths: ['Guitar Loop.wav'], track, beat: start }), { track, start });
  const [clipId] = clipIds;
  const [sourceId] = sourceIds;
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const top = (await engine(app)).project.tracks.slice(0, track).reduce((y, t) => y + t.h, 0);
  const menu = app.locator(contextMenu);
  const at = (beat: number) => grid.x + beat * bw;
  const open = () => app.mouse.click(at(start + 2.1), grid.y + top + 8, { button: 'right' });

  await open();
  await menu.getByRole('button', { name: 'Rename sample…' }).click();
  const input = menu.getByRole('textbox');
  await expect(input).toBeFocused();
  await input.fill('Tracked guitar');
  await input.press('Enter');
  await pollEngine(app, s => s.project.sources.find(p => p.id === sourceId)?.name).toBe('Tracked guitar');

  const starts = () => pollEngine(app, s => s.project.clips.filter(c => c.ref === sourceId)
    .map(c => c.start).sort((a, b) => a - b));
  await open();
  await menu.getByRole('group', { name: 'Split', exact: true }).getByRole('button', { name: 'Split here' }).click();
  await starts().toEqual([start, start + 2]);
  await app.keyboard.press(`${MOD}+z`);
  await starts().toEqual([start]);

  const ruler = (await app.locator('canvas.ruler:not(.tpstrip):not(.mkstrip)').boundingBox())!;
  await app.mouse.click(at(start + 4), ruler.y + ruler.height / 2);
  await open();
  await menu.getByRole('button', { name: 'Split at playhead' }).click();
  await starts().toEqual([start, start + 4]);
  await pollEngine(app, s => s.project.clips.find(c => c.id === clipId)?.len).toBe(4);
});

test('Channel Rack fits a large plugin collection on a laptop and adds the last instrument', async ({ app }) => {
  await app.setViewportSize({ width: 1366, height: 768 });
  await app.evaluate(async () => {
    const mock = (window as unknown as MockWindow).__waveMock;
    const scan = await mock.pluginScan(false);
    scan.instruments = Array.from({ length: 64 }, (_, i) => ({
      ...scan.instruments![0], name: 'Synth ' + i, cid: 'id' + i,
    }));
    mock.pluginScan = async () => scan;
    const modulePath = '/src/state/pluginScan.ts';
    await (await import(/* @vite-ignore */ modulePath)).runPluginScan(true);
  });
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  await app.locator('.addch').click();
  const menu = app.locator(contextMenu);
  await expect(menu.getByText('Rescan plugins')).toBeInViewport({ ratio: 1 });
  await menu.getByRole('menuitem', { name: 'Plugin picker…' }).click();
  await app.getByPlaceholder('Search instruments, presets and plugins').fill('synth 63');
  await expect(app.locator('.fxp-row').first()).toContainText('Synth 63');
  await app.keyboard.press('Enter');
  await pollEngine(app, s => s.project.channels?.some(c => c.kind === 'plugin' && c.name === 'Synth 63')).toBe(true);
});

test('Pattern clip menu: merge the selected pattern clips into one, undo, and Ctrl+G', async ({ app }) => {
  const { project } = await engine(app);
  const pats = project.clips.filter(c => c.kind === 'pat');
  expect(pats.length).toBeGreaterThanOrEqual(3);
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const bw = await app.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const top = (t: number) => project.tracks.slice(0, t).reduce((y, x) => y + x.h, 0);
  const at = (c: { start: number; track: number }, dy = 30) => ({ x: grid.x + (c.start + 1.3) * bw, y: grid.y + top(c.track) + dy });
  const menu = app.locator(contextMenu);
  const merge = menu.getByRole('menuitem', { name: /Merge pattern clips/ });
  const select = async (cs: typeof pats) => {
    await app.mouse.click(at(cs[0]).x, at(cs[0]).y);
    await app.keyboard.down(MOD);
    for (const c of cs.slice(1)) await app.mouse.click(at(c).x, at(c).y);
    await app.keyboard.up(MOD);
  };

  // one clip: greyed out, saying why
  await app.mouse.click(at(pats[0], 8).x, at(pats[0], 8).y, { button: 'right' });
  await expect(merge).toBeDisabled();
  await expect(merge).toHaveAttribute('title', 'Select two or more pattern clips to merge them');
  await app.keyboard.press('Escape');

  // the clips of one track merge into one clip there
  const one = pats.filter(c => c.track === pats[0].track);
  expect(one.length).toBeGreaterThanOrEqual(2);
  await select(one);
  await app.mouse.click(at(one[0], 8).x, at(one[0], 8).y, { button: 'right' });
  await merge.click();
  const start = Math.min(...one.map(c => c.start)), end = Math.max(...one.map(c => c.start + c.len));
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'pat' && c.track === one[0].track).map(c => [c.start, c.len])).toEqual([[start, end - start]]);
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'pat').length).toBe(pats.length - one.length + 1);
  const merged = (await engine(app)).project.patterns.at(-1)!;
  expect(merged.name).toBe(`${project.patterns.find(p => p.id === one[0].ref)!.name} merged`);
  await expect(app.locator('[data-patsel]')).toContainText(merged.name);

  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips.map(c => c.id)).toEqual(project.clips.map(c => c.id));
  await pollEngine(app, s => s.project.patterns.length).toBe(project.patterns.length);

  await select(one.slice(0, 2));
  await app.keyboard.press(`${MOD}+g`);
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'pat').length).toBe(pats.length - 1);
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips.map(c => c.id)).toEqual(project.clips.map(c => c.id));

  // this session routes every track to its own insert and the channels follow their track:
  // clips on different tracks would sound different on one, so the merge says so and changes nothing
  await select(pats);
  await app.mouse.click(at(pats[0], 8).x, at(pats[0], 8).y, { button: 'right' });
  await merge.click();
  await expect(app.locator('[data-readout]')).toContainText("Can't merge: these clips are on tracks that sound different");
  await pollEngine(app, s => s.project.clips.map(c => c.id)).toEqual(project.clips.map(c => c.id));
});
