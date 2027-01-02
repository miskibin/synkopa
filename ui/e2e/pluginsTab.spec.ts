// The Browser's Plugins tab: instruments and effects dragged where they should play. Every drop is
// checked in the engine, and is one undo step.
import type { Locator, Page } from '@playwright/test';
import { engine, expect, MOD, pollEngine, test } from './fixtures';

const item = (app: Page, name: string) => app.locator(`.plugtab .fitem[data-plugin="${name}"]`).first();
async function openTab(app: Page) {
  await app.locator('.btabs').getByRole('button', { name: 'PLUGINS' }).click();
  await expect(item(app, 'Hybrid')).toBeVisible();
}
/** Drags a row to a point and lets go there; returns what the label said on the way. */
async function dragTo(app: Page, from: Locator, x: number, y: number) {
  const b = (await from.boundingBox())!;
  await app.mouse.move(b.x + 40, b.y + b.height / 2);
  await app.mouse.down();
  await app.mouse.move(b.x + 60, b.y + 20, { steps: 3 });
  await app.mouse.move(x, y, { steps: 6 });
  const label = await app.locator('.ghost').textContent();
  await app.mouse.up();
  await expect(app.locator('.ghost')).toHaveCount(0);
  return label;
}
const counts = async (app: Page) => { const p = (await engine(app)).project; return [p.channels!.length, p.patterns.length, p.clips.length]; };
/** The dropped instrument's window opens with its preset search focused, where Ctrl+Z is the text's: undo from the list. */
async function undo(app: Page) { await app.locator('.plugtab').focus(); await app.keyboard.press(`${MOD}+z`); }
const search = (app: Page, q: string) => app.getByRole('textbox', { name: 'Search browser' }).fill(q);

test('an instrument dropped on a Playlist track gets a channel, a mixer insert and a pattern there', async ({ app }) => {
  await openTab(app);
  const before = (await engine(app)).project, was = await counts(app);
  const grid = (await app.locator('.gridArea').boundingBox())!, lane = (await app.locator('.trackBlock').nth(4).boundingBox())!;
  const bar = await app.evaluate(async () => { const url = '/src/state/ui.ts'; return (await import(/* @vite-ignore */ url) as { U: { bw: number } }).U.bw * 4; });
  // the middle of bar 3
  const label = await dragTo(app, item(app, 'Hybrid'), grid.x + bar * 2.5, lane.y + lane.height / 2);
  expect(label).toContain('bar 3');
  await expect.poll(() => counts(app)).toEqual(was.map(n => n + 1));
  const p = (await engine(app)).project, ch = p.channels!.at(-1)!, pt = p.patterns.at(-1)!;
  const clip = p.clips.find(c => !before.clips.some(o => o.id === c.id))!;
  expect(ch.kind).toBe('hybrid');
  expect(clip).toMatchObject({ kind: 'pat', ref: pt.id, track: 4, start: 8, len: 4 });
  expect(pt.notes).toEqual([]);
  // an insert of its own, named after it
  expect(before.channels!.some(c => c.insert === ch.insert)).toBe(false);
  expect(p.inserts.find(m => m.id === ch.insert)!.name).toBe(ch.name);
  await undo(app);
  await expect.poll(() => counts(app)).toEqual(was);
});

test('on the Channel Rack an instrument is inserted between channels or replaces one', async ({ app }) => {
  await openTab(app);
  await app.keyboard.press('F6');
  const rows = app.locator('.rackwin [data-ch]');
  await expect(rows.first()).toBeVisible();
  const n = await rows.count(), ids = async () => (await engine(app)).project.channels!.map(c => c.id), old = await ids();
  let r = (await rows.nth(1).boundingBox())!;
  await dragTo(app, item(app, 'Hybrid'), r.x + 30, r.y + 2);
  await expect.poll(async () => (await ids()).length).toBe(n + 1);
  expect((await ids()).filter((_, i) => i !== 1)).toEqual(old);
  await undo(app);
  await expect.poll(ids).toEqual(old);
  r = (await rows.nth(1).boundingBox())!;
  const label = await dragTo(app, item(app, 'Hybrid'), r.x + 30, r.y + r.height / 2);
  expect(label).toMatch(/^Replace/);
  await pollEngine(app, s => s.project.channels!.find(c => c.id === old[1])!.kind).toBe('hybrid');
  expect(await ids()).toEqual(old);
});

