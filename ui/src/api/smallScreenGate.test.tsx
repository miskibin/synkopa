// The demo on a phone: nothing that awaits the backend at startup may connect to a server
// engine before the visitor opens the studio (a saved UI scale awaits it).
import { describe, expect, it, vi } from 'vitest';

const webBackend = vi.fn(async () => ({}));
vi.mock('./webBackend', () => ({ engineUrl: () => 'wss://demo.example/engine', webBackend }));

describe('the backend on a small screen', () => {
  it('connects only after Open anyway', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 844 });
    document.body.innerHTML = '<div id="root"><i>loading</i></div>';
    const { getBackend, isWebDemo } = await import('./backend');
    const a = getBackend(), b = getBackend(); // the app and a saved preference, both at startup
    await vi.waitFor(() => expect(document.querySelector('[data-testid="small-screen"]')).not.toBeNull());
    expect(webBackend).not.toHaveBeenCalled();
    [...document.querySelectorAll('#root button')].at(-1)!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await Promise.all([a, b]);
    expect(webBackend).toHaveBeenCalledOnce();
    expect(isWebDemo()).toBe(true);
  });
});
