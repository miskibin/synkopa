// The MIDI import dialog refuses dismissal while its import is in flight: closing early leaves
// the import running with the dialog gone, and a channel add made then can plan against the
// pre-import state and steal the insert the import is claiming (PR #385, review round 1).
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const fake = {
  midiInspect: vi.fn(async () => ({
    path: 'C:\\Music\\Groove.mid', format: 1, ppq: 480, bpm: 120, tempoChanges: 0, tempoPoints: [], end: 16,
    warnings: [], projectBpm: 128,
    parts: [{ index: 0, track: 0, channel: 0, name: 'P', program: 0, gmName: '', drums: false, notes: 4, lowest: 60, highest: 64, end: 8, becomes: { kind: 'keys' } as never }],
  })),
  // never resolves: the import stays in flight for the whole test
  midiImport: vi.fn(() => new Promise<never>(() => {})),
  // the state read the dialog waits on after an import (resync): failing here must NOT close it
  getState: vi.fn(async () => { throw new Error('read failed'); }),
};
vi.mock('../api/backend', async orig => ({ ...(await orig<typeof import('../api/backend')>()), be: () => fake }));

const { MidiImport } = await import('./MidiImport');
const ui = await import('../state/ui');
const store = await import('../state/store');
const prefs = await import('../state/prefs');
const { emptyProject } = await import('../lib/factory');

const open = () => ui.setU('midiWin', { path: 'C:\\Music\\Groove.mid', beat: 0 });
const importBtn = () => [...document.querySelectorAll('button.primary')]!.find(b => /Import/.test(b.textContent ?? '')) as HTMLButtonElement;
const cancelBtn = () => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === 'Cancel') as HTMLButtonElement;
/** Drives the dialog to an in-flight import that resolves with `r` (or hangs when left out). */
const imported = async (r?: Record<string, unknown>) => {
  open();
  await vi.waitFor(() => expect(importBtn().disabled).toBe(false));
  fake.midiImport.mockImplementation(async () => r as never);
  fireEvent.click(importBtn());
  await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
};

beforeEach(async () => {
  fake.midiInspect.mockClear();
  fake.midiImport.mockReset();
  fake.midiImport.mockImplementation(() => new Promise<never>(() => {}));
  fake.getState.mockClear();
  fake.getState.mockImplementation(async () => { throw new Error('read failed'); });
  ui.setU('midiWin', null);
  render(() => <MidiImport />);
});

