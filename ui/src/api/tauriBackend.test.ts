import { beforeEach, describe, expect, it, vi } from 'vitest';
import { dropPxPerCss, tauriBackend } from './backend';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: bridge.invoke,
  Channel: class { onmessage?: (payload: unknown) => void },
}));
const webview = vi.hoisted(() => ({ drop: undefined as undefined | ((e: { payload: unknown }) => void), setZoom: vi.fn() }));
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ setZoom: webview.setZoom, onDragDropEvent: async (cb: typeof webview.drop) => { webview.drop = cb; return () => {}; } }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: bridge.listen }));

beforeEach(() => {
  bridge.invoke.mockReset().mockResolvedValue(undefined);
  bridge.listen.mockReset();
});

describe('system drop positions', () => {
  it('are physical px only in WebView2; elsewhere only the interface scale is taken out', () => {
    expect(dropPxPerCss('Mozilla/5.0 (Windows NT 10.0; Win64; x64)', 1.5, 1.2)).toBe(1.5);
    expect(dropPxPerCss('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 2, 1)).toBe(1);
    expect(dropPxPerCss('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 2.4, 1.2)).toBe(1.2);
    expect(dropPxPerCss('Mozilla/5.0 (X11; Linux x86_64)', 2, 1)).toBe(1);
    expect(dropPxPerCss('Mozilla/5.0 (Windows NT 10.0)', 0, 1)).toBe(1);
  });
});

describe('a system drop on a scaled Mac', () => {
  it('reaches the app in the page\'s CSS px, whatever the interface scale', async () => {
    vi.stubGlobal('window', { devicePixelRatio: 2.4 });
    vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)' });
    bridge.listen.mockResolvedValue(() => {});
    const backend = tauriBackend(), got = vi.fn();
    await backend.onOsDrop(got);
    webview.drop!({ payload: { type: 'drop', paths: ['/a.wav'], position: { x: 600, y: 300 } } });
    await backend.win!.setZoom!(1.2);
    webview.drop!({ payload: { type: 'drop', paths: ['/a.wav'], position: { x: 600, y: 300 } } });
    await backend.win!.setZoom!(1);
    expect(got.mock.calls.map(([e]) => [e.x, e.y])).toEqual([[600, 300], [500, 250]]);
    vi.unstubAllGlobals();
  });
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

  it('rebuilds whole states from the app\'s state messages, names with quotes and unicode included', async () => {
    const backend = tauriBackend();
    const name = 'Mix "final" \\ v2\n— ünïcode';
    const meta = { revision: 3, dirty: true, path: 'C:\\Beats\\a "b".synkopa' };
    const project = { name, bpm: 128.5, clips: [{ id: 1, start: 0 }, { id: 2, start: 4 }] };
    const receive = vi.fn();
    bridge.listen.mockImplementationOnce(async (_ev, cb) => {
      cb({ event: 'state', id: 1, payload: JSON.stringify({ seq: 1, base: null, meta, project }) });
      cb({ event: 'state', id: 2, payload: JSON.stringify({ seq: 2, base: 1, meta: { ...meta, revision: 4 }, fields: { clips: { ids: [2, 1], put: [{ id: 2, start: 8 }] } }, drop: [] }) });
      return vi.fn();
    });
    await backend.on('state', receive);
    expect(receive).toHaveBeenCalledTimes(2);
    expect(receive.mock.calls[0][0]).toEqual({ ...meta, project });
    expect(receive.mock.calls[0][0].project.name).toBe(name);
    expect(receive.mock.calls[1][0]).toEqual({ ...meta, revision: 4, project: { ...project, clips: [{ id: 2, start: 8 }, { id: 1, start: 0 }] } });
  });

  it('an undo answers with the state its state event carried; before any listener it reads the state', async () => {
    const backend = tauriBackend();
    const whole = { revision: 1, project: { bpm: 120 } };
    bridge.invoke.mockImplementation(async (cmd: string) => cmd === 'get_state' ? whole : cmd === 'undo' ? 1 : undefined);
    await expect(backend.undo()).resolves.toEqual(whole);
    bridge.invoke.mockClear();
    let send!: (payload: string) => void;
    bridge.listen.mockImplementationOnce(async (_ev, cb) => { send = p => cb({ event: 'state', id: 1, payload: p }); return vi.fn(); });
    await backend.on('state', vi.fn());
    send(JSON.stringify({ seq: 1, base: null, meta: { revision: 6 }, project: { bpm: 100 } }));
    bridge.invoke.mockImplementation(async (cmd: string) => cmd === 'undo' ? 7 : undefined);
    const reply = backend.undo();
    await Promise.resolve();
    send(JSON.stringify({ seq: 2, base: 1, meta: { revision: 7 }, fields: { bpm: { v: 90 } }, drop: [] }));
    await expect(reply).resolves.toEqual({ revision: 7, project: { bpm: 90 } });
    expect(bridge.invoke).not.toHaveBeenCalledWith('get_state');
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

  it('reads the Song score natively', async () => {
    await tauriBackend().songScore();
    expect(bridge.invoke).toHaveBeenCalledWith('musicxml', { cmd: 'song_score', args: {} });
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
    // a usual frame: base64 in a JSON string (one hop through Tauri's channel)
    channel.onmessage(btoa(String.fromCharCode(...new Uint8Array(buf))));
    expect(frame.mock.calls[0][0]).toBe(buf);
    expect(new Float32Array(frame.mock.calls[1][0])).toEqual(new Float32Array(buf));
    expect(new Float32Array(frame.mock.calls[2][0])).toEqual(new Float32Array(buf));
  });
});
