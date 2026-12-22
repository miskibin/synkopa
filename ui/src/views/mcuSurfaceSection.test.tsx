import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { McuSurfaceConfig, McuSurfaceState } from '../api/types';

// The Settings card's error handling and edit staging (CodeRabbit rounds on PR #738): a
// browser-refusal means setup is unavailable, any other load error is shown with the
// controls left alone, a failed save releases the stage so the status keeps updating, and
// an older save response never reverts the display while a newer edit is staged.
const h = vi.hoisted(() => ({
  be: {
    mcuGetConfig: vi.fn<() => Promise<McuSurfaceState>>(),
    mcuSetConfig: vi.fn<(cfg: McuSurfaceConfig) => Promise<McuSurfaceState>>(),
    midiListDevices: vi.fn(async () => [
      { id: 'mcu-in', name: 'X-Touch' },
      { id: 'keys', name: 'Keystation' },
    ]),
    midiListOutputs: vi.fn(async () => ({ devices: [{ id: 'out-a', name: 'Mock Out A' }], clock: [], surface: null })),
  },
  refreshOutputs: vi.fn(async () => {}),
}));
vi.mock('../api/backend', () => ({ be: () => h.be }));
vi.mock('../state/midi', () => ({ refreshMidiOutputs: h.refreshOutputs }));

import { McuSurfaceSection } from './McuSurfaceSection';

