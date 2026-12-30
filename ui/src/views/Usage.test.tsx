import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { launchBody, setUsage, shouldOfferUsageInUpdate, startUsage, usageChoice } from '../state/usage';
import { Usage } from './Usage';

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
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.useRealTimers(); });

it('fresh install shows its true off state; dismissing is silent and suppresses future prompts', () => {
  render(() => <Usage />);
  settle();
  expect(document.querySelector('input')?.checked).toBe(false);
  expect(usageChoice()).toBeNull();
  cleanup();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
  startUsage('0.9.72');
  expect(sent()).toEqual([]);
});

it('checking the optional consent saves it immediately and counts once without another button', () => {
  render(() => <Usage />);
  settle();
  fireEvent.click(document.querySelector('summary')!);
  expect(sent()).toEqual([]);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('on');
  expect(document.querySelector('input')?.checked).toBe(true);
  startUsage('0.9.72');
  expect(sent()).toEqual([document.querySelector('.usage code')!.textContent]);
  expect(JSON.parse(String(sent()[0]))).toEqual({ opened: true, os: 'Other', version: '0.9.72' });
  for (const [, opts] of send.mock.calls) expect(opts).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error' });
  cleanup();
  render(() => <Usage settings />);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
  startUsage('0.9.72');
  expect(send).toHaveBeenCalledTimes(1);
});

it('hotfix re-offers the choice once to a legacy Off profile, without turning it on', () => {
  setUsage(false, '0.9.71');
  render(() => <Usage hotfix />);
  settle();
  expect(document.querySelector('input')?.checked).toBe(false);
  expect(usageChoice()).toBe('off');
  expect(sent()).toEqual([]);
  cleanup();
  render(() => <Usage hotfix />);
  expect(document.querySelector('.usage')).toBeNull();
  cleanup();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
  startUsage('0.9.72');
  expect(usageChoice()).toBe('off');
  expect(sent()).toEqual([]);
});

it('legacy Off can explicitly opt in from the hotfix and is not asked again', () => {
  setUsage(false, '0.9.71');
  render(() => <Usage hotfix />);
  settle();
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('on');
  startUsage('0.9.72');
  expect(sent()).toEqual([launchBody('0.9.72')]);
  cleanup();
  render(() => <Usage hotfix />);
  expect(document.querySelector('.usage')).toBeNull();
});

it('hotfix preserves active consent and the daily reservation made by the old version', () => {
  setUsage(true, '0.9.71');
  render(() => <Usage hotfix />);
  expect(document.querySelector('.usage')).toBeNull();
  startUsage('0.9.72');
  expect(usageChoice()).toBe('on');
  expect(sent()).toEqual([launchBody('0.9.71')]);
});

it('unchecking after opt-in withdraws it and the hotfix does not ask again', () => {
  setUsage(false, '0.9.71');
  render(() => <Usage hotfix />);
  settle();
  fireEvent.click(document.querySelector('input')!);
  settle();
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  cleanup();
  render(() => <Usage hotfix />);
  expect(document.querySelector('.usage')).toBeNull();
  startUsage('0.9.72');
  expect(send).toHaveBeenCalledTimes(1);
});

it("only the 0.9.72 automatic What's new can re-offer; manual reopen and later releases cannot", () => {
  expect(shouldOfferUsageInUpdate('0.9.72', '0.9.71')).toBe(true);
  expect(shouldOfferUsageInUpdate('0.9.72', '0.9.70')).toBe(true);
  expect(shouldOfferUsageInUpdate('0.9.72', null)).toBe(false);
  expect(shouldOfferUsageInUpdate('0.9.73', '0.9.72')).toBe(false);
  expect(shouldOfferUsageInUpdate('0.9.73', '0.9.71')).toBe(false);
});

it('a failed storage write does not send anything or show a false checked state', () => {
  render(() => <Usage />);
  settle();
  const write = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('not available'); });
  try {
    fireEvent.click(document.querySelector('input')!);
    settle();
    expect(document.querySelector('input')?.checked).toBe(false);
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

it('hides the offer on web', () => {
  vi.unstubAllGlobals();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
});

it.each([['Win32', 'Windows'], ['MacIntel', 'macOS'], ['Linux x86_64', 'Linux'], ['custom', 'Other']])(
  'reduces %s to a family and strips private build names', (platform, os) => {
    expect(JSON.parse(launchBody('0.9.72-local', platform))).toEqual({ opened: true, os, version: 'Other' });
  },
);
