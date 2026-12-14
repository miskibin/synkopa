import { describe, expect, it, vi } from 'vitest';
import { tooSmall, waitForRoom } from './SmallScreen';
import { isMobile } from '../state/mobile';

const size = (w: number, h: number) => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: w });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: h });
};

describe('the demo on a small screen', () => {
  it('fits a phone and a portrait tablet out, a laptop in', () => {
    expect(tooSmall(390, 844)).toBe(true);   // phone
    expect(tooSmall(844, 390)).toBe(true);   // phone, landscape
    expect(tooSmall(768, 1024)).toBe(true);  // tablet, portrait
    expect(tooSmall(1024, 768)).toBe(false); // tablet, landscape
    expect(tooSmall(1366, 640)).toBe(false); // small laptop with browser bars
  });

  it('opens at once on a big screen', async () => {
    size(1440, 900);
    const root = document.createElement('div');
    root.innerHTML = '<i>loading</i>';
    await waitForRoom(root);
    expect(root.innerHTML).toBe('<i>loading</i>');
  });

  it('shows the note on a phone, then opens anyway with the loading bar back', async () => {
    size(390, 844);
    const root = document.createElement('div');
    root.innerHTML = '<i>loading</i>';
    const opened = vi.fn();
    const done = waitForRoom(root, opened);
    expect(root.querySelector('[data-testid="small-screen"]')).not.toBeNull();
    [...root.querySelectorAll('button')].at(-1)!.click();
    await done;
    expect(opened).toHaveBeenCalledWith(true);
    expect(isMobile()).toBe(false); // "open anyway" is still the desktop window, squashed
    expect(root.innerHTML).toBe('<i>loading</i>');
  });

  it('opens the phone view from its own button, with the loading bar back', async () => {
    size(844, 390);
    const root = document.createElement('div');
    root.innerHTML = '<i>loading</i>';
    const opened = vi.fn();
    const done = waitForRoom(root, opened);
    (root.querySelector('[data-testid="show-mobile"]') as HTMLButtonElement).click();
    await done;
    expect(opened).toHaveBeenCalledWith(true, true);
    expect(isMobile()).toBe(true);
    expect(document.documentElement.dataset.mobile).toBeDefined();
    expect(root.innerHTML).toBe('<i>loading</i>');
  });

  it('opens by itself once the window is widened', async () => {
    size(700, 800);
    const root = document.createElement('div');
    const opened = vi.fn();
    const done = waitForRoom(root, opened);
    size(1200, 800);
    window.dispatchEvent(new Event('resize'));
    window.dispatchEvent(new Event('resize'));
    await done;
    expect(opened).toHaveBeenCalledTimes(1);
    expect(opened).toHaveBeenCalledWith(false);
  });
});

describe('sending the link', () => {
  const sendButton = (root: HTMLElement) => root.querySelector('button')!;
  const flush = () => new Promise(r => setTimeout(r, 0));
  const open = () => { size(390, 844); const root = document.createElement('div'); void waitForRoom(root); return root; };

  it('uses the share sheet, and a closed sheet says nothing', async () => {
    const share = vi.fn().mockRejectedValue(Object.assign(new Error('closed'), { name: 'AbortError' }));
    vi.stubGlobal('navigator', { ...navigator, share });
    const root = open();
    sendButton(root).click(); await flush();
    expect(share).toHaveBeenCalledOnce();
    expect(root.querySelector('[role=status]')).toBeNull();
    vi.unstubAllGlobals();
  });

  it('copies the link when sharing is blocked', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { ...navigator, share: vi.fn().mockRejectedValue(new Error('NotAllowedError')), clipboard: { writeText } });
    const root = open();
    sendButton(root).click(); await flush(); await flush();
    expect(writeText).toHaveBeenCalledWith(location.origin + location.pathname);
    expect(root.querySelector('[role=status]')?.textContent).toMatch(/copied/i);
    vi.unstubAllGlobals();
  });

  it('shows the address when the clipboard is blocked too', async () => {
    vi.stubGlobal('navigator', { ...navigator, share: undefined, clipboard: { writeText: vi.fn().mockRejectedValue(new Error('denied')) } });
    const root = open();
    sendButton(root).click(); await flush(); await flush();
    expect(root.querySelector('.smallscreenurl')?.textContent).toBe(location.origin + location.pathname);
    vi.unstubAllGlobals();
  });
});
