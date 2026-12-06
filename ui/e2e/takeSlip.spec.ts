import type { Page } from '@playwright/test';
import { engine, expect, MOD, pollEngine, test } from './fixtures';

/** Three loop passes over beats 8–12 on track 0, as `finishRec` lands them (each file with its handles). */
async function loopTakes(page: Page) {
  await page.evaluate(async () => {
    type Rec = { track: number; clipStart: number; t0: number; peaks: number[]; sent: number; lap: [number, number]; pass: number };
    const m = (window as unknown as { __waveMock: { p: { loop: unknown; bpm: number }; rec: Rec; finishRec(): void } }).__waveMock;
    m.p.loop = { a: 8, b: 12 };
    const pass = 4 * 60 / m.p.bpm * 100, total = Math.round(pass * 3 + 20), peaks: number[] = [];
    for (let i = 0; i < total; i++) {
      const a = (0.25 + 0.2 * Math.floor(i / pass)) * (0.4 + 0.6 * Math.abs(Math.sin(i / 6)));
      peaks.push(-a, a);
    }
    m.rec = { track: 0, clipStart: 8, t0: 0, peaks, sent: 0, lap: [8, 12], pass: 3 };
    m.finishRec();
    const url = '/src/state/ui.ts';
    const st = (await import(/* @vite-ignore */ url)) as { setU: (...a: unknown[]) => void };
    const { project } = await (window as unknown as { __waveMock: { getState(): Promise<{ project: { tracks: { id: number }[] } }> } }).__waveMock.getState();
    st.setU('takesOpen', project.tracks[0].id, true);
  });
}

/** Page point at `beat` in take lane `k` of track 0. */
async function lane(page: Page, k: number, beat: number) {
  const grid = (await page.locator('.gridArea').boundingBox())!;
  const bw: number = await page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  const t0 = (await engine(page)).project.tracks[0];
  return { x: grid.x + beat * bw, y: grid.y + t0.h + 30 * k + 15, bw };
}

const offsets = (page: Page) => engine(page).then(s => s.project.comps![0].takes.map(t => t.offset));

test.describe('Take slip', () => {
  test('loop passes keep handles; Shift+drag slips one take, Ctrl+Shift every take, one undo each', async ({ app }) => {
    await loopTakes(app);
    const before = await offsets(app);
    expect(before.length).toBe(3);
    expect(before[0]).toBe(0); // the first pass has nothing before it
    expect(before[1]).toBeCloseTo((await engine(app)).project.bpm / 60, 2); // a second of lead-in
    const { regions } = (await engine(app)).project.comps![0];

    // Shift+drag take 2 half a beat left: its audio plays earlier, nothing else moves
    const a = await lane(app, 1, 10);
    await app.keyboard.down('Shift');
    await app.mouse.move(a.x, a.y);
    await app.mouse.down();
    await app.mouse.move(a.x - a.bw / 2, a.y, { steps: 8 });
    await app.mouse.up();
    await app.keyboard.up('Shift');
    await pollEngine(app, s => s.project.comps![0].takes[1].offset).toBeCloseTo(before[1] + 0.5, 2);
    expect((await offsets(app))[0]).toBe(before[0]);
    expect((await offsets(app))[2]).toBe(before[2]);
    expect((await engine(app)).project.comps![0].regions).toEqual(regions);
    await expect(app.getByText(/Take 2 · audio -\d+ ms/)).toBeVisible();
    await app.screenshot({ path: 'e2e/.results/take-slip.png' });

    // Ctrl+Shift+drag left: every take earlier by one shift
    const b = await lane(app, 2, 10);
    await app.keyboard.down(MOD);
    await app.keyboard.down('Shift');
    await app.mouse.move(b.x, b.y);
    await app.mouse.down();
    await app.mouse.move(b.x - b.bw / 4, b.y, { steps: 8 });
    await app.mouse.up();
    await app.keyboard.up('Shift');
    await app.keyboard.up(MOD);
    await expect(app.getByText(/Every take · audio -\d+ ms/)).toBeVisible();
    const all = await offsets(app);
    [before[0] + 0.25, before[1] + 0.75, before[2] + 0.25].forEach((o, i) => expect(all[i]).toBeCloseTo(o, 2));

    // The full comp can move later even though the first pass has no recorded lead-in.
    const c = await lane(app, 0, 10);
    await app.keyboard.down(MOD);
    await app.keyboard.down('Shift');
    await app.mouse.move(c.x, c.y);
    await app.mouse.down();
    await app.mouse.move(c.x + c.bw / 2, c.y, { steps: 8 });
    await app.mouse.up();
    await app.keyboard.up('Shift');
    await app.keyboard.up(MOD);
    await pollEngine(app, s => s.project.comps![0].takes[0].offset).toBeCloseTo(-0.25, 2);
    (await offsets(app)).forEach((offset, i) => expect(offset).toBeCloseTo(all[i] - 0.5, 2));

    for (let i = 0; i < 3; i++) await app.keyboard.press(`${MOD}+z`);
    await pollEngine(app, s => s.project.comps![0].takes.map(t => t.offset)).toEqual(before);
  });
});

test('a comp clip can pick a mixer insert and return to track routing', async ({ app }) => {
  await loopTakes(app);
  const { project } = await engine(app);
  const clip = project.clips.find(c => c.kind === 'comp')!;
  const track = project.tracks[clip.track];
  const insert = project.inserts.find(m => m.id !== 0 && m.id !== track.insert)!;
  const number = project.inserts.findIndex(m => m.id === insert.id);
  const grid = (await app.locator('.gridArea').boundingBox())!;
  const { x } = await lane(app, 0, 10);
  const open = async () => {
    await app.mouse.click(x, grid.y + 8, { button: 'right' });
    await app.getByRole('menuitem', { name: 'Mixer channel…' }).click();
  };
  await open();
  await app.getByRole('menuitem', { name: number + ' · ' + insert.name, exact: true }).click();
  const route = () => pollEngine(app, s => s.project.clips.find(c => c.id === clip.id)?.insert ?? null);
  await route().toBe(insert.id);
  await open();
  await app.getByRole('menuitem', { name: /like track/i }).click();
  await route().toBeNull();
  await app.keyboard.press(`${MOD}+z`);
  await route().toBe(insert.id);
  const after = (await engine(app)).project;
  expect(after.tracks[clip.track].insert).toBe(track.insert);
  expect(after.comps).toEqual(project.comps);
});
