import { describe, expect, it, vi } from 'vitest';

describe('engineUrlFrom', () => {
  it('turns a site path into a WebSocket URL on the same host', async () => {
    vi.stubGlobal('location', { protocol: 'https:', host: 'demo.example', search: '' });
    const { engineUrlFrom } = await import('./webBackend');
    expect(engineUrlFrom('/engine')).toBe('wss://demo.example/engine');
    expect(engineUrlFrom('ws://127.0.0.1:8787')).toBe('ws://127.0.0.1:8787');
    expect(engineUrlFrom(undefined)).toBeNull();
    vi.unstubAllGlobals();
  });

  it('ignores ?engine= outside development builds', async () => {
    vi.stubGlobal('location', { protocol: 'https:', host: 'demo.example', search: '?engine=wss://elsewhere.example' });
    vi.stubEnv('DEV', false);
    vi.stubEnv('VITE_ENGINE_URL', '/engine');
    vi.resetModules();
    const { engineUrl } = await import('./webBackend');
    expect(engineUrl()).toBe('wss://demo.example/engine');
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });
});

it('a visitor from when the demo called itself 0.4.0 is neither new nor behind', async () => {
  const kept = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => { kept.set(k, v); } });
  const { seenRelease } = await import('./webBackend');
  expect(seenRelease('0.9.66')).toBeNull(); // a first visit stays one
  kept.set('synkopa.web.seenVersion', '0.4.0');
  expect(seenRelease('0.9.66')).toBe('0.9.66');
  expect(seenRelease('0.9.67')).toBe('0.9.66'); // the next release's notes are shown
  vi.unstubAllGlobals();
});

describe('web download names', () => {
  it.each([
    ['Żółć - take 2.synkopa • — Synkopa', 'Żółć - take 2'],
    ['Lato — noc.ZIP — Synkopa', 'Lato — noc'],
    ['Song.synkopa — Synkopa', 'Song'],
    ['ビート.v2 — Synkopa', 'ビート.v2'],
    ['...?.zip — Synkopa', 'Song'],
  ])('uses the project name from %s only once', async (title, stem) => {
    const { downloadStem } = await import('./webBackend');
    expect(downloadStem(title)).toBe(stem);
  });
});

it('queues burst requests in order, releases failed jobs and lets transport through', async () => {
  const { webJobs } = await import('./webBackend');
  const run = webJobs();
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const started: number[] = [];
  const jobs = Array.from({ length: 6 }, (_, i) => run('source_peaks', async () => {
    started.push(i);
    if (i === 0) throw new Error('missing source');
    if (i < 4) await gate;
    return i;
  }));
  expect(started).toEqual([0, 1, 2, 3]);
  const play = vi.fn(async () => true);
  void run('transport_play', play);
  void run('transport_stop', play);
  expect(play).toHaveBeenCalledTimes(2);
  await expect(jobs[0]).rejects.toThrow('missing source');
  await expect(Promise.all(jobs.slice(4))).resolves.toEqual([4, 5]);
  expect(started).toEqual([0, 1, 2, 3, 4, 5]);
  release();
  await Promise.all(jobs.slice(1));
});

describe('files from the engine', () => {
  it('takes the report and the file apart', async () => {
    const { unpackFile } = await import('./webBackend');
    const report = new TextEncoder().encode('{"notes":3}');
    const buf = new Uint8Array([report.length, 0, 0, 0, ...report, 1, 2, 3]).buffer;
    const r = unpackFile<{ notes: number }>(buf);
    expect(r.report.notes).toBe(3);
    expect([...r.file]).toEqual([1, 2, 3]);
  });
});

describe('presets kept in the browser', () => {
  it('keeps another tab’s presets, drops the removed one and follows a rename', async () => {
    const { mergeUserFiles } = await import('./webBackend');
    const kept = { fxChains: { Vocal: 'old', Drums: 'd' }, templates: { Start: 's' } };
    expect(mergeUserFiles(kept, { fxChains: { vocal: 'new' }, templates: {} }))
      .toEqual({ fxChains: { Drums: 'd', vocal: 'new' }, templates: { Start: 's' } });
    expect(mergeUserFiles(kept, { fxChains: { Lead: 'old' }, templates: {} }, { kind: 'fxChains', name: 'Vocal' }).fxChains)
      .toEqual({ Drums: 'd', Lead: 'old' });
    expect(mergeUserFiles(undefined, { fxChains: {}, templates: {} })).toEqual({ fxChains: {}, templates: {} });
  });
});

