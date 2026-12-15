import { expect, it, vi } from 'vitest';
import { pointerAudition } from './pointerAudition';

it('does not deliver a quick release before a delayed note-on', async () => {
  let ack!: () => void;
  const started = new Promise<void>(resolve => { ack = resolve; });
  const send = vi.fn().mockReturnValueOnce(started).mockResolvedValue(undefined);
  const play = pointerAudition(send, vi.fn());
  play({ ch: 5, key: 60, vel: 0.8 });
  play(null);
  play(null);
  await Promise.resolve();
  expect(send.mock.calls).toEqual([[{ ch: 5, key: 60, vel: 0.8, on: true }]]);
  ack();
  await vi.waitFor(() => expect(send.mock.calls).toEqual([
    [{ ch: 5, key: 60, vel: 0.8, on: true }],
    [{ ch: 5, key: 60, vel: 0, on: false }],
  ]));
});

it('releases the original channel and keeps sending after a failed note-on', async () => {
  const err = new Error('note-on failed');
  const send = vi.fn().mockRejectedValueOnce(err).mockResolvedValue(undefined);
  const report = vi.fn();
  const play = pointerAudition(send, report);
  play({ ch: 5, key: 60, vel: 1 });
  play({ ch: 6, key: 65, vel: 1 });
  await vi.waitFor(() => expect(send).toHaveBeenCalledTimes(3));
  play(null);
  await vi.waitFor(() => expect(send.mock.calls.map(([n]) => [n.ch, n.key, n.on])).toEqual([
    [5, 60, true], [5, 60, false], [6, 65, true], [6, 65, false],
  ]));
  expect(report).toHaveBeenCalledExactlyOnceWith(err);
});

it('does not replay superseded keys when the browser bridge is slow', async () => {
  let ack!: () => void;
  const started = new Promise<void>(resolve => { ack = resolve; });
  const send = vi.fn().mockReturnValueOnce(started).mockResolvedValue(undefined);
  const play = pointerAudition(send, vi.fn());
  const pending = play({ ch: 5, key: 60, vel: 1 });
  for (let key = 61; key < 90; key++) void play({ ch: 5, key, vel: 1 });
  void play(null);
  ack();
  await pending;
  expect(send.mock.calls.map(([n]) => [n.key, n.on])).toEqual([[60, true], [60, false]]);
});