describe('MidiImport', () => {
  const choice = (id: string) => document.querySelector<HTMLElement>(`[data-import-set="${id}"]`);
  const opt = (id: string, v: 'on' | 'off') => choice(id)!.querySelector<HTMLButtonElement>(`[data-choice="${v}"]`)!;
  const chosen = (id: string) => choice(id)!.querySelector('[aria-checked="true"]')!.getAttribute('data-choice');
  const args = () => (fake.midiImport.mock.calls as unknown as [Record<string, unknown>][]).at(-1)![0];
  const inspect = (more: Record<string, unknown>) => fake.midiInspect.mockImplementationOnce(async () => ({ ...(await fake.midiInspect()), ...more }) as never);
  const part = (index: number, more: Record<string, unknown> = {}) => ({ index, track: index, channel: index + 1, name: `P${index}`, program: 0, gmName: 'Fingered Bass', drums: false, notes: 4, lowest: 60, highest: 64, end: 8, becomes: { kind: 'synth', preset: 'Warm Bass' }, ...more });

  it('offers a mixer insert per channel and the removal of the unused starter channels', async () => {
    inspect({ starter: ['Kick', 'Clap'] });
    open();
    await vi.waitFor(() => expect(choice('starter')?.textContent).toMatch(/Kick, Clap/));
    // nothing is in the project yet: both are on
    expect([chosen('mixer'), chosen('starter')]).toEqual(['on', 'on']);
    fireEvent.click(opt('mixer', 'off'));
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(args()).toMatchObject({ routeFree: false, replaceStarter: true });
    prefs.setPref('importRoute', true);
  });

  it('leaves the starter channels alone when none is unused', async () => {
    open();
    await vi.waitFor(() => expect(choice('mixer')).toBeTruthy());
    expect(choice('starter')).toBeNull();
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(args()).toMatchObject({ routeFree: true, replaceStarter: false });
  });

  it('picks parts one by one or all at once, and says how many channels they make', async () => {
    const drums = { drums: true, channel: 10, becomes: { kind: 'drums', drums: [{ key: 36, name: 'Kick', notes: 2 }, { key: 38, name: 'Snare', notes: 2 }] } };
    inspect({ parts: [part(0, { preview: [[0, 100, 36], [100, 200, 43]] }), part(1), part(2, drums), part(3, drums), part(4, { notes: 0 })] });
    open();
    await vi.waitFor(() => expect(document.querySelectorAll('.imppart')).toHaveLength(5));
    const all = () => document.querySelector<HTMLInputElement>('.impall input')!, box = (i: number) => document.querySelectorAll<HTMLInputElement>('.imppart input')[i];
    const makes = () => document.querySelector('.impmakes')?.textContent;
    expect(document.querySelectorAll('.impnotes')).toHaveLength(1);
    // the two drum parts share their channels; the empty part cannot be picked
    expect([all().getAttribute('aria-checked'), makes(), box(4).disabled]).toEqual(['true', 'New channels: 4', true]);
    fireEvent.click(box(1));
    expect([all().getAttribute('aria-checked'), makes()]).toEqual(['mixed', 'New channels: 3']);
    fireEvent.click(all());
    expect(all().getAttribute('aria-checked')).toBe('true');
    fireEvent.click(all());
    expect([importBtn().disabled, makes()]).toEqual([true, undefined]);
    fireEvent.click(box(2));
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(args().parts).toEqual([2]);
  });

  it('takes the file’s tempo and meters as one choice, offered only when it would change something', async () => {
    inspect({ bpm: 128 });
    open();
    await vi.waitFor(() => expect(choice('mixer')).toBeTruthy());
    expect(choice('time')).toBeNull();
    fireEvent.click(cancelBtn());
    inspect({ bpm: 97.5, sigPoints: [{ beat: 0, num: 7, den: 8 }, { beat: 7, num: 3, den: 4 }, { beat: 10, num: 7, den: 8 }] });
    open();
    await vi.waitFor(() => expect(choice('time')?.textContent).toMatch(/7\/8, 3\/4Project: 128 BPMFile: 97.5 BPM/));
    expect(chosen('time')).toBe('on');
    fireEvent.click(opt('time', 'off'));
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(args().setTempo).toBe(false);
  });

  it('into a channel: one part, added to its notes or replacing them', async () => {
    inspect({ parts: [part(0, { drums: true, becomes: { kind: 'drums', drums: [] } }), part(1), part(2)], starter: ['Kick'] });
    ui.setU('midiWin', { path: 'C:\\Music\\Groove.mid', beat: 0, into: { pattern: 1, ch: 7 } } as never);
    await vi.waitFor(() => expect(choice('notes')).toBeTruthy());
    expect([choice('mixer'), choice('starter'), choice('time'), document.querySelector('.impall')]).toEqual([null, null, null, null]);
    // the first melodic part is picked; picking another moves the choice
    const radios = () => [...document.querySelectorAll<HTMLInputElement>('.imppart input')].map(r => r.checked);
    expect(radios()).toEqual([false, true, false]);
    fireEvent.click(document.querySelectorAll<HTMLInputElement>('.imppart input')[2]);
    fireEvent.click(opt('notes', 'off'));
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(args()).toEqual({ path: 'C:\\Music\\Groove.mid', parts: [2], into: { pattern: 1, ch: 7, replace: false } });
  });

  it('closes while idle, and refuses to dismiss while the import is in flight', async () => {
    open();
    await vi.waitFor(() => expect(importBtn().disabled).toBe(false));
    // idle: Cancel dismisses as always
    fireEvent.click(cancelBtn());
    expect(ui.U.midiWin).toBeNull();

    // in flight: nothing dismisses the dialog (the import keeps running — closing it now is
    // exactly the window where a channel add could steal the import's insert). The buttons say
    // so, and the gate behind them holds: the overlay's pointerdown goes through `close`, which
    // no-ops while busy
    open();
    await vi.waitFor(() => expect(importBtn().disabled).toBe(false));
    fireEvent.click(importBtn());
    await vi.waitFor(() => expect(fake.midiImport).toHaveBeenCalled());
    expect(importBtn().disabled).toBe(true);
    expect(cancelBtn().disabled).toBe(true);
    const overlay = document.querySelector('.overlay')!;
    fireEvent.pointerDown(overlay, { pointerId: 1 });
    expect(ui.U.midiWin).not.toBeNull();
    const x = [...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Cancel') as HTMLButtonElement;
    expect(x.disabled).toBe(true);
    fireEvent.click(x);
    expect(ui.U.midiWin).not.toBeNull();
  });

  it('dismisses once the fresh state is confirmed', async () => {
    // revision 0: the store is already as new as the import's reply, so the dialog goes at once
    await imported({ patternId: 1, channelIds: [7], notes: 4, len: 8, bar: 4, revision: 0 });
    await vi.waitFor(() => expect(ui.U.midiWin).toBeNull());
    expect(fake.getState).not.toHaveBeenCalled();
  });

  it('a failed state read keeps the dialog open, saying so; the import runs once, the retry re-reads', async () => {
    // the import succeeded engine-side but every read of the fresh state fails (bounded retries
    // in the background): dismissing now would hand the user a pre-import project to add
    // channels against — the dialog stays, with a line that says the state is pending
    await imported({ patternId: 1, channelIds: [7], notes: 4, len: 8, bar: 4, revision: 99 });
    await vi.waitFor(() => expect(fake.getState).toHaveBeenCalled(), { timeout: 3000 });
    await vi.waitFor(() => expect([...document.querySelectorAll('.note.err')].some(n => /engine state has not landed/.test(n.textContent ?? ''))).toBe(true), { timeout: 3000 });
    expect(ui.U.midiWin).not.toBeNull();
    expect(cancelBtn().disabled).toBe(false);
    expect(store.S.revision).toBeLessThan(99);
    // the import itself is over: there is no Import button any more (only the state-refresh
    // retry), and Enter cannot submit it again either
    expect(importBtn()).toBeFalsy();
    const retryBtn = () => [...document.querySelectorAll('button')].find(b => /Retry the state read/.test(b.textContent ?? '')) as HTMLButtonElement;
    expect(retryBtn()).toBeTruthy();
    const reads = fake.getState.mock.calls.length;
    fireEvent.click(retryBtn());
    await vi.waitFor(() => expect(fake.getState.mock.calls.length).toBeGreaterThan(reads + 2), { timeout: 3000 });
    expect(fake.midiImport).toHaveBeenCalledTimes(1);
    expect(ui.U.midiWin).not.toBeNull();
    const dlg = document.querySelector('.dialog')!;
    fireEvent.keyDown(dlg, { key: 'Enter' });
    expect(fake.midiImport).toHaveBeenCalledTimes(1);
  });

  it('the retry lands the fresh state and closes, without re-importing', async () => {
    await imported({ patternId: 1, channelIds: [7], notes: 4, len: 8, bar: 4, revision: 99 });
    await vi.waitFor(() => expect([...document.querySelectorAll('button')].some(b => /Retry the state read/.test(b.textContent ?? ''))).toBe(true), { timeout: 3000 });
    // the state read recovers: the retry confirms freshness and the dialog closes
    const dto = {
      project: emptyProject(), revision: 99, canUndo: false, canRedo: false, undoLabel: null, redoLabel: null,
      transport: { playing: false, rec: false, monitor: false, metro: false, countIn: false, startBeat: 0, recAudio: false, recNotes: false, recQuantize: 0, recAutomation: false, recAutoLatch: false },
      path: null, dirty: true,
    };
    fake.getState.mockImplementation(async () => dto as never);
    const retryBtn = () => [...document.querySelectorAll('button')].find(b => /Retry the state read/.test(b.textContent ?? '')) as HTMLButtonElement;
    fireEvent.click(retryBtn());
    await vi.waitFor(() => expect(ui.U.midiWin).toBeNull(), { timeout: 3000 });
    expect(fake.midiImport).toHaveBeenCalledTimes(1);
    expect(store.S.revision).toBe(99);
  });
});
