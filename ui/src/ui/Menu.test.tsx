// The one context menu: items, submenus, rename, and the native-like dismissal (a press outside
// closes it and is swallowed, so the control under the pointer does not also fire).
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { closeMenu, openMenu, openRename, U, type MenuItem } from '../state/ui';
import { settle } from '../test/settle';
import { ContextMenu } from './Menu';

let outside: ReturnType<typeof vi.fn<() => void>>;
let unmount: () => void;
beforeEach(() => {
  outside = vi.fn<() => void>();
  render(() => <button onClick={outside}>Outside</button>);
  unmount = render(() => <ContextMenu />).unmount;
});
afterEach(() => closeMenu());

const items = (act = vi.fn()): MenuItem[] => [
  { t: 'title', label: 'Clip' },
  { t: 'item', label: 'Duplicate', kbd: 'Ctrl+B', act },
  { t: 'item', label: 'Locked', act, disabled: true },
  { t: 'item', label: 'Snap', act, checked: true },
  { t: 'sep' },
  { t: 'sub', label: 'Colour', items: [{ t: 'item', label: 'Red', act }] },
];
/** A real press: pointerdown, pointerup and click (detail 1) on `el`. */
const press = (el: Element) => { fireEvent.pointerDown(el, { button: 0 }); fireEvent.pointerUp(el, { button: 0 }); fireEvent.click(el, { detail: 1 }); };

