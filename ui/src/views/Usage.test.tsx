import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { setUsage, startUsage, usageChoice } from '../state/usage';
import { Usage } from './Usage';

const send = vi.fn(async (_url: string, _opts: RequestInit) => {});
const sent = () => send.mock.calls.map(([, opts]) => opts.body);
beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.stubGlobal('fetch', send);
  send.mockClear();
  startUsage();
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
  startUsage();
  expect(sent()).toEqual([]);
});

it('requires confirmation, counts once and stops immediately on withdrawal', () => {
  render(() => <Usage />);
  settle();
  fireEvent.click(document.querySelector('summary')!);
  expect(sent()).toEqual([]);
  fireEvent.click(document.querySelector('button')!);
  settle();
  startUsage();
  expect(sent()).toEqual(['{"opened":true}']);
  for (const [, opts] of send.mock.calls) expect(opts).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error' });
  cleanup();
  render(() => <Usage settings />);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
  startUsage();
  expect(send).toHaveBeenCalledTimes(1);
});

it('sends only once per UTC day across restarts and toggles', () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-01-31T23:59Z'));
  setUsage(true);
  setUsage(false);
  setUsage(true);
  startUsage();
  expect(send).toHaveBeenCalledTimes(1);
  vi.setSystemTime(new Date('2026-02-01T00:01Z'));
  startUsage();
  startUsage();
  expect(sent()).toEqual(['{"opened":true}', '{"opened":true}']);
});

it('does not retry a failed request on restart that day', () => {
  send.mockRejectedValueOnce(new Error('offline'));
  setUsage(true);
  startUsage();
  expect(send).toHaveBeenCalledTimes(1);
});

it('hides the offer on web', () => {
  vi.unstubAllGlobals();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
});
