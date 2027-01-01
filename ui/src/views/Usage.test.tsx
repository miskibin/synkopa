import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { launchBody, setUsage, shouldAskUsage, startUsage, usageChoice } from '../state/usage';
import { UsageQuestion, UsageSettings } from './Usage';

vi.mock('../state/updates', () => ({ upd: () => ({ current: '0.9.72' }) }));
const send = vi.fn(async (_url: string, _opts: RequestInit) => {});
const sent = () => send.mock.calls.map(([, opts]) => opts.body);
beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.stubGlobal('fetch', send);
  send.mockClear();
  startUsage('0.9.72');
});
const btn = (name: string) => screen.getByRole('button', { name });
const YES = 'Yes, count me in', NO = 'No, thanks';
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.useRealTimers(); });

it('leaving the question open sends nothing; it is asked once more after an update, then never', () => {
  const ask = (from?: string) => { cleanup(); render(() => <UsageQuestion from={from} />); settle(); return !!document.querySelector('.usage'); };
  expect(ask()).toBe(true);
  // neither answer is chosen for the user
  for (const name of [YES, NO]) expect(btn(name).getAttribute('aria-pressed')).toBe('false');
  expect(ask()).toBe(false);
  expect(ask('0.9.72')).toBe(true);
  expect(ask('0.9.73')).toBe(false);
  startUsage('0.9.72');
  expect(usageChoice()).toBeNull();
  expect(sent()).toEqual([]);
});

it('Yes saves the consent and sends exactly the message shown, once', () => {
  render(() => <UsageQuestion />);
  settle();
  fireEvent.click(document.querySelector('summary')!);
  expect(sent()).toEqual([]);
  fireEvent.click(btn(YES));
  settle();
  expect(usageChoice()).toBe('on');
  expect(btn(YES).getAttribute('aria-pressed')).toBe('true');
  expect(screen.getByRole('status').textContent).toContain('Thank you');
  startUsage('0.9.72');
  expect(sent()).toEqual([document.querySelector('.usage code')!.textContent]);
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
  startUsage('0.9.72');
  expect(send).toHaveBeenCalledTimes(1);
});

it('No is final: nothing is sent and no later update asks again', () => {
  render(() => <UsageQuestion />);
  settle();
  fireEvent.click(btn(NO));
  settle();
  expect(usageChoice()).toBe('off');
  expect(screen.getByRole('status').textContent).toContain("won't ask again");
  startUsage('0.9.72');
  expect(sent()).toEqual([]);
  expect(shouldAskUsage()).toBe(false);
  expect(shouldAskUsage('0.9.72')).toBe(false);
});

it('the answer can be changed while the question is open, withdrawing the report', () => {
  render(() => <UsageQuestion />);
  settle();
  fireEvent.click(btn(YES));
  fireEvent.click(btn(NO));
  settle();
  expect(usageChoice()).toBe('off');
  expect(btn(YES).getAttribute('aria-pressed')).toBe('false');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
});

it('profiles from older versions: an ignored offer is asked again, an answer is kept', () => {
  localStorage.setItem('synkopa.usage.v2.offered', '1');
  expect(shouldAskUsage('0.9.72')).toBe(true);
  setUsage(true, '0.9.72');
  expect(shouldAskUsage('0.9.72')).toBe(false);
  setUsage(false, '0.9.72');
  expect(shouldAskUsage('0.9.72')).toBe(false);
  // 0.9.71 could save Off on its own; 0.9.72 already asked those profiles again
  expect(shouldAskUsage('0.9.71')).toBe(true);
  localStorage.setItem('synkopa.usage.v2.offered.0.9.72', '1');
  expect(shouldAskUsage('0.9.71')).toBe(false);
});

it('a failed storage write does not send anything or show a false answer', () => {
  render(() => <UsageQuestion />);
  settle();
  const write = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('not available'); });
  try {
    fireEvent.click(btn(YES));
    settle();
    expect(btn(YES).getAttribute('aria-pressed')).toBe('false');
    expect(document.querySelector('[role="status"]')?.textContent).toBe('Could not save your choice');
    expect(usageChoice()).toBeNull();
    expect(sent()).toEqual([]);
  } finally { write.mockRestore(); }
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

it('hides the question on web', () => {
  vi.unstubAllGlobals();
  render(() => <UsageQuestion />);
  expect(document.querySelector('.usage')).toBeNull();
});

it.each([['Win32', 'Windows'], ['MacIntel', 'macOS'], ['Linux x86_64', 'Linux'], ['custom', 'Other']])(
  'reduces %s to a family and strips private build names', (platform, os) => {
    expect(JSON.parse(launchBody('0.9.72-local', platform))).toEqual({ opened: true, os, version: 'Other' });
  },
);