test('an effect goes on the mixer insert or on the channel it is dropped on', async ({ app }) => {
  await openTab(app);
  await search(app, 'reverb');
  const strip = (await app.locator('.strip[data-ins="2"]').boundingBox())!;
  const fx = async (id: number) => (await engine(app)).project.inserts.find(m => m.id === id)?.fx.map(f => f.type) ?? [];
  const was = await fx(2);
  await dragTo(app, item(app, 'Reverb'), strip.x + strip.width / 2, strip.y + strip.height / 2);
  await expect.poll(() => fx(2)).toEqual([...was, 'reverb']);
  // on the Playlist it goes nowhere, and says where it can
  const n = (await engine(app)).project.inserts.flatMap(m => m.fx).length;
  const grid = (await app.locator('.gridArea').boundingBox())!;
  await dragTo(app, item(app, 'Reverb'), grid.x + 700, grid.y + 60);
  await expect(app.locator('body')).toContainText('Drop an effect on a mixer insert');
  expect((await engine(app)).project.inserts.flatMap(m => m.fx)).toHaveLength(n);
});

test('an effect on a channel without an insert gives it one that plays on into its track, as one undo step', async ({ app }) => {
  await openTab(app);
  await app.keyboard.press('F6');
  const id = (await engine(app)).project.channels![0].id;
  await app.evaluate(async id => {
    const mock = (window as unknown as { __waveMock: { applyOps(o: unknown[]): Promise<unknown>; getState(): Promise<{ project: { channels: { id: number }[] } }> } }).__waveMock;
    await mock.applyOps([{ op: 'putChannel', channel: { ...(await mock.getState()).project.channels.find(c => c.id === id)!, insert: null } }]);
  }, id);
  const chan = async () => { const p = (await engine(app)).project, c = p.channels!.find(x => x.id === id)!; return [c.insert ?? null, p.inserts.find(m => m.id === c.insert)?.fx.map(f => f.type) ?? null]; };
  await expect.poll(chan).toEqual([null, null]);
  await search(app, 'reverb');
  const r = (await app.locator(`.rackwin [data-ch="${id}"]`).boundingBox())!;
  await dragTo(app, item(app, 'Reverb'), r.x + 30, r.y + r.height / 2);
  await expect.poll(async () => (await chan())[1]).toEqual(['reverb']);
  // the track's insert, with its effects and sends, still comes after
  const p = (await engine(app)).project, own = p.inserts.find(m => m.id === p.channels!.find(c => c.id === id)!.insert)!;
  const on = p.clips.filter(c => c.kind === 'pat' && p.patterns.find(x => x.id === c.ref)!.notes.some(n => n.ch === id)).map(c => p.tracks[c.track].insert);
  expect(on[0]).toBeGreaterThan(0);
  expect(own).toMatchObject({ master: false, sends: [{ to: on[0], gain: 1 }] });
  await app.keyboard.press(`${MOD}+z`);
  await expect.poll(chan).toEqual([null, null]);
});

test('Delete in the Plugins list never deletes the clips selected in the Playlist', async ({ app }) => {
  await openTab(app);
  const n = (await counts(app))[2], grid = (await app.locator('.gridArea').boundingBox())!;
  const lane = (await app.locator('.trackBlock').nth(0).boundingBox())!;
  await app.mouse.click(grid.x + 60, lane.y + 8);
  const selected = () => app.evaluate(async () => { const url = '/src/state/ui.ts'; return (await import(/* @vite-ignore */ url) as { U: { sel: number[] } }).U.sel.length; });
  await expect.poll(selected).toBe(1);
  await item(app, 'Hybrid').click();
  for (const key of ['Delete', 'Backspace', `${MOD}+x`]) await app.keyboard.press(key);
  expect(await selected()).toBe(1);
  expect((await counts(app))[2]).toBe(n);
  // a plugin just dropped is the Playlist's: there Delete takes its clip away
  await dragTo(app, item(app, 'Serum'), grid.x + 700, lane.y + lane.height * 4.5);
  await expect.poll(async () => (await counts(app))[2]).toBe(n + 1);
  await app.keyboard.press('Delete');
  await expect.poll(async () => (await counts(app))[2]).toBe(n);
});

