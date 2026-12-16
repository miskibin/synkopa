// The undo history panel (Edit → Undo history, the toolbar's clock): three named edits land as
// rail rows newest first, a jump to a step moves the project in ONE command — exactly one state
// event, trailing the reply — the jumped-past steps become the redo tail, a forward jump replays
// it, and the panel's × hides it.
import type { Page } from '@playwright/test';
import { expect, pollEngine, test } from './fixtures';

/** One named edit on the first track's volume, through the mock's applyOps (the command the UI drives too). */
const editVol = (page: Page, vol: number, label: string) => page.evaluate(async ({ vol, label }) => {
  const m = (window as unknown as { __waveMock: {
    getState(): Promise<{ project: { tracks: Record<string, unknown>[] } }>;
    applyOps(ops: unknown[], opts?: { label?: string }): Promise<unknown>;
  } }).__waveMock;
  const s = await m.getState();
  await m.applyOps([{ op: 'putTrack', track: { ...s.project.tracks[0], vol } }], { label });
}, { vol, label });

test('open the history panel, jump back to a step in one command, then forward again', async ({ app }) => {
  await editVol(app, 0.31, 'Edit one');
  await editVol(app, 0.41, 'Edit two');
  await editVol(app, 0.51, 'Edit three');

  await app.getByRole('menuitem', { name: 'Edit', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Undo history' }).click();
  const pane = app.locator('[data-undo-history-pane]');
  await expect(pane).toBeVisible();
  const past = pane.locator('[data-hist-row="past"]');
  await expect(past).toHaveCount(3);
  await expect(past.first()).toHaveText(/Edit three/, { timeout: 10_000 });
  await expect(pane.locator('[data-hist-now]')).toBeVisible();

  // a row is named for the step it undoes: jumping to "Edit two" puts the project where it
  // stood after Edit one — the engine's undoLabel semantics, listed
  await app.evaluate(() => {
    const w = window as unknown as { __histEvents: number[]; __waveMock: { on(ev: string, cb: (p: { revision: number }) => void): Promise<unknown> } };
    w.__histEvents = [];
    void w.__waveMock.on('state', d => w.__histEvents.push(d.revision));
  });
  await past.filter({ hasText: 'Edit two' }).click();
  await pollEngine(app, s => s.project.tracks[0].vol).toBe(0.31);
  // state events trail the reply on a timer: poll the count, a one-time read can beat the timer
  await expect.poll(() => app.evaluate(() => (window as unknown as { __histEvents: number[] }).__histEvents.length)).toBe(1);
  await expect(pane.locator('[data-hist-row="fut"]')).toHaveCount(2, { timeout: 10_000 });
  await expect(past).toHaveCount(1);

  // forward again: the nearest redo row is the state after Edit two
  await pane.locator('[data-hist-row="fut"]').first().click();
  await pollEngine(app, s => s.project.tracks[0].vol).toBe(0.41);
  await expect(pane.locator('[data-hist-row="fut"]')).toHaveCount(1);

  // the panel's × hides it; the history itself stays
  await app.getByRole('button', { name: 'Hide', exact: true }).click();
  await expect(pane).toBeHidden();
});
