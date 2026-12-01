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
};
vi.mock('../api/backend', async orig => ({ ...(await orig<typeof import('../api/backend')>()), be: () => fake }));

const { MidiImport } = await import('./MidiImport');
const ui = await import('../state/ui');

const open = () => ui.setU('midiWin', { path: 'C:\\Music\\Groove.mid', beat: 0 });
const importBtn = () => [...document.querySelectorAll('button.primary')]!.find(b => /Import/.test(b.textContent ?? '')) as HTMLButtonElement;
const cancelBtn = () => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === 'Cancel') as HTMLButtonElement;

beforeEach(async () => {
  fake.midiInspect.mockClear();
  fake.midiImport.mockClear();
  ui.setU('midiWin', null);
  render(() => <MidiImport />);
});

describe('MidiImport', () => {
  it('closes while idle, and refuses to dismiss while the import is in flight', async () => {
    open();
    await vi.waitFor(() => expect(importBtn()).toBeTruthy());
    // idle: Cancel dismisses as always
    fireEvent.click(cancelBtn());
    expect(ui.U.midiWin).toBeNull();

    // in flight: nothing dismisses the dialog (the import keeps running — closing it now is
    // exactly the window where a channel add could steal the import's insert). The buttons say
    // so, and the gate behind them holds: the overlay's pointerdown goes through `close`, which
    // no-ops while busy
    open();
    await vi.waitFor(() => expect(importBtn()).toBeTruthy());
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
});
