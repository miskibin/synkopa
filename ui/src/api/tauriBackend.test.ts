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

  it('keeps archive export and native pickers on the Tauri side', async () => {
    const backend = tauriBackend();
    bridge.invoke.mockResolvedValueOnce('kick.wav').mockResolvedValueOnce({ path: 'Beat.zip' });
    await expect(backend.pickAudioFiles()).resolves.toEqual(['kick.wav']);
    await expect(backend.projectExportZip(7)).resolves.toEqual({ path: 'Beat.zip' });
    expect(bridge.invoke).toHaveBeenNthCalledWith(1, 'plugin:dialog|open', { options: expect.objectContaining({ multiple: true }) });
    expect(bridge.invoke).toHaveBeenNthCalledWith(2, 'project_export_zip', { ifRevision: 7 });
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
