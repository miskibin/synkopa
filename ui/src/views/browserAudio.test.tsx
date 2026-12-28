// The Browser's Audio tab: Ctrl / Shift+click select several project sounds, Delete (or the
// row menu) takes them out of the project in one undo step, with the clips that play them.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Id } from '../api/types';
import type { MockBackend } from '../api/mock';
import { settle } from '../test/settle';
import { patchCanvasRecording } from '../test/canvasRecorder';

// a project load asks about unsaved changes first: answer "discard"
vi.mock('../ui/Confirm', async orig => ({ ...(await orig<typeof import('../ui/Confirm')>()), confirmUnsaved: async () => 'discard' }));

let ui: typeof import('../state/ui');
let store: typeof import('../state/store');
let actions: typeof import('../state/actions');
let edit: typeof import('../state/edit');
let mock: MockBackend;

beforeEach(async () => {
  patchCanvasRecording(); // the rows draw waveform thumbnails
  localStorage.clear();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  store = await import('../state/store');
  actions = await import('../state/actions');
  ui.setU({ pickOpen: true, browserTab: 'project', menu: null, srcSel: [] });
  const { Browser } = await import('./Browser');
  // four sounds, each with a clip on the Playlist
  await mock.projectOpen();
  await mock.importAudio({ paths: ['C:/s/Kick.wav', 'C:/s/Snare.wav', 'C:/s/Hat.wav', 'C:/s/Clap.wav'], track: 0, beat: 0 });
  store.replaceState(await mock.getState());
  const { ContextMenu } = await import('../ui/Menu');
  render(() => <><Browser /><ContextMenu /></>);
  await settle();
});

afterEach(() => {
  cleanup();
  ui.setU({ menu: null, srcSel: [] });
});

const rows = () => [...document.querySelectorAll('.browser .sitem')] as HTMLElement[];
const names = () => rows().map(r => r.querySelector('.ell')!.textContent);
const press = async (row: HTMLElement, mods: { ctrlKey?: boolean; shiftKey?: boolean } = {}) => {
  fireEvent.pointerDown(row, { button: 0, pointerId: 1, ...mods });
  await settle();
  fireEvent.pointerUp(window);
  await settle();
};
const key = async (k: string, mods: { ctrlKey?: boolean } = {}) => {
  document.querySelector('.browser .projectAudio')!.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...mods }));
  await settle();
};
const srcIds = () => store.S.project.sources.map(s => s.id);

describe('Audio tab selection and delete', () => {
  it('Ctrl+click adds, Shift+click selects a range, Delete removes them in one undo step', async () => {
    const before = names();
    expect(before.length, 'the demo project lists sounds').toBeGreaterThan(3);
    const r = rows();
    await press(r[0]);
    await press(r[2], { shiftKey: true });
    expect(ui.U.srcSel).toHaveLength(3);
    expect(rows().filter(x => x.classList.contains('on'))).toHaveLength(3);
    await press(r[1], { ctrlKey: true }); // takes the middle one out
    expect(ui.U.srcSel).toHaveLength(2);
    const gone: Id[] = [...ui.U.srcSel];
    const clipsBefore = store.S.project.clips.length;
    await key('Delete');
    expect(gone.every(id => !srcIds().includes(id))).toBe(true);
    expect(names()).toEqual(before.filter((_, i) => i !== 0 && i !== 2));
    expect(store.S.project.clips.some(c => c.kind === 'audio' && gone.includes(c.ref))).toBe(false);
    expect(ui.U.srcSel).toEqual([]);
    await edit.settled();
    expect((await mock.getState()).project.sources.some(s => gone.includes(s.id)), 'the engine dropped them too').toBe(false);
    await actions.undo();
    await edit.settled();
    store.replaceState(await mock.getState());
    await settle();
    expect(names()).toEqual(before);
    expect(store.S.project.clips.length).toBe(clipsBefore);
  });

  it('the row menu deletes the right-clicked sound when it is not selected', async () => {
    const before = names();
    const r = rows();
    fireEvent.contextMenu(r[1], { clientX: 10, clientY: 10 });
    await settle();
    const del = [...document.querySelectorAll('.mi')].find(b => b.textContent!.includes('Delete from project')) as HTMLElement;
    expect(del, 'the menu offers delete').toBeTruthy();
    fireEvent.click(del);
    await settle();
    expect(names()).toEqual(before.filter((_, i) => i !== 1));
  });

  it('Ctrl+A selects every sound, Escape clears it so Delete removes nothing', async () => {
    await press(rows()[0]);
    await key('a', { ctrlKey: true });
    expect(ui.U.srcSel).toHaveLength(rows().length);
    await key('Escape');
    expect(ui.U.srcSel).toEqual([]);
    expect(rows().some(r => r.classList.contains('on'))).toBe(false);
    const n = rows().length;
    await key('Delete');
    expect(rows()).toHaveLength(n);
  });

  it('Delete in the list never reaches the Playlist clips', async () => {
    ui.setU({ cur: null, sel: store.S.project.clips.map(c => c.id) });
    const clips = store.S.project.clips.length;
    let reached = false;
    const spy = (e: KeyboardEvent) => { if (e.key === 'Delete') reached = true; };
    window.addEventListener('keydown', spy);
    await key('Delete');
    for (const button of document.querySelectorAll('.projectAudio button')) {
      fireEvent.keyDown(button, { key: 'Delete' });
    }
    window.removeEventListener('keydown', spy);
    expect(reached).toBe(false);
    expect(store.S.project.clips.length).toBe(clips);
    ui.setU('sel', []);
  });

  it('a project load clears the sound selection', async () => {
    await press(rows()[0]);
    await press(rows()[1], { ctrlKey: true });
    expect(ui.U.srcSel).toHaveLength(2);
    expect(await actions.projectNew(), "the new project opened").toBe(true);
    expect(ui.U.srcSel).toEqual([]);
  });
});

it('selects the existing automation clip or take group and reveals its position', async () => {
  const dto = structuredClone(await mock.getState());
  const p = dto.project, source = p.sources[0];
  const auto = p.nextId++, comp = p.nextId++;
  p.automations = [{ id: auto, name: 'Lead pan', color: '#abcdef', target: { kind: 'insertPan', id: p.inserts[0].id }, points: [] }];
  p.comps = [{ id: comp, name: 'Vocal takes', takes: [{ id: p.nextId++, name: 'First', ref: source.id, start: 0, len: 4, offset: 0 }], regions: [], xfade: 0 }];
  const clips = (['auto', 'comp'] as const).map((kind, i) => ({ ...p.clips[0], kind, ref: i ? comp : auto, id: p.nextId++, start: 16 + i * 4 }));
  p.clips.push(...clips);
  store.replaceState(dto);
  await settle();
  const links = document.querySelectorAll('.projectClip');
  expect([...links].map(row => row.textContent)).toEqual(['Lead pan', 'Vocal takes']);
  for (const [i, clip] of clips.entries()) {
    ui.setU({ playlistOpen: i === 0, autoSel: { clip: clips[0].id, idx: [0] } });
    fireEvent.click(links[i]);
    expect(ui.U.playlistOpen).toBe(true);
    expect(ui.U.autoSel).toBeNull();
    if (i) await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    await settle();
    expect(ui.U.sel).toEqual([clip.id]);
    expect(ui.revealReq()).toMatchObject({ track: clip.track, beat: clip.start });
  }
});