describe('ContextMenu', () => {
  it('shows its items with roles, shortcuts and check state', () => {
    openMenu(10, 10, items());
    settle();
    expect(screen.getByText('Clip')).toBeTruthy();
    expect(screen.getByRole('menuitem', { name: /Duplicate/ }).textContent).toContain('Ctrl+B');
    expect(screen.getByRole('menuitemcheckbox', { name: /Snap/ }).getAttribute('aria-checked')).toBe('true');
    expect(screen.getByRole('menuitem', { name: /Locked/ }).getAttribute('aria-disabled')).toBe('true');
  });

  it('runs an item and closes', () => {
    const act = vi.fn();
    openMenu(10, 10, items(act));
    fireEvent.click(screen.getByRole('menuitem', { name: /Duplicate/ }));
    settle();
    expect(act).toHaveBeenCalledOnce();
    expect(U.menu).toBeNull();
    expect(screen.queryByText('Clip')).toBeNull();
  });

  it('a disabled item does nothing and keeps the menu open', () => {
    const act = vi.fn();
    openMenu(10, 10, items(act));
    fireEvent.click(screen.getByRole('menuitem', { name: /Locked/ }));
    expect(act).not.toHaveBeenCalled();
    expect(U.menu).not.toBeNull();
  });

  it('a note renders as non-interactive wrapping text, not a menuitem', () => {
    openMenu(10, 10, [
      { t: 'title', label: 'Lookahead' },
      { t: 'item', label: 'Automate', act: vi.fn() },
      { t: 'sep' },
      { t: 'note', label: 'Automating this re-plans the mixer\u2019s delay compensation.' },
    ]);
    settle();
    const note = screen.getByText(/re-plans the mixer/);
    expect(note.className).toContain('mnote');
    expect(note.getAttribute('role')).toBeNull();
    fireEvent.click(note);
    expect(U.menu).not.toBeNull();
  });

  it('hovering a submenu row opens it; its items run like the others', () => {
    const act = vi.fn();
    openMenu(10, 10, items(act));
    fireEvent.pointerEnter(screen.getByText('Colour').closest('button')!);
    settle();
    fireEvent.click(screen.getByRole('menuitem', { name: /Red/ }));
    expect(act).toHaveBeenCalledOnce();
    expect(U.menu).toBeNull();
  });

  it('a submenu with no room on the right opens flush against its row on the left (#731)', () => {
    const rect = (left: number, top: number, width: number, height: number) =>
      ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) }) as DOMRect;
    const spy = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      // the row sits at the window's right edge; a submenu panel is 195 px wide (narrower than the guess that left a gap)
      if (this.matches('button.mi')) return rect(800, 100, 220, 24);
      if (this.matches('.menu.submenu')) return rect(0, 0, 195, 60);
      return rect(0, 0, 220, 200);
    });
    try {
      openMenu(790, 90, items());
      fireEvent.pointerEnter(screen.getByText('Colour').closest('button')!);
      settle();
      const sub = document.querySelector<HTMLElement>('.menu.submenu')!;
      // its right edge meets the row's left edge (+2 px overlap), no gap to cross
      expect(sub.style.left).toBe(800 + 2 - 195 + 'px');
      // under a CSS UI zoom the measured (zoomed) place becomes CSS pixels
      closeMenu();
      document.documentElement.style.setProperty('--ui-zoom', '0.8');
      openMenu(790, 90, items());
      fireEvent.pointerEnter(screen.getByText('Colour').closest('button')!);
      settle();
      expect(document.querySelector<HTMLElement>('.menu.submenu')!.style.left).toBe((800 + 2 - 195) / 0.8 + 'px');
    } finally {
      document.documentElement.style.removeProperty('--ui-zoom');
      spy.mockRestore();
    }
  });

  it('a press outside closes it and is swallowed: the control under it does not fire', () => {
    openMenu(10, 10, items());
    press(screen.getByText('Outside'));
    settle();
    expect(U.menu).toBeNull();
    expect(outside).not.toHaveBeenCalled();
    // the next press is an ordinary one again
    press(screen.getByText('Outside'));
    expect(outside).toHaveBeenCalledOnce();
  });

  it('a right-click outside closes it and opens the menu of what was clicked, in one click', () => {
    const down = vi.fn(), menu = vi.fn((e: MouseEvent) => e.preventDefault());
    render(() => <div onPointerDown={down} onContextMenu={menu}>Row</div>);
    openMenu(10, 10, items());
    const row = screen.getByText('Row');
    fireEvent.pointerDown(row, { button: 2 });
    fireEvent.pointerUp(row, { button: 2 });
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
    row.dispatchEvent(ev);
    settle();
    expect(down).not.toHaveBeenCalled(); // the press stays swallowed (a right-press may delete)
    expect(menu).toHaveBeenCalledOnce();
    expect(U.menu).toBeNull();
  });

  it('a right-click outside on something without a menu still blocks the native one', () => {
    openMenu(10, 10, items());
    const el = screen.getByText('Outside');
    fireEvent.pointerDown(el, { button: 2 });
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
    el.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(U.menu).toBeNull();
  });

  it('a keyboard click (Enter on the focused control) is never swallowed', () => {
    openMenu(10, 10, items());
    fireEvent.pointerDown(screen.getByText('Outside'), { button: 0 });
    fireEvent.click(screen.getByText('Outside'), { detail: 0 });
    expect(outside).toHaveBeenCalledOnce();
  });

  it('a press inside the menu keeps it open', () => {
    openMenu(10, 10, items());
    fireEvent.pointerDown(screen.getByText('Clip'), { button: 0 });
    expect(U.menu).not.toBeNull();
  });

  it('removes its document listeners when unmounted', () => {
    unmount();
    openMenu(10, 10, items());
    press(screen.getByText('Outside'));
    expect(outside).toHaveBeenCalledOnce(); // nothing dismissed or swallowed it
    expect(U.menu).not.toBeNull();
  });

  it('navigates nested marker submenus and activates colour swatches and reset via keyboard', async () => {
    const pick = vi.fn();
    const clear = vi.fn();
    openMenu(10, 10, [
      { t: 'sub', label: 'Markers', items: [
        { t: 'sub', label: 'Hook · 9.1', items: [
          { t: 'item', label: 'Rename…', act: vi.fn() },
          { t: 'swatches', current: '#4F8EF7', pick, clear },
        ] },
      ] },
    ]);
    settle();
    const markers = screen.getByRole('menuitem', { name: /Markers/ });
    markers.focus();
    fireEvent.keyDown(markers, { key: 'ArrowRight' });
    settle();
    const hook = screen.getByRole('menuitem', { name: /Hook/ });
    fireEvent.keyDown(hook, { key: 'ArrowRight' });
    settle();
    // uppercase current hex is reflected as pressed and normalized for <input type="color">
    const currentBtn = screen.getByRole('button', { name: /#4f8ef7/i });
    expect(currentBtn.getAttribute('aria-pressed')).toBe('true');
    const clearBtn = screen.getByRole('button', { name: /Default color/i });
    fireEvent.click(clearBtn, { detail: 0 });
    settle();
    expect(clear).toHaveBeenCalledOnce();
    expect(U.menu).toBeNull();

    // open again, expand palette, check lowercase <input type="color"> value and pick another swatch
    openMenu(10, 10, [{ t: 'swatches', current: '#4F8EF7', pick, clear }]);
    settle();
    fireEvent.click(screen.getByRole('button', { name: /More colors/i }));
    settle();
    const input = document.querySelector<HTMLInputElement>('input[type="color"]')!;
    expect(input.value).toBe('#4f8ef7');
    fireEvent.click(screen.getByRole('button', { name: /#e0a44a/i }), { detail: 0 });
    settle();
    expect(pick).toHaveBeenCalledWith('#e0a44a');
    expect(U.menu).toBeNull();
  });
});

describe('rename', () => {
  it('Enter keeps the typed name (trimmed); Escape drops it', async () => {
    const done = vi.fn();
    openRename(10, 10, 'Old', done, 'Rename');
    const input = (await screen.findByDisplayValue('Old')) as HTMLInputElement;
    input.value = '  New name ';
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(done).toHaveBeenCalledWith('New name');
    expect(U.menu).toBeNull();
    openRename(10, 10, 'Old', done, 'Rename');
    const again = (await screen.findByDisplayValue('Old')) as HTMLInputElement;
    again.value = 'Other';
    fireEvent.keyDown(again, { key: 'Escape' });
    expect(done).toHaveBeenCalledTimes(1);
    expect(U.menu).toBeNull();
  });

  it('an empty name is not applied', async () => {
    const done = vi.fn();
    openRename(10, 10, 'Old', done);
    const input = (await screen.findByDisplayValue('Old')) as HTMLInputElement;
    input.value = '   ';
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(done).not.toHaveBeenCalled();
  });
});
