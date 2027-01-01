// @vitest-environment jsdom
// Exercise the real automatic What's new path with the mock updater and a desktop-only UI.
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { getBackend } from '../api/backend';
import { initUpdates, showWhatsNew, upd } from '../state/updates';
import { startUsage, usageChoice } from '../state/usage';
import { Updates } from './Updates';

it("an automatic What's new asks once and closing it without an answer stays silent", async () => {
  localStorage.clear();
  localStorage.setItem('wave.mock.version', '0.9.72');
  localStorage.setItem('wave.mock.seen', '0.9.71');
  localStorage.setItem('wave.mock.noauto', '1');
  const send = vi.fn(async () => {});
  vi.stubGlobal('fetch', send);
  // Instantiate the in-browser engine before exposing desktop-only UI, so no native IPC is needed.
  await getBackend();
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  render(() => <Updates />);
  await initUpdates();
  startUsage(upd().current);
  settle();
  expect(upd().newsFrom).toBe('0.9.71');
  expect(screen.getByRole('button', { name: 'Yes, count me in' }).getAttribute('aria-pressed')).toBe('false');
  expect(usageChoice()).toBeNull();
  expect(send).not.toHaveBeenCalled();

  fireEvent.click(document.querySelector<HTMLButtonElement>('.newsx')!);
  await nextTask();
  settle();
  expect(document.querySelector('.newsdlg')).toBeNull();
  expect(usageChoice()).toBeNull();
  expect(send).not.toHaveBeenCalled();
  showWhatsNew(); // the user can read release notes again without being asked again
  settle();
  expect(screen.getByText('Optional launch reports.')).toBeTruthy();
  expect(document.querySelector('.newsdlg .usage')).toBeNull();
});

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });
