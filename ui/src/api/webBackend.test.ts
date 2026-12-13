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
