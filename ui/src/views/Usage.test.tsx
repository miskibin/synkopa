import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { askUsage, closeUsageQuestion, launchBody, setUsage, shouldAskUsage, startUsage, usageChoice } from '../state/usage';
import { UsageQuestion, UsageSettings } from './Usage';

vi.mock('../state/updates', () => ({ upd: () => ({ current: '0.9.72' }) }));
const send = vi.fn(async (_url: string, _opts: RequestInit) => {});
const sent = () => send.mock.calls.map(([, opts]) => opts.body);
beforeEach(() => {
  localStorage.clear();
  closeUsageQuestion();
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.stubGlobal('fetch', send);
  send.mockClear();
  startUsage('0.9.72');
});
const btn = (name: string) => screen.getByRole('button', { name });
const YES = 'Yes, count me in', NO = 'No, thanks';
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.useRealTimers(); });

const open = () => { render(() => <UsageQuestion />); askUsage(); settle(); };
const dialog = () => document.querySelector('.usagedlg');

it('the question has to be answered: no close button, Esc and a press outside keep it, nothing is sent', () => {
  open();
  expect([...dialog()!.querySelectorAll('button')].map(b => b.textContent)).toEqual([YES, NO]);
  fireEvent.keyDown(document.body, { key: 'Escape' });
  fireEvent.keyDown(dialog()!, { key: 'Escape' });
  fireEvent.pointerDown(document.querySelector('.overlay')!);
  fireEvent.click(document.querySelector('.overlay')!);
  settle();
  expect(dialog()).not.toBeNull();
  // quitting instead of answering is no answer: nothing is sent and the next start asks
  startUsage('0.9.72');
  expect(usageChoice()).toBeNull();
  expect(sent()).toEqual([]);
  expect(shouldAskUsage()).toBe(true);
});

it('Yes sends exactly the message shown, once, and is never asked again; Settings withdraws it', () => {
  open();
  fireEvent.click(document.querySelector('summary')!);
  const shown = document.querySelector('.usage code')!.textContent;
  expect(sent()).toEqual([]);
  fireEvent.click(btn(YES));
  settle();
  expect(dialog()).toBeNull();
  expect(usageChoice()).toBe('on');
  startUsage('0.9.72');
  expect(sent()).toEqual([shown]);
  expect(JSON.parse(String(sent()[0]))).toEqual({ opened: true, os: 'Other', version: '0.9.72' });
  for (const [, opts] of send.mock.calls) expect(opts).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error' });
  cleanup();
  render(() => <UsageSettings />);
  settle();
  expect(document.querySelector('input')?.checked).toBe(true);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
  expect(shouldAskUsage()).toBe(false);
});

it('No lets the user in, sends nothing and is never asked again', () => {
  open();
  fireEvent.click(btn(NO));
  settle();
  expect(dialog()).toBeNull();
  expect(usageChoice()).toBe('off');
  startUsage('0.9.72');
  expect(sent()).toEqual([]);
  askUsage();
  settle();
  expect(dialog()).toBeNull();
});

it('profiles from older versions: an ignored offer is asked, an answer is kept', () => {
  localStorage.setItem('synkopa.usage.v2.offered', '1');
  expect(shouldAskUsage()).toBe(true);
  localStorage.setItem('synkopa.usage.v2', 'on');
  expect(shouldAskUsage()).toBe(false);
  // 0.9.71 could save Off on its own; 0.9.72 asked those profiles again
  localStorage.setItem('synkopa.usage.v2', 'off');
  expect(shouldAskUsage()).toBe(true);
  localStorage.setItem('synkopa.usage.v2.offered.0.9.72', '1');
  expect(shouldAskUsage()).toBe(false);
});

it('a choice that cannot be saved sends nothing and does not lock the user out', () => {
  open();
  const write = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('not available'); });
  try {
    fireEvent.click(btn(YES));
    settle();
    expect(dialog()).toBeNull();
    expect(usageChoice()).toBeNull();
    expect(sent()).toEqual([]);
  } finally { write.mockRestore(); }
});

it('a choice saved only in part leaves the consent as it was', () => {
  const set = Storage.prototype.setItem;
  let writes = 0;
  const write = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(function (this: Storage, k, v) {
    if (++writes > 1) throw new Error('full');
    set.call(this, k, v);
  });
  try { expect(setUsage(true, '0.9.72')).toBe(false); } finally { write.mockRestore(); }
  startUsage('0.9.72');
  expect(usageChoice()).toBeNull();
  expect(sent()).toEqual([]);
});

it('sends only once per UTC day across restarts and toggles', () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-01-31T23:59Z'));
  setUsage(true, '0.9.72');
  setUsage(false, '0.9.72');
  setUsage(true, '0.9.72');
  startUsage('0.9.72');
  expect(send).toHaveBeenCalledTimes(1);
  vi.setSystemTime(new Date('2026-02-01T00:01Z'));
  startUsage('0.9.72');
  startUsage('0.9.72');
  expect(sent()).toEqual([launchBody('0.9.72'), launchBody('0.9.72')]);
});

it('does not retry a failed request on restart that day', () => {
  send.mockRejectedValueOnce(new Error('offline'));
  setUsage(true, '0.9.72');
  startUsage('0.9.72');
  expect(send).toHaveBeenCalledTimes(1);
});

it.each([['Win32', 'Windows'], ['MacIntel', 'macOS'], ['Linux x86_64', 'Linux'], ['custom', 'Other']])(
  'reduces %s to a family and strips private build names', (platform, os) => {
    expect(JSON.parse(launchBody('0.9.72-local', platform))).toEqual({ opened: true, os, version: 'Other' });
  },
);
