// @vitest-environment jsdom
// "Synkopa did not exit cleanly": the suspects of the last crash show as rows, Block asks the
// backend to keep a plugin out of future scans, a failed block surfaces its error, and dismissing
// closes the dialog without blocking anything.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { t } from '../lib/i18n';
import type { PluginCrashSuspect } from '../api/types';
import type { MockBackend } from '../api/mock';

const suspect = (over: Partial<PluginCrashSuspect> = {}): PluginCrashSuspect =>
  ({ format: 'vst3', cid: 'angry-cid', name: 'Angry synth', path: 'C:/Plugins/Angry.vst3', ...over });

let mock: MockBackend;
let view: typeof import('./PluginCrash');

const open = async (suspects: PluginCrashSuspect[]) => {
  vi.spyOn(mock, 'pluginCrashSuspects').mockResolvedValue(suspects);
  const r = render(() => view.PluginCrash());
  await vi.waitFor(() => { expect(document.querySelector('.misslist')).not.toBeNull(); }, { timeout: 5000, interval: 25 });
  return r;
};
const btnOf = (text: string) => [...document.querySelectorAll('button')].find(b => b.textContent === text)!;
const dlg = () => document.querySelector('.dialog');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  view = await import('./PluginCrash');
});

afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  await nextTask();
});

describe('Plugin crash suspects dialog', () => {
  it('with no suspects, nothing is shown', async () => {
    vi.spyOn(mock, 'pluginCrashSuspects').mockResolvedValue([]);
    render(() => view.PluginCrash());
    await nextTask(); settle();
    expect(dlg()).toBeNull();
  });

  it('a crashed plugin shows a row with its name, its format and its path', async () => {
    await open([suspect()]);
    const row = document.querySelector('.misslist li')!;
    expect(row.textContent).toContain('Angry synth');
    expect(row.textContent).toContain('VST3'); // the format tag, upper case
    expect(row.querySelector('.misspath')!.textContent).toBe('C:/Plugins/Angry.vst3');
    expect(btnOf(t('d.pcrash.block'))).toBeTruthy();
  });

  it('Block asks the backend to keep that plugin out of future scans, once', async () => {
    const block = vi.spyOn(mock, 'pluginBlock').mockResolvedValue();
    await open([suspect(), suspect({ cid: 'other-cid', name: 'Second suspect', path: 'C:/Plugins/Second.vst3' })]);
    fireEvent.click(btnOf(t('d.pcrash.block')));
    await vi.waitFor(() => { settle(); expect(document.body.textContent).toContain(t('d.pcrash.isBlocked')); }, { timeout: 5000, interval: 25 });
    expect(block).toHaveBeenCalledTimes(1);
    expect(block).toHaveBeenCalledWith('vst3', 'C:/Plugins/Angry.vst3');
    // only the blocked row says so; the other suspect still offers the button
    expect(document.querySelectorAll('.misslist li').length).toBe(2);
  });

  it('a failed block surfaces the error and leaves the row unblocked', async () => {
    vi.spyOn(mock, 'pluginBlock').mockRejectedValue(new Error('the plugin file is locked'));
    await open([suspect()]);
    fireEvent.click(btnOf(t('d.pcrash.block')));
    await vi.waitFor(() => { expect(document.querySelector('[role="alert"]')).toBeTruthy(); }, { timeout: 5000, interval: 25 });
    expect(document.querySelector('[role="alert"]')!.textContent).toContain('the plugin file is locked');
    expect(btnOf(t('d.pcrash.block'))).toBeTruthy();
    expect(btnOf(t('d.pcrash.isBlocked'))).toBeUndefined();
  });

  it('Dismiss closes the dialog without blocking anything', async () => {
    const block = vi.spyOn(mock, 'pluginBlock');
    await open([suspect()]);
    fireEvent.click(btnOf(t('d.pcrash.dismiss')));
    await settle();
    expect(dlg()).toBeNull();
    expect(block).not.toHaveBeenCalled();
  });
});

describe('a project that closed Synkopa while it was opening', () => {
  const SONG = 'C:/Music/Song.synkopa';
  const offer = async () => {
    vi.spyOn(mock, 'pluginCrashSuspects').mockResolvedValue([]);
    vi.spyOn(mock, 'openingCrash').mockResolvedValue(SONG);
    const dismiss = vi.spyOn(mock, 'openingCrashDismiss');
    const opened = vi.spyOn(mock, 'projectOpen').mockResolvedValue({ cancelled: true } as never);
    render(() => view.PluginCrash());
    await vi.waitFor(() => { expect(btnOf(t('d.ocrash.safe'))).toBeTruthy(); }, { timeout: 5000, interval: 25 });
    expect(dlg()!.textContent).toContain('Song');
    return { dismiss, opened };
  };

  it('Open without plugins opens it with every plugin held, and answers the offer', async () => {
    const { dismiss, opened } = await offer();
    fireEvent.click(btnOf(t('d.ocrash.safe')));
    await vi.waitFor(() => { expect(opened).toHaveBeenCalled(); }, { timeout: 5000, interval: 25 });
    expect(opened.mock.calls[0][0]).toBe(SONG);
    expect(opened.mock.calls[0][3]).toBe(true);
    expect(dismiss).toHaveBeenCalled();
    expect(dlg()).toBeNull();
  });

  it('Open with plugins opens it as usual; Not now opens nothing', async () => {
    const { opened } = await offer();
    fireEvent.click(btnOf(t('d.ocrash.normal')));
    await vi.waitFor(() => { expect(opened).toHaveBeenCalled(); }, { timeout: 5000, interval: 25 });
    expect(opened.mock.calls[0][3]).toBeFalsy();
    cleanup(); vi.restoreAllMocks();
    const again = await offer();
    fireEvent.click(btnOf(t('d.ocrash.later')));
    await settle();
    expect(again.opened).not.toHaveBeenCalled();
    expect(again.dismiss).toHaveBeenCalled();
    expect(dlg()).toBeNull();
  });

  it('choosing how to open it leaves the crash suspects on screen to be answered', async () => {
    vi.spyOn(mock, 'pluginCrashSuspects').mockResolvedValue([suspect()]);
    vi.spyOn(mock, 'openingCrash').mockResolvedValue(SONG);
    vi.spyOn(mock, 'projectOpen').mockResolvedValue({ cancelled: true } as never);
    render(() => view.PluginCrash());
    await vi.waitFor(() => { expect(btnOf(t('d.ocrash.safe'))).toBeTruthy(); }, { timeout: 5000, interval: 25 });
    fireEvent.click(btnOf(t('d.ocrash.safe')));
    await settle();
    expect(btnOf(t('d.ocrash.safe'))).toBeUndefined();
    expect(document.querySelector('.misslist li')!.textContent).toContain('Angry synth');
    expect(btnOf(t('d.pcrash.block'))).toBeTruthy();
  });
});
