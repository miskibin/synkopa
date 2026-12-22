// The desktop app's `state` event is a patch on the message before it; the pipe rebuilds the
// whole state. The fixture is written by app/src/state_pipe.rs from the same run of states.
import { describe, expect, it, vi } from 'vitest';
import fixture from './__fixtures__/statePipe.json';
import { StatePipe } from './statePipe';
import type { StateDto } from './types';

const { steps, last } = fixture as { steps: { message: string; state: unknown }[]; last: string };

describe('state pipe', () => {
  it('rebuilds every state of the app\'s run, from the first message on', () => {
    const last = vi.fn(async () => null), pipe = new StatePipe(last), got: unknown[] = [];
    pipe.subscribe(s => got.push(s));
    for (const s of steps) pipe.receive(s.message);
    expect(got).toEqual(steps.map(s => s.state));
    expect(last).not.toHaveBeenCalled(); // a chain it holds never asks for the whole state
  });

  it('patches carry only what changed: a moved clip, not the whole song', () => {
    const second = JSON.parse(steps[1].message) as { fields: Record<string, unknown> };
    expect(Object.keys(second.fields)).toEqual(['clips']);
    expect(second.fields.clips).toEqual({ ids: [1, 2], put: [{ id: 2, start: 8.0 }] });
  });

  it('every listener gets its own objects, so one that mutates its state cannot change the next', () => {
    const pipe = new StatePipe(async () => null), got: StateDto[] = [];
    pipe.subscribe(s => { got.push(s); (s.project as unknown as { bpm: number }).bpm = -1; });
    pipe.subscribe(s => got.push(s));
    pipe.receive(steps[0].message);
    pipe.receive(steps[1].message);
    expect((got[1].project as unknown as { bpm: number }).bpm).toBe(120);
    expect(got.at(-1)).toEqual(steps[1].state);
  });

  it('a window that opens late catches up on the last message whole, then follows the patches', async () => {
    const lastWhole = vi.fn(async () => wholeAt(2));
    const pipe = new StatePipe(lastWhole), got: unknown[] = [];
    pipe.subscribe(s => got.push(s));
    // it hears message 4 first (a patch on 3, which it never had) and message 5 while catching up
    pipe.receive(steps[3].message);
    pipe.receive(steps[4].message);
    await vi.waitFor(() => expect(got.length).toBeGreaterThan(0));
    expect(lastWhole).toHaveBeenCalledTimes(1);
    expect(got.at(-1)).toEqual(steps[4].state);
  });

  it('the app\'s last message whole is the state the chain reached', async () => {
    const pipe = new StatePipe(async () => last), got: unknown[] = [];
    pipe.subscribe(s => got.push(s));
    pipe.receive(steps[4].message); // a patch, nothing held: catch up
    await vi.waitFor(() => expect(got).toEqual([steps[4].state]));
  });

  it('an undo\'s reply waits for the state its revision names', async () => {
    const pipe = new StatePipe(async () => null);
    pipe.receive(steps[0].message);
    await expect(pipe.stateAt(1)).resolves.toEqual(steps[0].state);
    const later = pipe.stateAt(2);
    pipe.receive(steps[1].message);
    await expect(later).resolves.toEqual(steps[1].state);
  });

  it('a window whose first catch-up request fails asks again and still catches up', async () => {
    let calls = 0;
    const pipe = new StatePipe(async () => { if (calls++ === 0) throw new Error('ipc'); return last; }), got: unknown[] = [];
    vi.spyOn(console, 'error').mockImplementation(() => {});
    pipe.subscribe(s => got.push(s));
    pipe.receive(steps[steps.length - 1].message); // a patch on a message it never had
    await vi.waitFor(() => expect(got.length).toBe(1));
    expect(calls).toBe(2);
    expect(got[0]).toEqual(steps[steps.length - 1].state);
  });
});

/** Message `i` of the run as the app's `state_last` would give it: whole. */
function wholeAt(i: number): string {
  const s = steps[i].state as { project: unknown } & Record<string, unknown>;
  const { project, ...meta } = s;
  return JSON.stringify({ seq: i + 1, base: null, meta, project });
}
