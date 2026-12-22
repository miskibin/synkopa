import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from './mock';
import { MCU_NOTES, MCU_RAW_UNITY } from '../lib/mcu';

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

/** The mock's edits (and a button press's ops) wait for a timer before they land. */
const flush = () => new Promise(r => setTimeout(r, 20));

describe('mock MCU surface', () => {
  it('button presses on bank slots past the end are inert, not a crash', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    expect((await mock.mcuGetConfig()).status.inputConnected).toBe(true);
    // strip the bank down to the master plus two inserts: slots 2..7 are past the end
    const s = await mock.getState();
    const gone = s.project.inserts.slice(3).map(m => ({ op: 'removeInsert', id: m.id }));
    await mock.applyOps(gone as Parameters<typeof mock.applyOps>[0], { label: 'test' });
    await flush();
    const before = await mock.getState();
    // Mute 3, Solo 3, Rec 3 on an empty slot: the press falls flat, nothing throws
    expect(() => mock.mockMcuButton(0x12)).not.toThrow();
    expect(() => mock.mockMcuButton(0x0a)).not.toThrow();
    expect(() => mock.mockMcuButton(0x02)).not.toThrow();
    // the presses' (non-existent) ops must have had their chance before the state is read
    await flush();
    const after = await mock.getState();
    // the whole project is unchanged — track arm values included — and the revision did
    // not move (an extra edit would show there; canUndo cannot, it is already true)
    expect(after.project).toEqual(before.project);
    expect(after.revision).toBe(before.revision);
    expect(after.canUndo).toBe(before.canUndo);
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

  it("a claim over the keyboard's port suspends it and the release brings it back", async () => {
    mock.mockMidiInputPorts([{ id: 'keys', name: 'Keystation' }, { id: 'x', name: 'X' }]);
    await mock.midiSelectDevice('keys');
    expect((await mock.midiStatus()).connected?.id).toBe('keys');
    // the surface claims the keyboard's port: its connection steps aside
    await mock.mcuSetConfig({ enabled: true, input: { id: 'keys', name: 'Keystation' }, output: 'Mock Out A' });
    expect((await mock.midiStatus()).connected).toBeNull();
    expect((await mock.midiListDevices()).map(d => d.id)).not.toContain('keys');
    // released: the saved choice returns
    await mock.mcuSetConfig({ enabled: false, input: null, output: null });
    expect((await mock.midiStatus()).connected?.id).toBe('keys');
  });

  it('paging to a partial bank quiets the empty slots', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    // strip 0's insert muted, and two fresh inserts so the bank has a partial second page
    const s = await mock.getState();
    const m = s.project.inserts[1];
    const mk = (id: number) => ({ id, name: `Insert ${id}`, color: '#8b93a1', vol: 1, pan: 0, width: 1, muted: false, solo: false, fx: [] });
    await mock.applyOps(
      [{ op: 'putInsert', insert: { ...m, muted: true } }, { op: 'putInsert', insert: mk(5_000) }, { op: 'putInsert', insert: mk(5_001) }] as Parameters<
        typeof mock.applyOps
      >[0],
      { label: 'test' },
    );
    await flush();
    mock.mockMcuOutClear();
    mock.mockMcuButton(MCU_NOTES.bankRight);
    await flush();
    // the muted strip's slot now drives an unmuted insert and the empty slots are quiet:
    // every mute LED on the page is OFF (a lit LED from the last page never survives)
    const notes = mock.mockMcuOut().filter(b => b[0] === 0x90);
    for (let s2 = 0; s2 < 8; s2++) {
      const led = notes.find(b => b[1] === MCU_NOTES.muteBase + s2);
      expect(led?.[2], `mute LED of strip ${s2}`).toBe(0);
    }
    // an empty slot's fader resets to unity too (strip 2 is the first past the end)
    const faders = mock.mockMcuOut().filter(b => b[0] === (0xe0 | 2));
    expect(faders.at(-1)).toEqual([0xe0 | 2, MCU_RAW_UNITY & 0x7f, MCU_RAW_UNITY >> 7]);
  });

  it("paging mid-sweep rebases the pickup anchor onto the strip's new insert", async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    const mk = (id: number, vol: number) => ({ id, name: `Insert ${id}`, color: '#8b93a1', vol, pan: 0, width: 1, muted: false, solo: false, fx: [] });
    // grab strip 0 while it drives insert 1 (the grab is far from unity: the gesture picks
    // up relative), then page so the strip drives another insert at a LOW volume
    mock.mockMcuFader(0, 15_000);
    await mock.applyOps([{ op: 'putInsert', insert: mk(5_000, 0.2) }] as Parameters<typeof mock.applyOps>[0], { label: 'test' });
    await flush();
    mock.mockMcuButton(MCU_NOTES.bankRight);
    await flush();
    // the next move on strip 0 must write the NEW insert from ITS value: rebased, the move
    // (same raw as the hardware sits) applies near 0.2 — a stale anchor would apply the
    // old grab's travel and land the insert near unity
    mock.mockMcuFader(0, 15_200);
    await flush();
    const after = await mock.getState();
    const moved = after.project.inserts.find(m => m.id === 5_000)!;
    expect(Math.abs(moved.vol - 0.2)).toBeLessThan(0.06);
  });

  it('a history jump refreshes the feedback (faders and LEDs follow)', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    const s = await mock.getState();
    const m = s.project.inserts[1];
    await mock.applyOps([{ op: 'putInsert', insert: { ...m, vol: 0.3 } } as Parameters<typeof mock.applyOps>[0][number]], { label: 'low' });
    await mock.applyOps([{ op: 'putInsert', insert: { ...m, vol: 0.1 } } as Parameters<typeof mock.applyOps>[0][number]], { label: 'lower' });
    await flush();
    mock.mockMcuOutClear();
    // jump to the first edit (timeTravelTo): the fader must be told the restored volume
    await mock.timeTravelTo((await mock.undoHistory()).undo.findIndex(u => u.label === 'low') + 1);
    await flush();
    const faders = mock.mockMcuOut().filter(b => b[0] === 0xe0);
    expect(faders.length, 'the jump spoke to the faders').toBeGreaterThan(0);
    const raw = (faders.at(-1)![2] << 7) | faders.at(-1)![1];
    expect(Math.abs(raw - 8192), 'the fader moved off unity to the restored value').toBeGreaterThan(2000);
  });

  it('switching the claim to another port restores the released port directly', async () => {
    mock.mockMidiInputPorts([{ id: 'keys', name: 'Keystation' }, { id: 'x', name: 'X' }]);
    await mock.midiSelectDevice('keys');
    // claim the keyboard's port: it steps aside
    await mock.mcuSetConfig({ enabled: true, input: { id: 'keys', name: 'Keystation' }, output: 'Mock Out A' });
    expect((await mock.midiStatus()).connected).toBeNull();
    // the claim moves to another port while still enabled: the keyboard returns NOW
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    expect((await mock.midiStatus()).connected?.id).toBe('keys');
  });

  it('undo mid-sweep drops the surface sweep cleanly without leaking an open gesture', async () => {
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    mock.mockMidiInputPorts([{ id: 'x', name: 'X' }]);
    const before = (await mock.getState()).project.inserts[1];
    // start a hardware fader sweep (grab + travel so the volume actually moves)
    mock.mockMcuFader(0, 14_000);
    mock.mockMcuFader(0, 15_500);
    await flush();
    expect(Math.abs((await mock.getState()).project.inserts[1].vol - before.vol)).toBeGreaterThan(0.01);
    // undo mid-sweep takes back the sweep and drops the surface's gesture cleanly
    await mock.undo();
    await flush();
    expect((await mock.getState()).project.inserts[1].vol).toBeCloseTo(before.vol, 4);
    // a subsequent sweep opens a fresh gesture (relative grab + move) and commits as one undo step after idle
    mock.mockMcuFader(0, 14_000);
    mock.mockMcuFader(0, 16_000);
    await flush();
    const moved = (await mock.getState()).project.inserts[1].vol;
    expect(Math.abs(moved - before.vol)).toBeGreaterThan(0.02);
    await new Promise(r => setTimeout(r, 450));
    await mock.undo();
    expect((await mock.getState()).project.inserts[1].vol).toBeCloseTo(before.vol, 4);
  });

  it('refuses keyboard, transport and clock claims on ports owned by the surface', async () => {
    mock.mockMidiInputPorts([{ id: 'x', name: 'X-Touch' }, { id: 'keys', name: 'Keystation' }]);
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X-Touch' }, output: 'Mock Out A' });
    await expect(mock.midiSelectDevice('x')).rejects.toThrow(/claimed/);
    await expect(mock.midiSetActions({ input: { id: 'other-id', name: 'X-Touch' }, bindings: [] })).rejects.toThrow(/claimed/);
    await expect(mock.midiSetClockPorts(['Mock Out A'])).rejects.toThrow(/claimed/);
    // unclaimed ports still work
    await expect(mock.midiSelectDevice('keys')).resolves.toBeDefined();
    await expect(mock.midiSetClockPorts(['Mock Out B'])).resolves.toBeUndefined();
  });

  it('a delayed startup output load in startMidi never overwrites a newer refreshMidiOutputs', async () => {
    let releaseStartup!: (v: { devices: { id: string; name: string }[]; clock: string[]; surface: string | null }) => void;
    const orig = mock.midiListOutputs.bind(mock);
    let calls = 0;
    vi.spyOn(mock, 'midiListOutputs').mockImplementation(() => {
      calls += 1;
      if (calls === 1) return new Promise(res => { releaseStartup = res; });
      return orig();
    });
    const midi = await import('../state/midi');
    midi.startMidi(); // queues startup output load (#1, delayed)
    // claim Mock Out A and trigger a newer refresh (#2) while startup load is still in flight
    await mock.mcuSetConfig({ enabled: true, input: { id: 'x', name: 'X' }, output: 'Mock Out A' });
    const newer = midi.refreshMidiOutputs();
    // startup load (#1) finally returns the stale pre-claim list; outsQueue runs #2 after it
    releaseStartup({ devices: [{ id: 'a', name: 'Mock Out A' }, { id: 'b', name: 'Mock Out B' }], clock: [], surface: null });
    await newer;
    expect(midi.midiOutputs().map(d => d.name)).toEqual(['Mock Out B']);
  });
});
