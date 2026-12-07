import type { Page } from '@playwright/test';
import { engine, expect, pollEngine, test } from './fixtures';

/** Three loop passes over beats 8–12 on track 0: one comp clip with three takes. */
async function loopTakes(page: Page) {
  await page.evaluate(() => {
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
  });
  await pollEngine(page, s => s.project.clips.some(c => c.kind === 'comp')).toBe(true);
}

/** Page point at `beat` on track 0, `dy` px below the lane's top. */
async function at(page: Page, beat: number, dy: number) {
  const grid = (await page.locator('.gridArea').boundingBox())!;
  const bw: number = await page.evaluate(() => JSON.parse(localStorage.getItem('wave.layout') ?? '{}').bw ?? 22);
  return { x: grid.x + beat * bw, y: grid.y + dy };
}

test.describe('Comp clip in the sample editor', () => {
  test('a double-click on the name bar opens it on the take heard there; on the body it shows the takes', async ({ app }) => {
    await loopTakes(app);
    const s = await engine(app);
    const comp = s.project.comps![0], clip = s.project.clips.find(c => c.kind === 'comp')!;
    const heard = comp.regions.find(r => r.from <= 2 && r.to > 2)!.take;

    const head = await at(app, 10, 6);
    await app.mouse.dblclick(head.x, head.y);
    const win = app.locator('.smpwin');
    await expect(win.locator('.winhd .title')).toHaveText(comp.name);
    await expect(win.locator('[data-comp-takes] select')).toHaveValue(String(heard));
    await expect(win.locator('.winhd .cins')).toBeVisible();
    const trackId = s.project.tracks[0].id;
    expect(await app.evaluate(async (id: number) => {
      const st = (await import(/* @vite-ignore */ String('/src/state/ui.ts'))) as { U: { takesOpen: Record<number, boolean> } };
      return !!st.U.takesOpen[id];
    }, trackId)).toBe(false);
    await app.screenshot({ path: 'e2e/.results/comp-editor.png' });

    // the fade knob edits the comp clip
    await win.locator('[data-fades-row] .knob').first().dblclick();
    expect((await engine(app)).project.clips.find(c => c.id === clip.id)!.kind).toBe('comp');

    await win.locator('.closebtn').click();
    const body = await at(app, 10, 40);
    await app.mouse.dblclick(body.x, body.y);
    await expect(win).toHaveCount(0);
    expect(await app.evaluate(async (id: number) => {
      const st = (await import(/* @vite-ignore */ String('/src/state/ui.ts'))) as { U: { takesOpen: Record<number, boolean> } };
      return !!st.U.takesOpen[id];
    }, trackId)).toBe(true);
  });
});
