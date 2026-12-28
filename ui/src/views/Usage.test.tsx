import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { launchBody, setUsage, startUsage, usageChoice } from '../state/usage';
import { Usage } from './Usage';

vi.mock('../state/updates', () => ({ upd: () => ({ current: '0.9.70' }) }));
const send = vi.fn(async (_url: string, _opts: RequestInit) => {});
const sent = () => send.mock.calls.map(([, opts]) => opts.body);
beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.stubGlobal('fetch', send);
  send.mockClear();
  startUsage('0.9.70');
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.useRealTimers(); });

it('leaving the preselected offer is silent and suppresses future prompts', () => {
  render(() => <Usage />);
  settle();
  expect(document.querySelector('input')?.checked).toBe(true);
  expect(usageChoice()).toBe('off');
  cleanup();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
  startUsage('0.9.70');
  expect(sent()).toEqual([]);
});

it('requires confirmation, counts once and stops immediately on withdrawal', () => {
  render(() => <Usage />);
  settle();
  fireEvent.click(document.querySelector('summary')!);
  expect(sent()).toEqual([]);
  fireEvent.click(document.querySelector('button')!);
  settle();
  startUsage('0.9.70');
  expect(sent()).toEqual([document.querySelector('.usage code')!.textContent]);
  expect(JSON.parse(String(sent()[0]))).toEqual({ opened: true, os: 'Other', version: '0.9.70' });
  for (const [, opts] of send.mock.calls) expect(opts).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error' });
  cleanup();
  render(() => <Usage settings />);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
  startUsage('0.9.70');
  expect(send).toHaveBeenCalledTimes(1);
});

it('sends only once per UTC day across restarts and toggles', () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-01-31T23:59Z'));
  setUsage(true, '0.9.70');
  setUsage(false, '0.9.70');
  setUsage(true, '0.9.70');
  startUsage('0.9.70');
  expect(send).toHaveBeenCalledTimes(1);
  vi.setSystemTime(new Date('2026-02-01T00:01Z'));
  startUsage('0.9.70');
  startUsage('0.9.70');
  expect(sent()).toEqual([launchBody('0.9.70'), launchBody('0.9.70')]);
});

it('does not retry a failed request on restart that day', () => {
  send.mockRejectedValueOnce(new Error('offline'));
  setUsage(true, '0.9.70');
  startUsage('0.9.70');
  expect(send).toHaveBeenCalledTimes(1);
});

it('hides the offer on web', () => {
  vi.unstubAllGlobals();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
});

it.each([['Win32', 'Windows'], ['MacIntel', 'macOS'], ['Linux x86_64', 'Linux'], ['custom', 'Other']])(
  'reduces %s to a family and strips private build names', (platform, os) => {
    expect(JSON.parse(launchBody('0.9.70-local', platform))).toEqual({ opened: true, os, version: 'Other' });
  },
);