it('relinks the only match of a folder, offers several and reports the rest', async () => {
  const { searchFolder } = await import('./webBackend');
  const files = ['Kick.wav', 'loop.wav', 'loop.wav', 'other.wav'].map(n => new File(['x'], n));
  const missing = [{ id: 1, path: 'C:\\Old\\kick.wav' }, { id: 2, path: '/old/loop.wav' }, { id: 3, path: '/old/gone.wav' }];
  let n = 0;
  const r = await searchFolder(files, missing, f => `browser:${++n}/${f.name}`,
    async items => items.map(i => ({ ...i, error: null, lengthDiffers: false })));
  expect(r.relinked.map(x => [x.sourceId, x.path])).toEqual([[1, 'browser:1/Kick.wav']]);
  expect(r.candidates[2]).toHaveLength(2);
  expect(r.notFound).toEqual([3]);
});

it('says a refused command in the visitor’s language and leaves other errors alone', async () => {
  const { engineError } = await import('./webBackend');
  const { t } = await import('../lib/i18n');
  expect(engineError('stems_model_install is not available in the browser demo: download Synkopa for it').message).toBe(t('d.web.desktopOnly'));
  expect(engineError('no pattern 4').message).toBe('no pattern 4');
});

it('puts a reply sent in pieces back together, also between other replies', async () => {
  const sent: { id: number; cmd: string }[] = [];
  class Socket {
    static OPEN = 1;
    readyState = 1; binaryType = ''; onmessage: ((m: { data: unknown }) => void) | null = null; onclose = null; onerror = null;
    constructor() { sockets.push(this); setTimeout(() => this.say({ event: 'ready', payload: null })); }
    say(m: unknown) { this.onmessage?.({ data: typeof m === 'object' && !(m instanceof ArrayBuffer) ? JSON.stringify(m) : m }); }
    send(m: string) { sent.push(JSON.parse(m)); }
  }
  const sockets: Socket[] = [];
  vi.stubGlobal('WebSocket', Socket);
  vi.stubGlobal('window', { addEventListener: () => {} });
  const { webBackend } = await import('./webBackend');
  const be = await webBackend('ws://test');
  const piece = (tag: number, id: number, floats: number[]) => {
    const b = new ArrayBuffer(5 + floats.length * 4), v = new DataView(b);
    v.setUint8(0, tag); v.setUint32(1, id, true);
    floats.forEach((x, i) => v.setFloat32(5 + i * 4, x, true));
    return b;
  };
  const a = be.sourcePeaks(1), b = be.sourcePeaks(2);
  await vi.waitFor(() => expect(sent.filter(m => m.cmd === 'source_peaks')).toHaveLength(2));
  const [ia, ib] = sent.filter(m => m.cmd === 'source_peaks').map(m => m.id);
  const s = sockets[0];
  s.say(piece(4, ia, [1, 2])); s.say(piece(3, ib, [9])); s.say(piece(4, ia, [3])); s.say(piece(3, ia, [4]));
  expect([...await a]).toEqual([1, 2, 3, 4]);
  expect([...await b]).toEqual([9]);
  vi.unstubAllGlobals();
}, 30_000); // loads the whole mock, slow on a busy machine

describe('the pace of telemetry', () => {
  const play = async (arrivals: [at: number, arrives: number][]) => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] });
    const { framePacer } = await import('./webBackend');
    const shown: [number, number][] = [], pace = framePacer(b => { shown.push([new Uint32Array(b)[0], performance.now() - t0]); }, 70), t0 = performance.now();
    for (const [at, arrives] of arrivals) { await vi.advanceTimersByTimeAsync(arrives - (performance.now() - t0)); pace(at, new Uint32Array([at]).buffer); }
    await vi.advanceTimersByTimeAsync(500);
    vi.useRealTimers();
    return shown;
  };

  it('evens out bursts and keeps every frame in order', async () => {
    // a frame every 16 ms, 20 ms on the way, and one hold-up of 60 ms that lets five go at once
    const sent = Array.from({ length: 40 }, (_, i): [number, number] => [i * 16, i * 16 + 20]);
    for (let i = 10; i < 14; i++) sent[i][1] = sent[14][1];
    const shown = await play(sent), gaps = shown.slice(1).map((x, i) => x[1] - shown[i][1]);
    expect(shown.map(x => x[0])).toEqual(sent.map(x => x[0]));
    expect(Math.max(...gaps)).toBeLessThanOrEqual(20);
    expect(shown.at(-1)![1] - sent.at(-1)![1]).toBeLessThanOrEqual(75);
  });

  it('follows a server clock that starts over after a pause', async () => {
    const shown = await play([[90_000, 0], [90_016, 16], [5, 3000], [21, 3016]]);
    expect(shown.map(x => x[0])).toEqual([90_000, 90_016, 5, 21]);
    expect(shown[3][1]).toBeLessThan(3100);
  });
});
