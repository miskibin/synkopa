import type { Page } from '@playwright/test';
import { engine, expect, MOD, pollEngine, test } from './fixtures';

// A track, a channel and an insert that are one sound are renamed together, from any of the three.
const type = async (app: Page, name: string) => {
  const input = app.locator('.menu input');
  await input.fill(name);
  await input.press('Enter');
};

test('renaming the track, the channel or the insert renames all three in one undo step', async ({ app }, testInfo) => {
  const p = (await engine(app)).project;
  const c = p.channels!.find(x => x.name === 'Kick')!, lane = p.tracks.length - 1, t = p.tracks[lane];
  // routed together only: no Instrument track link, and no notes on the lane
  await app.evaluate(async ([ch, tr]) => {
    const m = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock;
    await m.applyOps([{ op: 'putInsert', insert: { id: 90001, name: 'Insert X', color: '#888888', vol: 0.8, pan: 0, muted: false, solo: false, fx: [] } },
      { op: 'removeClips', ids: (ch as { clips: number[] }).clips },
      { op: 'putChannel', channel: { ...(ch as { c: object }).c, insert: 90001 } }, { op: 'putTrack', track: { ...tr as object, insert: 90001 } }]);
  }, [{ c, clips: p.clips.map(x => x.id) }, t] as const);
  const names = (s: Awaited<ReturnType<typeof engine>>) => [s.project.tracks[lane].name, s.project.channels!.find(x => x.id === c.id)!.name, s.project.inserts.find(x => x.id === 90001)!.name];
  const before = names(await engine(app));

  const head = app.locator(`[data-track-header="${lane}"] .nm`);
  await head.scrollIntoViewIfNeeded();
  await head.dblclick();
  await type(app, 'Boom');
  await pollEngine(app, names).toEqual(['Boom', 'Boom', 'Boom']);
  await expect(app.locator('.tbstatus')).toContainText('Renamed to “Boom”: Playlist, Channel rack, Mixer');
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, names).toEqual(before);

  await app.getByRole('button', { name: 'Channel rack' }).click();
  await app.locator(`.rackwin [data-ch="${c.id}"]`).getByText('Kick', { exact: true }).click({ button: 'right' });
  await app.locator('.menu').getByText('Rename channel', { exact: false }).last().click();
  await type(app, 'Thump');
  await pollEngine(app, names).toEqual(['Thump', 'Thump', 'Thump']);
  await app.screenshot({ path: testInfo.outputPath('renamed.png') });
});

test('Split by channel leaves every part with one name and a mixer insert of its own, playing on through the old one', async ({ app }, testInfo) => {
  const before = (await engine(app)).project, bus = before.tracks[0].insert;
  await app.locator('.pitem').filter({ hasText: 'Beat' }).click({ button: 'right' });
  await app.locator('.menu').getByText('Split by channel').click();
  await pollEngine(app, s => s.project.patterns.some(p => p.name === 'Beat')).toBe(false);
  const p = (await engine(app)).project, parts = p.patterns.filter(x => x.name.startsWith('Beat – '));
  expect(parts.length).toBeGreaterThan(1);
  for (const pt of parts) {
    const c = p.channels!.find(x => x.id === pt.notes[0].ch)!, was = before.channels!.find(x => x.id === c.id)!;
    const lane = p.tracks[p.clips.find(x => x.kind === 'pat' && x.ref === pt.id)!.track];
    expect(lane.name).toBe(c.name);
    if (was.insert != null) { expect(c.insert).toBe(was.insert); continue; }
    const m = p.inserts.find(x => x.id === c.insert)!;
    expect(m.name).toBe(c.name);
    expect(lane.insert).toBe(m.id);
    expect(m.sends).toEqual([{ to: bus, gain: 1 }]);
  }
  await app.screenshot({ path: testInfo.outputPath('split.png') });
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.tracks.map(t => t.name)).toEqual(before.tracks.map(t => t.name));
});
