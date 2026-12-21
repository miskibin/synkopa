import { beforeEach, describe, expect, it, vi } from 'vitest';
import { tauriBackend } from './backend';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: bridge.invoke,
  Channel: class { onmessage?: (payload: unknown) => void },
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: bridge.listen }));

beforeEach(() => {
  bridge.invoke.mockReset().mockResolvedValue(undefined);
  bridge.listen.mockReset();
});

describe('Tauri supplies the native side of the shared backend', () => {
  it('passes the Rust command and revision through unchanged and unwraps event payloads', async () => {
    const backend = tauriBackend();
    const off = vi.fn(), receive = vi.fn();
    bridge.listen.mockImplementationOnce(async (_ev, cb) => {
      cb({ event: 'audio-status', id: 1, payload: { recovered: true } });
      return off;
    });
    const dispose = await backend.on('audio-status', receive);
    expect(bridge.listen).toHaveBeenCalledWith('audio-status', expect.any(Function));
    expect(receive).toHaveBeenCalledExactlyOnceWith({ recovered: true });
    expect(dispose).toBe(off);

    const ops = [{ op: 'setBpm' as const, bpm: 105 }];
    await backend.applyOps(ops, { ifRevision: 7 });
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith('apply_ops', { ops, label: null, transient: false, ifRevision: 7 });
  });

  it('parses the state event the app sends as a JSON string, and still takes it as an object (the browser demo)', async () => {
    const backend = tauriBackend();
    const name = 'Mix "final" \\ v2\n— ünïcode';
    const state = { revision: 3, dirty: true, path: 'C:\\Beats\\a "b".synkopa', project: { name, bpm: 128.5, tracks: [] } };
    const receive = vi.fn();
    bridge.listen.mockImplementationOnce(async (_ev, cb) => {
      cb({ event: 'state', id: 1, payload: JSON.stringify(state) });
      cb({ event: 'state', id: 2, payload: state });
      return vi.fn();
    });
    await backend.on('state', receive);
    expect(receive).toHaveBeenCalledTimes(2);
    expect(receive.mock.calls[0][0]).toEqual(state);
    expect(receive.mock.calls[0][0].project.name).toBe(name);
    expect(receive.mock.calls[1][0]).toBe(state);
  });

  it('leaves a string payload of any other event as the string it is', async () => {
    const backend = tauriBackend();
    const receive = vi.fn();
    bridge.listen.mockImplementationOnce(async (_ev, cb) => { cb({ event: 'say', id: 1, payload: '{"not":"parsed"}' }); return vi.fn(); });
    await backend.on('say' as 'state', receive);
    expect(receive).toHaveBeenCalledExactlyOnceWith('{"not":"parsed"}');
  });

  it('keeps archive export and native pickers on the Tauri side', async () => {
    const backend = tauriBackend();
    bridge.invoke.mockResolvedValueOnce('kick.wav').mockResolvedValueOnce({ path: 'Beat.zip' });
    await expect(backend.pickAudioFiles()).resolves.toEqual(['kick.wav']);
    await expect(backend.projectExportZip(7)).resolves.toEqual({ path: 'Beat.zip' });
    expect(bridge.invoke).toHaveBeenNthCalledWith(1, 'plugin:dialog|open', { options: expect.objectContaining({ multiple: true }) });
    expect(bridge.invoke).toHaveBeenNthCalledWith(2, 'project_export_zip', { ifRevision: 7 });
  });

  it('keeps the native Score view and sends the MIDI mapping commands', async () => {
    const backend = tauriBackend();
    const args = { pattern: 1, ch: 2 };
    await backend.staffView(args);
    await backend.midiGetActions();
    await backend.midiLearn(23);
    await backend.midiMonitor(5);
    await backend.armMidiCc(74, 0, 0.5, 3);
    expect(bridge.invoke).toHaveBeenNthCalledWith(1, 'musicxml', { cmd: 'staff_view', args });
    expect(bridge.invoke).toHaveBeenNthCalledWith(2, 'midi_get_actions');
    expect(bridge.invoke).toHaveBeenNthCalledWith(3, 'midi_learn', { token: 23 });
    expect(bridge.invoke).toHaveBeenNthCalledWith(4, 'midi_monitor', { since: 5 });
    expect(bridge.invoke).toHaveBeenNthCalledWith(5, 'midi_arm_cc', { cc: 74, channel: 0, anchor: 0.5, sinceRevision: 3 });
  });

  it('uses the native Channel and retains binary/JSON telemetry decoding', async () => {
    const backend = tauriBackend();
    const frame = vi.fn();
    await backend.subscribeTelemetry(frame);
    const [command, { channel }] = bridge.invoke.mock.calls[0];
    expect(command).toBe('telemetry_subscribe');
    const buf = new Float32Array([0.75, -0.5]).buffer;
    channel.onmessage(buf);
    channel.onmessage(Array.from(new Uint8Array(buf)));
    expect(frame.mock.calls[0][0]).toBe(buf);
    expect(new Float32Array(frame.mock.calls[1][0])).toEqual(new Float32Array(buf));
  });
});
