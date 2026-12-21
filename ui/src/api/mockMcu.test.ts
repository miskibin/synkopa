import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from './mock';

// The mock MCU surface's edges: button presses on bank slots past the end (the real
// engine's strips let go there — review round on PR #738), and the claimed output port
// leaving the output pickers while the surface holds it.
beforeAll(() => {
  const noop = () => {};
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout });
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
});

let mock: MockBackend;

beforeEach(async () => {
  vi.resetModules();
  const backend = await import('./backend');
  mock = (await backend.getBackend()) as MockBackend;
  await mock.projectNew();
});

describe('mock MCU surface', () => {
  it('button presses on bank slots past the end are inert, not a crash', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    expect((await mock.mcuGetConfig()).status.inputConnected).toBe(true);
    // strip the bank down to the master plus two inserts: slots 2..7 are past the end
    const s = await mock.getState();
    const gone = s.project.inserts.slice(3).map(m => ({ op: 'removeInsert', id: m.id }));
    await mock.applyOps(gone as Parameters<typeof mock.applyOps>[0], { label: 'test' });
    const undoBefore = (await mock.getState()).canUndo;
    // Mute 3, Solo 3, Rec 3 on an empty slot: the press falls flat, nothing throws
    expect(() => mock.mockMcuButton(0x12)).not.toThrow();
    expect(() => mock.mockMcuButton(0x0a)).not.toThrow();
    expect(() => mock.mockMcuButton(0x02)).not.toThrow();
    const after = await mock.getState();
    expect(after.project.inserts.every(m => !m.muted && !m.solo)).toBe(true);
    expect(after.canUndo).toBe(undoBefore);
  });

  it('the claimed output leaves the output pickers and comes back when disabled', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    // the port still exists; the claim names it for the pickers to hide
    const outs = await mock.midiListOutputs();
    expect(outs.surface).toBe('Mock Out A');
    expect(outs.devices.map(d => d.name)).toContain('Mock Out A');
    const midi = await import('../state/midi');
    await midi.refreshMidiOutputs();
    expect(midi.midiOutputs().map(d => d.name)).not.toContain('Mock Out A');
    // disabled: the claim is gone and the port is back
    await mock.mcuSetConfig({ enabled: false, input: null, output: null });
    await midi.refreshMidiOutputs();
    expect(midi.midiOutputs().map(d => d.name)).toContain('Mock Out A');
  });
});
