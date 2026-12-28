import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { countUsage, setUsage, startUsage, usageChoice } from '../state/usage';
import { Usage } from './Usage';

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
  countUsage('audio');
  expect(sent()).toEqual([]);
});

it('requires confirmation, counts once and stops immediately on withdrawal', () => {
  render(() => <Usage />);
  settle();
  fireEvent.click(document.querySelector('summary')!);
  expect(sent()).toEqual([]);
  fireEvent.click(document.querySelector('button')!);
  settle();
  countUsage('save');
  countUsage('save');
  startUsage('0.9.70');
  expect(sent()).toEqual(['daily', 'v0.9.70', expect.stringMatching(/^os-/), 'monthly', 'join', 'save']);
  for (const [, opts] of send.mock.calls) expect(opts).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error' });
  cleanup();
  render(() => <Usage settings />);
  fireEvent.click(document.querySelector('input')!);
  settle();
  expect(usageChoice()).toBe('off');
  expect(send.mock.calls[0][1].signal?.aborted).toBe(true);
  countUsage('audio');
  expect(sent()).not.toContain('audio');
});

it('derives retention locally across UTC month boundaries without sending dates', () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-01-31T12:00Z'));
  setUsage(true);
  for (const day of [1, 7, 30]) {
    vi.setSystemTime(Date.parse('2026-01-31T12:00Z') + day * 86400000);
    startUsage('0.9.71');
    countUsage('audio');
    expect(sent().filter(x => x === 'day' + day)).toHaveLength(1);
  }
  expect(sent().filter(x => x === 'monthly')).toHaveLength(3);
  expect(sent().filter(x => x === 'join')).toHaveLength(1);
});

it('hides the offer on web and ignores unsupported release strings', () => {
  vi.unstubAllGlobals();
  render(() => <Usage />);
  expect(document.querySelector('.usage')).toBeNull();
  vi.stubGlobal('fetch', send);
  startUsage('private-build');
  setUsage(true);
  expect(sent()).toEqual([]);
});
