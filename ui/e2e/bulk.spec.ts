import { engine, expect, MOD, pollEngine, test } from './fixtures';

// Several tracks, mixer strips or channels at once: select them, right-click one, act on all.
test('tracks: a Shift+click range is deleted from the menu of one of them, in one undo step', async ({ app }, testInfo) => {
  const before = (await engine(app)).project.tracks.map(t => t.name);
  const head = (i: number) => app.locator(`[data-track-header="${i}"] .nm`);
  await head(0).click();
  await head(2).click({ modifiers: ['Shift'] });
  await expect(app.locator('.lane.sel')).toHaveCount(3);
  await head(1).click({ button: 'right' });
  const menu = app.locator('.menu').first();
  await expect(menu).toContainText('3 tracks');
  await app.screenshot({ path: testInfo.outputPath('tracks.png') });
  await menu.getByText('Delete 3 selected').click();
  await pollEngine(app, s => s.project.tracks.map(t => t.name)).toEqual(before.slice(3));
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.tracks.map(t => t.name)).toEqual(before);
});

test('tracks: Select unused picks the empty ones; Escape lets go; right-click outside acts on that track alone', async ({ app }) => {
  await app.evaluate(async () => {
    const m = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { tracks: object[] } }> } }).__waveMock;
    const t = (await m.getState()).project.tracks[0];
    await m.applyOps([91001, 91002].map(id => ({ op: 'putTrack', track: { ...t, id, name: 'Spare ' + id, insert: 0, grouped: false } })));
  });
  const p = (await engine(app)).project, n = p.tracks.length;
  const empty = p.tracks.filter((t, i) => !t.arm && !p.clips.some(c => c.track === i)).length;
  const spare = app.locator(`[data-track-header="${n - 1}"] .nm`);
  const head0 = app.locator('[data-track-header="0"] .nm');
  await spare.scrollIntoViewIfNeeded();
  await spare.click({ button: 'right' });
  await app.locator('.menu').getByText('Select unused').click();
  await expect(app.locator('.lane.sel')).toHaveCount(empty);
  await head0.click({ button: 'right' });
  await expect(app.locator('.menu').first()).toContainText('Auto-name');
  await app.keyboard.press('Escape');
  await expect(app.locator('.lane.sel')).toHaveCount(empty);
  await app.keyboard.press('Escape');
  await expect(app.locator('.lane.sel')).toHaveCount(0);
});

test('mixer: a range of strips goes into a new bus', async ({ app }, testInfo) => {
  const ids = (await engine(app)).project.inserts.filter(m => m.id !== 0).slice(0, 3).map(m => m.id);
  const name = (id: number) => app.locator(`.strip[data-ins="${id}"] .nmrow`);
  await name(ids[0]).click();
  await name(ids[2]).click({ modifiers: ['Shift'] });
  await expect(app.locator('.strip.multi')).toHaveCount(2);
  await name(ids[1]).click({ button: 'right' });
  await expect(app.locator('.menu').first()).toContainText('3 mixer inserts');
  await app.locator('.menu').getByText('Output to').hover();
  await app.screenshot({ path: testInfo.outputPath('mixer.png') });
  await app.getByText('New bus…').first().click();
  const input = app.locator('.menu input');
  await input.fill('Test bus');
  await input.press('Enter');
  await pollEngine(app, s => {
    const bus = s.project.inserts.find(m => m.name === 'Test bus');
    return !!bus && ids.every(id => { const m = s.project.inserts.find(x => x.id === id)!; return m.master === false && m.sends?.some(v => v.to === bus.id); });
  }).toBe(true);
});

test('channel rack: the menu of selected channels gives each its own insert', async ({ app }, testInfo) => {
  await app.getByRole('button', { name: 'Channel rack' }).click();
  const cs = (await engine(app)).project.channels!.slice(0, 3), row = (i: number) => app.locator(`.rackwin [data-ch="${cs[i].id}"]`).getByText(cs[i].name, { exact: true });
  // the first channel is the selected one: a plain click would open its window over the rack
  await row(2).click({ modifiers: ['Shift'] });
  await row(1).click({ button: 'right' });
  await expect(app.locator('.menu').first()).toContainText('3 channels');
  await app.locator('.menu').getByText('Mixer channel').hover();
  await app.screenshot({ path: testInfo.outputPath('rack.png') });
  await app.getByText('Each to its own insert').first().click();
  await pollEngine(app, s => cs.map(c => s.project.inserts.find(m => m.id === s.project.channels!.find(x => x.id === c.id)!.insert)?.name)).toEqual(cs.map(c => c.name));
});

test('File, Import, Audio to the Playlist puts each file on a free track at the song position', async ({ app }, testInfo) => {
  const before = (await engine(app)).project.clips.length;
  const chooser = app.waitForEvent('filechooser');
  await app.getByText('File', { exact: true }).first().click();
  await app.locator('.menu').getByText('Import', { exact: true }).hover();
  await app.getByText('Audio to the Playlist…').click();
  await (await chooser).setFiles(['Take A.wav', 'Take B.wav'].map(name => ({ name, mimeType: 'audio/wav', buffer: Buffer.from('RIFF') })));
  await pollEngine(app, s => s.project.clips.length).toBe(before + 2);
  const p = (await engine(app)).project, made = p.clips.slice(-2);
  expect(made.map(c => p.sources.find(s => s.id === c.ref)!.name)).toEqual(['Take A', 'Take B']);
  expect(made[1].track).toBe(made[0].track + 1);
  for (const c of made) expect(p.clips.some(o => o.id !== c.id && o.track === c.track && o.start < c.start + c.len && o.start + o.len > c.start)).toBe(false);
  await app.screenshot({ path: testInfo.outputPath('import.png') });
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips.length).toBe(before);
});
