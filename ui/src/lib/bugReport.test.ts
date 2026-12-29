import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Project } from '../api/types';
import { fitsLink, keepError, projectText, recentErrors, rememberCrash, reportTitle, sendReport, systemText, withoutHome, within, type SystemFacts } from './bugReport';

const facts = (f: Partial<SystemFacts> = {}): SystemFacts => ({
  version: '1.2.3', os: 'Windows 15.0', language: 'pl', cores: 8, screen: 'Window 1600×900 at 1x', browser: 'UA',
  engineMs: 12.4, waitingEdits: 0, audio: null, midi: null, cpu: 0.21, underruns: 3, errors: [], ...f,
});
afterEach(() => { vi.unstubAllGlobals(); });

describe('bug report', () => {
  it('says that the engine is stuck, and how many edits wait for it', () => {
    expect(systemText(facts())).toContain('Engine answered in 12 ms');
    const s = systemText(facts({ engineMs: null, waitingEdits: 4 }));
    expect(s).toContain('The engine did not answer');
    expect(s).toContain('Edits still waiting for the engine: 4');
  });

  it('never carries the user\'s name in a path', () => {
    expect(withoutHome('C:\\Users\\Ann Lee\\Music\\a.wav /home/ann/x /Users/ann/y')).toBe('~\\Music\\a.wav ~/x ~/y');
    expect(systemText(facts({ errors: ['no C:\\Users\\Ann\\a.dll'] }))).not.toMatch(/ann/i);
  });

  it('describes the project by its shape, without names, paths or lyrics', () => {
    const p = {
      bpm: 120, tracks: [{}, {}], clips: [{}], patterns: [{ name: 'Secret verse' }], sources: [{ path: '/home/ann/secret.wav' }],
      meta: { title: 'Secret' }, inserts: [{ name: 'Secret bus', fx: [{ type: 'eq' }, { type: 'eq' }, { type: 'plugin', plugin: { name: 'Serum FX', format: 'vst3' } }] }],
      channels: [{ id: 1, name: 'Secret', kind: 'keys', keys: { instrument: 'electric-bass' } }, { id: 2, name: 'x', kind: 'synth' }],
    } as unknown as Project;
    const s = projectText(p, { selected: p.channels![0], playing: 'Stopped' });
    expect(s).toContain('120 BPM · 2 tracks · 1 clips');
    expect(s).toContain('keys: electric-bass, synth');
    expect(s).toContain('eq ×2, Serum FX (VST3)');
    expect(s).toContain('Selected channel: keys: electric-bass');
    expect(s).not.toMatch(/secret/i);
  });

  it('titles the issue with the first line, cut at a word', () => {
    expect(reportTitle('  Bass plays as a piano\nand more')).toBe('Bass plays as a piano');
    const long = reportTitle('word '.repeat(40));
    expect(long.length).toBeLessThanOrEqual(80);
    expect(long).toMatch(/word…$/);
  });

  it('gives up on an answer that never comes, or that fails', async () => {
    expect(await within(new Promise(() => {}), 5)).toBeUndefined();
    expect(await within(Promise.reject(new Error('x')), 50)).toBeUndefined();
    expect(await within(Promise.resolve(7), 50)).toBe(7);
  });

  it('keeps the last five errors', () => {
    for (let i = 0; i < 8; i++) keepError(new Error('e' + i));
    expect(recentErrors()).toEqual(['e3', 'e4', 'e5', 'e6', 'e7'].map(e => 'Error: ' + e));
  });

  it('measures the link as the browser encodes it', () => {
    expect(fitsLink('a'.repeat(5000))).toBe(true);
    expect(fitsLink('ż'.repeat(1500))).toBe(false);
  });

  it('sends a request that needs no preflight and passes on why it was refused', async () => {
    const fetch = vi.fn(async (_u: string, _i: RequestInit) => new Response('{"number":7}'));
    vi.stubGlobal('fetch', fetch);
    expect(await sendReport({ text: 'Hello\nthere', details: 'd', image: 'data:image/jpeg;base64,QUJD' })).toBe(7);
    const init = fetch.mock.calls[0][1];
    expect(init.headers).toEqual({ 'Content-Type': 'text/plain' });
    expect(JSON.parse(init.body as string)).toEqual({ title: 'Hello', text: 'Hello\nthere', details: 'd', image: 'QUJD' });
    vi.stubGlobal('fetch', async () => new Response('{"error":"too many reports"}', { status: 429 }));
    await expect(sendReport({ text: 'x', details: '', image: null })).rejects.toThrow('too many reports');
    vi.stubGlobal('fetch', async () => new Response('<html>', { status: 502 }));
    await expect(sendReport({ text: 'x', details: '', image: null })).rejects.toThrow('HTTP 502');
  });
});

it('separates input failure from output failure and requested driver from active driver', () => {
  const report = systemText(facts({
    audio: {
      running: true, host: 'requested', actualHost: 'active', actualBuffer: 128, actualRate: 48000,
      inputError: 'permission denied', error: 'output lost', inputChannels: 0, inputUnderruns: 7, inputOverruns: 3, restarts: 2,
    } as NonNullable<SystemFacts['audio']>,
    recording: { audio: false, notes: true, monitor: false, active: false, input: null },
  }));
  expect(report).toContain('Audio: running · active');
  expect(report).toContain('requested driver: requested');
  expect(report).toContain('Input error: permission denied');
  expect(report).toContain('Audio error: output lost');
  expect(report).toContain('underruns: 7 · overruns: 3');
  expect(report).toContain('Record filter: audio off, notes on');
  expect(report).toContain('last input meter: unknown');
});

it('retains the startup evidence after recovery clears the marker, without the new build or the old project path', () => {
  const r = rememberCrash('- Synkopa NEW\n- Crash: abort\n- Crashed in: `/tmp/.mount_App/lib/libx.so`\n  - `/usr/lib/liby.so`\n- While opening a project: `Private song.synkopa`');
  expect(r).toContain('`libx.so` (bundled)');
  expect(r).toContain('`liby.so` (system)');
  expect(r).not.toMatch(/NEW|tmp|Private|synkopa|usr/);
  expect(rememberCrash(null)).toBe(r);
});
