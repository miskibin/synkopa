import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { activityText, Journal } from './activity';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it('bounds events by count and age, ignoring invalid and small input delays', () => {
  const j = new Journal();
  vi.advanceTimersByTime(65_000);
  for (const t of [0, 1, 64_999, 65_001, Date.now()]) j.delayed(t);
  expect(j.events()).toEqual([]);
  for (let i = 0; i < 50; i++) j.note('Play song');
  j.delayed(64_700);
  expect(j.events()).toHaveLength(24);
  expect(j.events().at(-1)).toEqual([14, 0, 300]);
  vi.advanceTimersByTime(60_001);
  expect(j.events()).toEqual([]);
});

it('preserves pending snapshots and errors without storing command data', async () => {
  const j = new Journal();
  const report = () => activityText({ events: j.events(), state: [2, 0, 0, 0, 0], audio: null });
  const result = j.track('Play pattern', () => new Promise(resolve => setTimeout(() => resolve('private path'), 400)));
  const pending = report();
  vi.advanceTimersByTime(400);
  expect(await result).toBe('private path');
  await expect(j.track('Open plugin editor', async () => { throw Error('private error'); })).rejects.toThrow('private error');
  await j.track('Save project', async () => ({ cancelled: true }));
  expect(pending).toContain('Play pattern (pending)');
  expect(report()).toContain('Play pattern (400 ms)');
  expect(report()).toContain('Open plugin editor (failed)');
  expect(report()).toContain('Save project (cancelled)');
  expect(report()).not.toContain('private');
});

it('coalesces bursts, does no idle work, survives a write failure and cannot pile up behind a hung write', async () => {
  const j = new Journal();
  const save = vi.fn<() => Promise<void>>().mockRejectedValueOnce(Error('read-only')).mockResolvedValueOnce().mockReturnValue(new Promise(() => {}));
  j.checkpoint(save);
  await vi.advanceTimersByTimeAsync(100);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(save).toHaveBeenCalledTimes(1);
  for (let i = 0; i < 1000; i++) j.note('Stop');
  await vi.advanceTimersByTimeAsync(100);
  expect(save).toHaveBeenCalledTimes(2);
  j.note('Pause');
  await vi.advanceTimersByTimeAsync(4999);
  expect(save).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1);
  j.note('Record');
  await vi.advanceTimersByTimeAsync(60_000);
  expect(save).toHaveBeenCalledTimes(3);
  expect(vi.getTimerCount()).toBe(0);
});
