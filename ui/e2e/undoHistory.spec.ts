// The undo history browser (Edit menu): three named edits land as rows, a jump to a step
// moves the project in ONE command — exactly one state event, trailing the reply — the
// jumped-past steps become the redo tail, a forward jump replays it, Esc closes.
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

test('open the history, jump back to a step in one command, then forward again', async ({ app }) => {
  await editVol(app, 0.31, 'Edit one');
  await editVol(app, 0.41, 'Edit two');
  await editVol(app, 0.51, 'Edit three');

  await app.getByRole('menuitem', { name: 'Edit', exact: true }).click();
  await app.getByRole('menuitem', { name: 'Undo history…' }).click();
  const dlg = app.getByRole('dialog', { name: 'Undo history' });
  await expect(dlg).toBeVisible();
  const undoRows = dlg.locator('[data-hist-row="undo"]');
  await expect(undoRows).toHaveCount(3);
  await expect(undoRows.filter({ hasText: 'Edit one' })).toHaveCount(1);
  await expect(dlg.locator('[data-hist-now]')).toBeVisible();

  // a row is named for the step it undoes: jumping to "Edit two" puts the project where it
  // stood after Edit one — the engine's undoLabel semantics, listed
  await app.evaluate(() => {
    const w = window as unknown as { __histEvents: number[]; __waveMock: { on(ev: string, cb: (p: { revision: number }) => void): Promise<unknown> } };
    w.__histEvents = [];
    void w.__waveMock.on('state', d => w.__histEvents.push(d.revision));
  });
  await undoRows.filter({ hasText: 'Edit two' }).click();
  await pollEngine(app, s => s.project.tracks[0].vol).toBe(0.31);
  // state events trail the reply — the poll above waited for them — so the tail has landed
  expect(await app.evaluate(() => (window as unknown as { __histEvents: number[] }).__histEvents.length)).toBe(1);
  await expect(dlg.locator('[data-hist-row="redo"]')).toHaveCount(2);
  await expect(undoRows).toHaveCount(0);
  await expect(dlg.locator('[data-hist-now]')).toBeVisible();

  // forward again: the nearest redo row is the state after Edit two
  await dlg.locator('[data-hist-row="redo"]').first().click();
  await pollEngine(app, s => s.project.tracks[0].vol).toBe(0.41);
  await expect(dlg.locator('[data-hist-row="redo"]')).toHaveCount(1);

  await app.keyboard.press('Escape');
  await expect(dlg).toBeHidden();
});
