// @vitest-environment jsdom
// The update dialog and its chip: a check that finds nothing says so, a found release opens the
// dialog with version and notes, a failed download or install shows the error and offers Retry,
// and a finished download becomes "Restart to update". The controller is a per-process singleton,
// so the cases run in journey order and share its phase.
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { t } from '../lib/i18n';
import { MOCK_NEXT, MOCK_START } from '../api/mockUpdates';
import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let upd: typeof import('../state/updates');
let view: typeof import('./Updates');

/** Waits until a macrotask passed and the awaited controller work landed (bounded). */
const tick = async (probe?: () => void) =>
  await vi.waitFor(async () => { await nextTask(); settle(); if (probe) probe(); }, { timeout: 5000, interval: 25 });

beforeEach(async () => {
  localStorage.clear();
  localStorage.setItem('wave.mock.noauto', '1'); // the journey is clicked through, not auto-downloaded
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  upd = await import('../state/updates');
  view = await import('./Updates');
  await upd.initUpdates(); // idempotent: one controller per process, its phase carries over
  const r = render(() => <><view.Updates /><view.UpdateChip /><view.UpdatesSettings OnOff={() => null} /></>);
  void r;
  await settle();
});

afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  await nextTask();
});

const dlg = () => document.querySelector('.upddlg');
const downloadBtn = () => [...dlg()!.querySelectorAll('button')].find(b => b.textContent === t('d.upd.btn.download') || b.textContent === t('d.upd.btn.retry'))!;
const restartBtn = () => [...dlg()!.querySelectorAll('button')].find(b => b.textContent === t('d.upd.btn.restart'))!;

describe('the update dialog', () => {
  it('a check that finds nothing marks the app up to date and shows no chip', async () => {
    localStorage.setItem('wave.mock.version', MOCK_NEXT); // the mock "finds" only a version above this
    await upd.checkUpdates(true);
    await tick();
    expect(upd.upd().phase).toBe('idle');
    expect(screen.getByText(t('d.upd.uptodate'))).toBeTruthy();
    expect(document.querySelector('.updsw')).toBeNull();
  });

  it('a failed check surfaces the error in the Settings row', async () => {
    vi.spyOn(mock, 'updateCheck').mockRejectedValue(new Error('github is down'));
    await upd.checkUpdates(true);
    await tick(() => { expect(upd.upd().error).toBe('github is down'); });
    const err = screen.getByText(t('d.upd.err', { err: 'github is down' }));
    expect(err.getAttribute('role')).toBe('alert');
  });

  it('a found release opens the dialog with the new version and its notes', async () => {
    await upd.checkUpdates(true);
    await tick(() => { expect(upd.upd().phase).toBe('available'); });
    expect(dlg()!.textContent).toContain(t('d.upd.versions', { v: MOCK_NEXT, cur: MOCK_START }));
    expect(dlg()!.textContent).toContain("What's new after every update");
    expect(dlg()!.textContent).toContain('2026-11-10');
  });

  const toAvailable = async () => {
    await upd.checkUpdates(true);
    await tick(() => { expect(upd.upd().phase).toBe('available'); });
  };

  it('a failed download shows the error and the button becomes Retry', async () => {
    await toAvailable();
    vi.spyOn(mock, 'updateDownload').mockRejectedValue(new Error('network gone'));
    fireEvent.click(downloadBtn());
    await tick(() => { expect(upd.upd().error).toBe('network gone'); });
    const err = dlg()!.querySelector('[role="alert"]')!;
    expect(err.textContent).toContain('network gone');
    expect(downloadBtn().textContent).toBe(t('d.upd.btn.retry'));
  });

  it('a finished download offers Restart to update', async () => {
    await toAvailable();
    vi.spyOn(mock, 'updateDownload').mockResolvedValue(undefined);
    fireEvent.click(downloadBtn());
    await tick(() => { expect(upd.upd().phase).toBe('ready'); });
    expect(dlg()!.textContent).toContain(t('d.upd.ready.body'));
    expect(restartBtn().textContent).toBe(t('d.upd.btn.restart'));
    expect(document.querySelector('.updsw')!.getAttribute('aria-label')).toBe(t('d.upd.chip.ready'));
  });

  it('a failed install returns to ready with the error, the old version still running', async () => {
    // reach 'ready' on its own; a check refuses from 'ready' (the controller's only way forward
    // from there is the restart), so the download leg is skipped when one already completed
    if (upd.upd().phase !== 'ready') {
      await toAvailable();
      vi.spyOn(mock, 'updateDownload').mockResolvedValue(undefined);
      fireEvent.click(downloadBtn());
      await tick(() => { expect(upd.upd().phase).toBe('ready'); });
    }
    vi.spyOn(mock, 'updateInstall').mockRejectedValue(new Error('restart failed'));
    fireEvent.click(restartBtn());
    await tick(() => { expect(upd.upd().error).toBe('restart failed'); });
    expect(upd.upd().phase).toBe('ready');
    expect(dlg()!.querySelector('[role="alert"]')!.textContent).toContain('restart failed');
  });
});
