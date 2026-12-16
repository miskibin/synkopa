// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library';
import { HistoryDockPane } from './HistoryPane';
import { getBackend } from '../api/backend';
import type { MockBackend } from '../api/mock';
import { replaceState, S } from '../state/store';
import { setU } from '../state/ui';
import * as edit from '../state/edit';

afterEach(() => {
  // the mock backend is a singleton across tests: a test's mockResolvedValue must not
  // become the next test's listing
  vi.restoreAllMocks();
  setU('historyOpen', false);
  cleanup();
});

async function boot() {
  const mock = (await getBackend()) as MockBackend;
  await mock.on('state', edit.onStateEvent);
  await mock.projectNew();
  replaceState(await mock.getState());
  return mock;
}

const setVol = (mock: MockBackend, vol: number, label?: string) =>
  mock.getState().then(({ project }) => mock.applyOps([{ op: 'putTrack', track: { ...project.tracks[0], vol } }], { label }));

describe('HistoryDockPane', () => {
  it('rails the steps newest first, the NOW between the past and the redo tail', async () => {
    const mock = await boot();
    await setVol(mock, 0.3, 'Set 1');
    await setVol(mock, 0.4, 'Set 2');
    await mock.undo();
    replaceState(await mock.getState());
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);

    await waitFor(() => expect(view.container.querySelector('[data-undo-history-pane]')).toBeTruthy());
    const past = view.container.querySelectorAll('[data-hist-row="past"]');
    expect(past.length).toBe(1); // the undo side holds what Ctrl+Z can still take back
    expect(past[0].textContent).toContain('Set 1');
    expect(view.container.querySelector('[data-hist-now]')?.textContent).toContain('Now');
    const tail = view.container.querySelector('[data-hist-row="fut"]')!;
    expect(tail.textContent).toContain('Set 2'); // the undone step is the redo tail
    expect(tail.getAttribute('title')).toContain('forward'); // a future row explains what a click will do
  });

  it('reads as one line through time: farthest redo on top, NOW, then the past newest to oldest', async () => {
    const mock = await boot();
    for (const [v, l] of [[0.1, 'A'], [0.2, 'B'], [0.3, 'C'], [0.4, 'D'], [0.5, 'E']] as const) await setVol(mock, v, l);
    await mock.undo();
    await mock.undo(); // past A B C, NOW, redo D (next) then E
    replaceState(await mock.getState());
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row]').length).toBe(5));
    const order = [...view.container.querySelectorAll('[data-hist-list] > *')]
      .map(el => el.hasAttribute('data-hist-now') ? 'NOW' : el.querySelector('.hist-name')!.textContent);
    expect(order).toEqual(['E', 'D', 'NOW', 'C', 'B', 'A']);
  });

  it('an empty history shows the truthful empty state', async () => {
    await boot(); // a fresh project: no edits yet
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-pane]')).toBeTruthy());
    expect(view.container.querySelector('[data-hist-empty]')).toBeTruthy();
    expect(view.container.querySelectorAll('[data-hist-row]').length).toBe(0);
  });

  it('a click jumps in one operation (one state event) and the rail follows the new position', async () => {
    const mock = await boot();
    const start = S.project.tracks[0].vol;
    await setVol(mock, 0.3, 'Set 1');
    await setVol(mock, 0.4, 'Set 2');
    replaceState(await mock.getState());
    const seen: number[] = [];
    await mock.on('state', dto => seen.push((dto as { revision: number }).revision));

    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-pane]')).toBeTruthy());
    await new Promise(r => setTimeout(r, 0)); // drain the setup edits' trailing emissions

    const rows = view.container.querySelectorAll('[data-hist-row="past"]');
    expect(rows.length).toBe(2);
    expect(rows[0].textContent).toContain('Set 2'); // newest first
    seen.length = 0;
    fireEvent.click(rows[1]); // the oldest: jumps to the state before the first edit

    // the reply moves the store; the trailing engine event arrives on a timer — poll, don't sleep
    await waitFor(() => expect(S.project.tracks[0].vol).toBe(start)); // the target is the state before the first edit
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row="fut"]').length).toBe(2)); // the skipped steps are the redo tail now
    await new Promise(r => setTimeout(r, 0));
    expect(seen.length).toBe(1); // exactly one state event for the jump
  });

  it('a step without a name reads as unnamed', async () => {
    const mock = await boot();
    await setVol(mock, 0.3); // no label
    replaceState(await mock.getState());
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-pane]')).toBeTruthy());
    expect(view.container.querySelector('[data-hist-row="past"]')?.textContent).toContain('(unnamed step)');
  });

  it('lists hundreds of steps in one pass (agent-scale history)', async () => {
    const mock = await boot();
    const many = {
      undo: Array.from({ length: 380 }, (_, i) => ({ index: i, id: i + 1, label: `Step ${i + 1}` })),
      redo: [{ index: 381, id: 381, label: 'Step 381' }],
    };
    vi.spyOn(mock, 'undoHistory').mockResolvedValue(many);
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row]').length).toBe(381));
    const past = view.container.querySelectorAll('[data-hist-row="past"]');
    expect(past[0].textContent).toContain('Step 380'); // newest first
    expect(view.container.querySelector('[data-hist-row="fut"]')?.textContent).toContain('Step 381');
    expect(view.container.querySelector('[data-hist-now]')).toBeTruthy();
  });

  it('a jump the engine refuses (a stale row) re-reads the listing so the rail shows the truth', async () => {
    const mock = await boot();
    await setVol(mock, 0.3, 'Set 1');
    await setVol(mock, 0.4, 'Set 2');
    replaceState(await mock.getState());
    const reads = vi.spyOn(mock, 'undoHistory');
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-pane]')).toBeTruthy());
    const before = reads.mock.calls.length;
    vi.spyOn(mock, 'timeTravelTo').mockRejectedValueOnce(new Error('the history moved since it was listed; refresh the undo history'));
    fireEvent.click(view.container.querySelectorAll('[data-hist-row="past"]')[0]);
    await waitFor(() => expect(reads.mock.calls.length).toBe(before + 1)); // the refused jump refreshed the rail
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row="past"]').length).toBe(2)); // the re-read landed
  });

  it('a failed read shows the error instead of a stale or empty rail', async () => {
    const mock = await boot();
    await setVol(mock, 0.3, 'Set 1');
    replaceState(await mock.getState());
    vi.spyOn(mock, 'undoHistory').mockRejectedValueOnce(new Error('boom'));
    const view = render(() => <HistoryDockPane />);
    setU('historyOpen', true);
    await waitFor(() => expect(view.container.querySelector('[role="alert"]')?.textContent).toContain('boom'));
    expect(view.container.querySelector('[data-hist-empty]')).toBeNull();
  });
});