test('Plugins tab: search, favourites, sections and adding from the keyboard', async ({ app }) => {
  await openTab(app);
  const was = await counts(app);
  await item(app, 'Hybrid').click({ button: 'right' });
  await app.getByText('Add to favourites').click();
  await expect(app.locator('.plugtab .bhead').first()).toContainText('FAVOURITES');
  await expect(app.locator('.plugtab .fitem[data-plugin="Hybrid"]')).toHaveCount(2);
  // three tabs fit the default width with their whole names
  expect(await app.locator('.btabs > button').evaluateAll(bs => bs.filter(b => b.scrollWidth > b.clientWidth).map(b => b.textContent))).toEqual([]);
  await app.screenshot({ path: 'e2e/.results/plugins-tab.png' });
  await app.locator('.bfilter').getByRole('button', { name: 'Effects' }).click();
  await expect(item(app, 'Hybrid')).toHaveCount(0);
  await app.locator('.bfilter').getByRole('button', { name: 'All' }).click();
  await search(app, 'zzzz');
  await expect(app.locator('.plugtab')).toContainText('No plugin matches');
  await search(app, 'hybrid');
  await app.keyboard.press('Enter');
  await expect.poll(async () => (await counts(app))[0]).toBe(was[0] + 1);
});

test('a header drop links the existing lane without creating clips, reopens the instrument and undoes in one step', async ({ app }) => {
  await openTab(app);
  const lane = app.locator('[data-track-header="0"]'), b = (await lane.boundingBox())!;
  const before = (await engine(app)).project;
  expect(await dragTo(app, item(app, 'Hybrid'), b.x + 70, b.y + 15)).toContain('instrument track');
  await pollEngine(app, s => s.project.tracks[0].instrumentChannel).toBeDefined();
  const p = (await engine(app)).project, t = p.tracks[0], c = p.channels!.at(-1)!;
  expect(t).toMatchObject({ instrumentChannel: c.id, insert: c.insert, name: c.name, color: c.color });
  expect(p.inserts.find(m => m.id === t.insert)).toMatchObject({ name: c.name, color: c.color, master: false, sends: [{ to: before.tracks[0].insert, gain: 1 }] });
  expect(p.clips).toEqual(before.clips);
  expect(p.patterns).toHaveLength(before.patterns.length + 1);
  expect(p.patterns.at(-1)).toMatchObject({ id: t.instrumentPattern, name: c.name, color: c.color, notes: [] });
  const win = app.locator(`[data-channel-window="${c.id}"]`);
  await win.locator('.closebtn').first().click();
  await expect(win).toHaveCount(0);
  await lane.locator('.nm').dblclick();
  await expect(win).toBeVisible();
  await undo(app);
  await pollEngine(app, s => s.project.tracks[0]).toEqual(before.tracks[0]);
  const restored = (await engine(app)).project;
  expect(restored.patterns).toEqual(before.patterns);
  expect(restored.inserts).toEqual(before.inserts);
  expect(restored.channels).toEqual(before.channels);
});

test('instrument track lights and icons follow edits from all three views', async ({ app }) => {
  await openTab(app);
  const lane = app.locator('[data-track-header="4"]'), b = (await lane.boundingBox())!;
  await dragTo(app, item(app, 'Music Box'), b.x + 70, b.y + 15);
  await app.locator('.chanwin .closebtn').first().click();
  const { instrumentChannel: id, insert } = (await engine(app)).project.tracks[4];
  const strip = app.locator(`.strip[data-ins="${insert}"]`);
  const flags = () => pollEngine(app, ({ project: p }) => {
    const t = p.tracks[4], m = p.inserts.find(x => x.id === insert)!, c = p.channels!.find(x => x.id === id)!;
    return [t.muted, c.mute, m.muted, t.solo, c.solo, m.solo];
  });
  await lane.locator('.laneled').click();
  await flags().toEqual([true, true, true, false, false, false]);
  await strip.locator('.mixled').click({ button: 'right' });
  await flags().toEqual([false, false, false, true, true, true]);
  await strip.locator('.nmrow').click({ button: 'right' });
  await app.getByRole('group', { name: 'Track icons' }).getByRole('button', { name: 'Bass', exact: true }).click();
  await expect(lane.locator('.laneicon svg')).toHaveAttribute('aria-label', 'Bass');
  await app.keyboard.press('F6');
  const row = app.locator(`.rackwin [data-ch="${id}"]`);
  await expect(row.locator('.cicon svg')).toHaveAttribute('aria-label', 'Bass');
  await row.locator('.rkled').click({ button: 'right' });
  await flags().toEqual([false, false, false, false, false, false]);
});

