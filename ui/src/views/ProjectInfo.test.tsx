// File ▸ Project info: the fields start from the project's info, Save sends one `setProjectMeta`
// op with the engine's trimming (trimmed, blanks → absent), an unchanged dialog sends nothing,
// Enter saves, and the inputs clamp to MAX_META_LEN. Each test starts from a fresh empty project
// (the mock backend and the store are file-level singletons).
import { fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { MockBackend } from '../api/mock';
import { closeProjectInfo, openProjectInfo } from './ProjectInfo';

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
const { settle } = await import('../test/settle');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  await mock.projectNew(false);
  const { syncEngine } = await import('../test/engine');
  edit = await import('../state/edit');
  await syncEngine(mock, store, edit);
  const { ProjectInfo } = await import('./ProjectInfo');
  render(() => <ProjectInfo />);
  settle();
});
afterEach(() => { vi.restoreAllMocks(); closeProjectInfo(); settle(); });

const breathe = async () => { for (let i = 0; i < 3; i++) { await new Promise(r => setTimeout(r, 0)); settle(); } };

const open = async () => {
  openProjectInfo();
  await vi.waitFor(() => expect(document.querySelector('.pidlg')).toBeTruthy());
  await breathe();
};
const field = (testid: string) => document.querySelector<HTMLInputElement>(`[data-pi-${testid}]`)!;
const button = (label: string) => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === label) as HTMLButtonElement;
const saved = async () => {
  await vi.waitFor(() => expect(document.querySelector('.pidlg')).toBeNull());
};

describe('Project info dialog', () => {
  it('starts empty on a fresh project and saves the three fields as one op', async () => {
    await open();
    expect(field('title').value).toBe('');
    const spy = vi.spyOn(mock, 'applyOps');
    fireEvent.input(field('title'), { target: { value: '  Nightdrive  ' } });
    fireEvent.input(field('creator'), { target: { value: 'A. Musician' } });
    fireEvent.input(field('license'), { target: { value: 'CC BY 4.0' } });
    expect(button('Save')!.disabled).toBe(false);
    fireEvent.click(button('Save')!);
    await saved();
    expect(store.S.project.meta).toEqual({ title: 'Nightdrive', creator: 'A. Musician', license: 'CC BY 4.0' });
    const ops = spy.mock.calls.at(-1)![0] as { op: string; meta: Record<string, string> }[];
    expect(ops).toEqual([{ op: 'setProjectMeta', meta: { title: 'Nightdrive', creator: 'A. Musician', license: 'CC BY 4.0' } }]);
  });

  it('opens with the info the project already carries', async () => {
    await edit.commit([{ op: 'setProjectMeta', meta: { title: 'Pads', creator: 'Me' } }], 'test');
    await open();
    expect(field('title').value).toBe('Pads');
    expect(field('creator').value).toBe('Me');
    expect(field('license').value).toBe('');
  });

  it('trims like the engine and drops blank fields, one undo step back to no info', async () => {
    await open();
    fireEvent.input(field('title'), { target: { value: '  Pads ' } });
    fireEvent.input(field('creator'), { target: { value: ' \t ' } });
    fireEvent.click(button('Save')!);
    await saved();
    expect(store.S.project.meta).toEqual({ title: 'Pads' });
    await mock.undo();
    const { syncEngine } = await import('../test/engine');
    await syncEngine(mock, store, edit);
    expect(store.S.project.meta).toBeUndefined();
  });

  it('sends nothing when nothing changed and Save stays disabled', async () => {
    await edit.commit([{ op: 'setProjectMeta', meta: { title: 'Pads' } }], 'test');
    await open();
    expect(button('Save')!.disabled).toBe(true);
    const spy = vi.spyOn(mock, 'applyOps');
    fireEvent.input(field('title'), { target: { value: '  Pads  ' } });
    expect(button('Save')!.disabled).toBe(true);
    closeProjectInfo();
    await breathe();
    expect(spy).not.toHaveBeenCalled();
  });

  it('saves on Enter in a field and clamps the input to MAX_META_LEN', async () => {
    await open();
    const { MAX_META_LEN } = await import('../api/types');
    expect(field('title').maxLength).toBe(MAX_META_LEN);
    fireEvent.input(field('title'), { target: { value: 'Nightdrive' } });
    fireEvent.keyDown(field('creator'), { key: 'Enter' });
    await saved();
    expect(store.S.project.meta).toEqual({ title: 'Nightdrive' });
  });

  it('keeps 120 emoji whole (code points, not UTF-16 units), like the engine', async () => {
    await open();
    const emoji = '🎵'.repeat(130);
    fireEvent.input(field('title'), { target: { value: emoji } });
    fireEvent.click(button('Save')!);
    await saved();
    const savedTitle = store.S.project.meta!.title!;
    expect([...savedTitle].length).toBe(120);
    expect(savedTitle).toBe('🎵'.repeat(120));
  });

  it('ignores Enter while an IME composition is open', async () => {
    await open();
    const spy = vi.spyOn(mock, 'applyOps');
    fireEvent.input(field('title'), { target: { value: 'Nightdrive' } });
    fireEvent.keyDown(field('creator'), { key: 'Enter', isComposing: true });
    await breathe();
    expect(spy).not.toHaveBeenCalled();
    expect(document.querySelector('.pidlg')).not.toBeNull();
  });

  it('refuses a save that would overwrite info changed while the dialog sat open', async () => {
    await open();
    const mine = store.S.revision;
    // the info changes underneath (the CLI, another window): the dialog's draft is stale
    const backend = await import('../api/backend');
    await (backend.be() as MockBackend).applyOps([{ op: 'setProjectMeta', meta: { title: 'Newer' } }], { label: 'test' });
    const spy = vi.spyOn(mock, 'applyOps');
    fireEvent.input(field('creator'), { target: { value: 'A. Musician' } });
    fireEvent.click(button('Save')!);
    await breathe();
    expect(spy).toHaveBeenCalled();
    // the refusal keeps the dialog open with the draft, and the newer info stays
    expect(document.querySelector('.pidlg')).not.toBeNull();
    expect(store.S.project.meta!.title).toBe('Newer');
    expect(store.S.revision).toBe(mine + 1);
  });
});
