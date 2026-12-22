// The unsaved mark must not move the transport: the menus' column (where the mark sits) sets
// where the Play button starts, so the mark keeps its room while the project is saved.
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render } from '@solidjs/testing-library';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let store: typeof import('../state/store');

beforeEach(async () => {
  const backend = await import('../api/backend');
  const mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  await syncEngine(mock, store, await import('../state/edit'));
}, 30000);

describe('Toolbar unsaved mark', () => {
  it('keeps its room (hidden) while saved, so the transport never shifts', async () => {
    const { Toolbar } = await import('./Toolbar');
    const { unmount } = render(() => <Toolbar />);
    store.setS('dirty', false);
    await settle();
    const mark = () => document.querySelector<HTMLElement>('.tbmenus .projName');
    const play = document.querySelector('.tbtransport');
    expect(mark()).toBeTruthy();
    expect(mark()!.classList.contains('clean')).toBe(true);
    expect(mark()!.title).toBe('');
    const saved = mark();

    store.setS('dirty', true);
    await settle();
    // the same element (no node added to the menus' column), now shown with the path on hover
    expect(mark()).toBe(saved);
    expect(mark()!.classList.contains('clean')).toBe(false);
    expect(mark()!.title).not.toBe('');
    expect(document.querySelector('.tbtransport')).toBe(play);

    store.setS('dirty', false);
    await settle();
    expect(mark()).toBe(saved);
    expect(mark()!.classList.contains('clean')).toBe(true);
    unmount();
  });
});