test('drawing on two instrument tracks selects each default pattern and records notes on its own channel', async ({ app }) => {
  await openTab(app);
  const a = (await app.locator('[data-track-header="4"]').boundingBox())!;
  const b = (await app.locator('[data-track-header="6"]').boundingBox())!;
  await app.keyboard.down('Shift');
  await dragTo(app, item(app, 'Hybrid'), a.x + 70, a.y + 15);
  await dragTo(app, item(app, 'Music Box'), b.x + 70, b.y + 15);
  await app.keyboard.up('Shift');
  await expect(app.locator('.chanwin')).toHaveCount(0);
  await pollEngine(app, s => s.project.tracks[6].instrumentPattern).toBeDefined();
  const tracks = (await engine(app)).project.tracks;
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const x = grid.x + 185, y = a.y + a.height / 2;
  await app.mouse.click(x, y);
  await app.mouse.click(x, b.y + b.height / 2);
  for (const i of [4, 6]) {
    await pollEngine(app, s => s.project.clips.find(c => c.track === i && c.kind === 'pat')?.ref).toBe(tracks[i].instrumentPattern);
  }
  await app.mouse.dblclick(x + 32, y);
  const roll = app.locator('.rollwin .parea > canvas');
  await expect(roll).toBeVisible();
  await roll.click({ position: { x: 180, y: 120 } });
  await pollEngine(app, s => s.project.patterns.find(p => p.id === tracks[4].instrumentPattern)?.notes.map(n => n.ch)).toEqual([tracks[4].instrumentChannel]);
  await app.locator('.rollwin .closebtn').first().click();
  await expect(roll).toBeHidden();
  await app.keyboard.down('Alt');
  await app.mouse.dblclick(x + 32, y);
  await app.keyboard.up('Alt');
  await expect(app.locator('.rackwin')).toBeVisible();
});

test('Track mode links an existing instrument, accepts FX and unassigns without deleting the sound', async ({ app }) => {
  await openTab(app);
  const lane = app.locator('[data-track-header="6"]'), before = (await engine(app)).project;
  const channel = before.channels![0];
  const mode = async () => {
    await lane.locator('.nm').click({ button: 'right' });
    await app.getByRole('menuitem', { name: 'Track mode' }).hover();
  };
  await mode();
  await app.getByRole('menuitem', { name: 'Instrument track' }).hover();
  await app.getByRole('menuitem', { name: 'Use existing' }).hover();
  await app.getByRole('menuitem', { name: channel.name, exact: true }).click();
  await pollEngine(app, s => s.project.tracks[6].instrumentChannel).toBe(channel.id);
  const t = (await engine(app)).project.tracks[6];
  await search(app, 'reverb');
  const box = (await lane.boundingBox())!;
  await dragTo(app, item(app, 'Reverb'), box.x + 50, box.y + 18);
  await pollEngine(app, s => s.project.inserts.find(m => m.id === t.insert)!.fx.map(f => f.type)).toEqual(['reverb']);
  await app.keyboard.press('Escape');
  await mode();
  await app.getByRole('menuitemcheckbox', { name: 'Unassigned' }).click();
  await pollEngine(app, s => s.project.tracks[6].instrumentChannel).toBeUndefined();
  const p = (await engine(app)).project;
  expect(p.tracks[6].instrumentPattern).toBeUndefined();
  expect(p.channels!.map(c => c.id)).toEqual(before.channels!.map(c => c.id));
  expect(p.patterns.some(pt => pt.id === t.instrumentPattern)).toBe(true);
});

test('keyboard navigation draws the last plugin match beyond the initial window', async ({ app }) => {
  await openTab(app);
  await search(app, 'a');
  const list = app.locator('.plugtab');
  await list.focus();
  await list.press('End');
  await expect.poll(() => list.evaluate(el => el.scrollTop)).toBeGreaterThan(240);
  await expect(list.locator('[aria-selected=true]')).toBeInViewport();
});

test('double-clicking two instrument track names keeps both windows open and reuses each one', async ({ app }) => {
  await openTab(app);
  const a = app.locator('[data-track-header="4"]'), b = app.locator('[data-track-header="6"]');
  await app.keyboard.down('Shift');
  for (const [lane, name] of [[a, 'Music Box'], [b, 'Hybrid']] as const) {
    const box = (await lane.boundingBox())!;
    await dragTo(app, item(app, name), box.x + 70, box.y + 15);
  }
  await app.keyboard.up('Shift');
  const tracks = (await engine(app)).project.tracks;
  const instrument = (i: number) => app.locator(`[data-channel-window="${tracks[i].instrumentChannel}"]`);
  for (const lane of [a, b, a]) await lane.locator('.nm').dblclick();
  await expect(instrument(4)).toBeVisible();
  await expect(instrument(6)).toBeVisible();
  await expect(app.locator('.chanwin')).toHaveCount(2);
  await instrument(4).locator('.closebtn').first().click();
  await expect(instrument(6)).toBeVisible();
});
