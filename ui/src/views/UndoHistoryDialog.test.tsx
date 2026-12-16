// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library';
import { UndoHistoryDialog } from './UndoHistoryDialog';
import { getBackend } from '../api/backend';
import type { MockBackend } from '../api/mock';
import { replaceState, S } from '../state/store';
import { setU } from '../state/ui';
import * as edit from '../state/edit';

afterEach(() => {
  setU('undoHistoryOpen', false);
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

describe('UndoHistoryDialog', () => {
  it('lists the past oldest first, the Now divider, and the dimmed redo tail', async () => {
    const mock = await boot();
    await setVol(mock, 0.3, 'Set 1')
    await setVol(mock, 0.4, 'Set 2')
    await mock.undo();
    replaceState(await mock.getState());
    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);

    await waitFor(() => expect(view.container.querySelector('[data-undo-history-dialog]')).toBeTruthy());
    const undoRows = view.container.querySelectorAll('[data-hist-row="undo"]');
    expect(undoRows.length).toBe(1);
    expect(undoRows[0].textContent).toContain('Set 1');
    expect(view.container.querySelector('[data-hist-now]')?.textContent).toContain('Now');
    expect(view.container.querySelectorAll('[data-hist-row="redo"]').length).toBe(1);
    const tail = view.container.querySelector('[data-hist-row="redo"]')!;
    expect(tail.className).toContain('future');
    expect(tail.textContent).toContain('Set 2');
  });

  it('an empty history shows the truthful empty state', async () => {
    await boot(); // a fresh project: no edits yet
    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-dialog]')).toBeTruthy());
    expect(view.container.querySelector('[data-hist-empty]')).toBeTruthy();
    expect(view.container.querySelectorAll('[data-hist-row]').length).toBe(0);
  });

  it('a click jumps in one operation (one state event) and the list follows the new position', async () => {
    const mock = await boot();
    const start = S.project.tracks[0].vol;
    await setVol(mock, 0.3, 'Set 1')
    await setVol(mock, 0.4, 'Set 2')
    replaceState(await mock.getState());
    const seen: number[] = [];
    await mock.on('state', dto => seen.push((dto as { revision: number }).revision));

    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-dialog]')).toBeTruthy());

    await new Promise(r => setTimeout(r, 0)); // drain the setup edits' trailing emissions
    const first = view.container.querySelectorAll('[data-hist-row="undo"]')[0] as HTMLButtonElement;
    expect(first.getAttribute('title')).toContain('Jump back');
    seen.length = 0;
    fireEvent.click(first);

    // the reply moves the store; the trailing engine event arrives on a timer — poll, don't sleep
    await waitFor(() => expect(S.project.tracks[0].vol).toBe(start));
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row="undo"]').length).toBe(0));
    expect(view.container.querySelectorAll('[data-hist-row="redo"]').length).toBe(2);
    await new Promise(r => setTimeout(r, 0));
    expect(seen.length).toBe(1);
  });

  it('a step without a name reads as unnamed', async () => {
    const mock = await boot();
    await setVol(mock, 0.3); // no label
    replaceState(await mock.getState());
    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);
    await waitFor(() => expect(view.container.querySelector('[data-undo-history-dialog]')).toBeTruthy());
    expect(view.container.querySelector('[data-hist-row="undo"]')?.textContent).toContain('(unnamed step)');
  });

  it('lists hundreds of steps in one pass (agent-scale history)', async () => {
    const mock = await boot();
    // a script/agent session leaves long histories: fake the (labels-only) read at scale,
    // because what is under test here is the render, not the engine
    const many = {
      undo: Array.from({ length: 380 }, (_, i) => ({ index: i, label: `Step ${i + 1}` })),
      redo: [{ index: 381, label: 'Step 381' }],
    };
    vi.spyOn(mock, 'undoHistory').mockResolvedValue(many);
    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);
    await waitFor(() => expect(view.container.querySelectorAll('[data-hist-row]').length).toBe(381));
    const rows = view.container.querySelectorAll('[data-hist-row]');
    expect(rows[0].textContent).toContain('Step 1'); // oldest first
    expect(rows[379].textContent).toContain('Step 380'); // the whole past renders, no cap
    expect(view.container.querySelector('[data-hist-row="redo"]')?.textContent).toContain('Step 381');
    expect(view.container.querySelector('[data-hist-now]')).toBeTruthy();
  });

  it('a failed read shows the error instead of a stale or empty list', async () => {
    const mock = await boot();
    await setVol(mock, 0.3)
    replaceState(await mock.getState());
    vi.spyOn(mock, 'undoHistory').mockRejectedValueOnce(new Error('boom'));
    const view = render(() => <UndoHistoryDialog />);
    setU('undoHistoryOpen', true);
    await waitFor(() => expect(view.container.querySelector('[role="alert"]')?.textContent).toContain('boom'));
    expect(view.container.querySelector('[data-hist-empty]')).toBeNull();
  });
});