const state = (over: Partial<McuSurfaceState['config'] & McuSurfaceState['status']> = {}): McuSurfaceState => ({
  config: { enabled: false, input: null, output: null, ...over },
  status: { enabled: false, inputConnected: false, outputConnected: false, ...over },
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const details = () => document.querySelector('details')!;
const open = () => {
  details().open = true;
  fireEvent(details(), new Event('toggle'));
};
const errorLine = () => document.querySelector('.mt-error')?.textContent ?? '';
const statusLine = () => [...document.querySelectorAll('.mt-status')].map(el => el.textContent).join(' | ');
/** Solid delegates focus as a bubbling focusin on the select (its onFocus refresh). */
const pokeRefresh = (el: Element) => fireEvent(el, new FocusEvent('focusin', { bubbles: true }));

describe('McuSurfaceSection errors and staging', () => {
  it('a browser refusal disables setup with an explanation; any other load error keeps the controls', async () => {
    h.be.mcuGetConfig.mockRejectedValueOnce('mcu_get_config is not available in the browser demo: download Synkopa for it');
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(document.body.textContent).toContain('Control surfaces need the desktop app'));
    expect((document.querySelector('input[type=checkbox]') as HTMLInputElement).disabled).toBe(true);

    cleanup();
    h.be.mcuGetConfig.mockRejectedValueOnce('connection refused');
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(errorLine()).toContain('connection refused'));
    expect((document.querySelector('input[type=checkbox]') as HTMLInputElement).disabled).toBe(false);
    expect(document.body.textContent).not.toContain('Control surfaces need the desktop app');
  });

  it('a failed save releases the stage: the next load updates the status display again', async () => {
    h.be.mcuGetConfig.mockResolvedValue(state());
    h.be.mcuSetConfig.mockRejectedValueOnce('settings write failed');
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(statusLine()).toContain('Not connected'));
    // the enable save fails: the error shows and the stage is released
    fireEvent.change(document.querySelector('input[type=checkbox]')!, { target: { checked: true } });
    await waitFor(() => expect(errorLine()).toContain('settings write failed'));
    // a later load (the poll, triggered here via the select's focus refresh) goes through:
    // the status follows the fresh response instead of being discarded forever
    h.be.mcuGetConfig.mockResolvedValue(state({ enabled: true, inputConnected: true }));
    pokeRefresh(document.querySelector('select')!);
    await waitFor(() => expect(statusLine()).toContain('Connected'));
    expect(statusLine()).toContain('Surface input');
  });

  it('an older save response never reverts the display while a newer edit is staged', async () => {
    const savedInput = state({ enabled: true, input: { id: 'mcu-in', name: 'X-Touch' } });
    h.be.mcuGetConfig.mockResolvedValue(state({ enabled: true }));
    let releaseSave1!: (st: McuSurfaceState) => void;
    h.be.mcuSetConfig.mockImplementationOnce(() => new Promise<McuSurfaceState>(res => { releaseSave1 = res; })); // save 1 hangs
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(statusLine()).toBeDefined());
    const inputSel = document.querySelectorAll('select')[0] as HTMLSelectElement;
    const outSel = document.querySelectorAll('select')[1] as HTMLSelectElement;
    // the saved enabled state and the port options arrive from async loads — wait for both
    await waitFor(() => expect(inputSel.disabled).toBe(false));
    await waitFor(() => expect(inputSel.options.length).toBeGreaterThan(1));
    await waitFor(() => expect(outSel.options.length).toBeGreaterThan(1));
    // edit 1: pick the input (save 1 now in flight)
    inputSel.value = 'mcu-in';
    fireEvent.change(inputSel);
    // edit 2: pick the output before save 1 resolves — staged on top of edit 1
    h.be.mcuSetConfig.mockResolvedValueOnce(state({ enabled: true, input: { id: 'mcu-in', name: 'X-Touch' }, output: 'Mock Out A' }));
    outSel.value = 'Mock Out A';
    fireEvent.change(outSel);
    await Promise.resolve(); // the save chain starts one microtask after the change
    expect(h.be.mcuSetConfig).toHaveBeenCalledTimes(1);
    // save 1 lands with the input-only snapshot: it must NOT become the shown state
    releaseSave1(savedInput);
    await waitFor(() => expect(h.be.mcuSetConfig).toHaveBeenCalledTimes(2), { timeout: 2000 }); // save 2 was built from BOTH edits
    const bothEdits = h.be.mcuSetConfig.mock.calls[1][0];
    expect(bothEdits.input?.id).toBe('mcu-in');
    expect(bothEdits.output).toBe('Mock Out A');
  });

  it('shows plain Not connected when enabled with neither port connected, and tags offline fallback options', async () => {
    h.be.midiListDevices.mockResolvedValueOnce([{ id: 'keys', name: 'Keystation' }]);
    h.be.mcuGetConfig.mockResolvedValueOnce(
      state({ enabled: true, input: { id: 'mcu-in', name: 'X-Touch' }, inputConnected: false, outputConnected: false }),
    );
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(statusLine()).toBe('Not connected'));
    expect(statusLine()).not.toContain('Connected:');
    const inputSel = document.querySelectorAll('select')[0] as HTMLSelectElement;
    await waitFor(() => expect([...inputSel.options].some(o => o.textContent === 'X-Touch (Not connected)')).toBe(true));

    cleanup();
    h.be.midiListDevices.mockResolvedValueOnce([{ id: 'keys', name: 'Keystation' }]);
    h.be.mcuGetConfig.mockResolvedValueOnce(
      state({ enabled: true, input: { id: 'mcu-in', name: 'X-Touch' }, inputConnected: true, outputConnected: false }),
    );
    render(() => <McuSurfaceSection />);
    open();
    await waitFor(() => expect(statusLine()).toBe('Connected: Surface input'));
    const inputSel2 = document.querySelectorAll('select')[0] as HTMLSelectElement;
    await waitFor(() => expect([...inputSel2.options].some(o => o.textContent === 'X-Touch')).toBe(true));
  });

  it('refreshes shared outputs after a successful save even when a newer staged save fails', async () => {
    h.be.mcuGetConfig.mockResolvedValue(state({ enabled: true }));
    let releaseSave1!: (st: McuSurfaceState) => void;
    h.be.mcuSetConfig
      .mockImplementationOnce(() => new Promise<McuSurfaceState>(res => { releaseSave1 = res; }))
      .mockRejectedValueOnce('save 2 failed');
    render(() => <McuSurfaceSection />);
    open();
    const inputSel = document.querySelectorAll('select')[0] as HTMLSelectElement;
    const outSel = document.querySelectorAll('select')[1] as HTMLSelectElement;
    await waitFor(() => expect(inputSel.disabled).toBe(false));
    await waitFor(() => expect(outSel.options.length).toBeGreaterThan(1));
    // save 1 claims output, save 2 is staged before save 1 resolves and will reject
    outSel.value = 'Mock Out A';
    fireEvent.change(outSel);
    inputSel.value = 'mcu-in';
    fireEvent.change(inputSel);
    await Promise.resolve();
    releaseSave1(state({ enabled: true, output: 'Mock Out A' }));
    await waitFor(() => expect(errorLine()).toContain('save 2 failed'));
    expect(h.refreshOutputs).toHaveBeenCalledTimes(1);
  });

  it('a delayed configuration load that resolves after a save never overwrites the saved state', async () => {
    let releaseLoad!: (st: McuSurfaceState) => void;
    h.be.mcuGetConfig.mockImplementationOnce(() => new Promise<McuSurfaceState>(res => { releaseLoad = res; }));
    h.be.mcuSetConfig.mockResolvedValueOnce(state({ enabled: true, inputConnected: true }));
    render(() => <McuSurfaceSection />);
    open();
    // save fires while initial mcuGetConfig is still in flight
    fireEvent.change(document.querySelector('input[type=checkbox]')!, { target: { checked: true } });
    await waitFor(() => expect(statusLine()).toBe('Connected: Surface input'));
    // stale load resolves with disabled state — must be ignored
    releaseLoad(state({ enabled: false }));
    await Promise.resolve();
    await Promise.resolve();
    expect(statusLine()).toBe('Connected: Surface input');
    expect((document.querySelector('input[type=checkbox]') as HTMLInputElement).checked).toBe(true);
  });
});
