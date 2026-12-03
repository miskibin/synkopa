import { fireEvent, render, screen } from '@solidjs/testing-library';
import { describe, expect, it, vi } from 'vitest';
import { AudibilityLight } from './AudibilityLight';

function renderLight(master = false) {
  const toggle = vi.fn(), solo = vi.fn(), row = vi.fn();
  render(() => <div onPointerDown={row}>
    <AudibilityLight class="mixled" name="Kick" audible muted={false} solo={false}
      onToggle={toggle} onSolo={master ? undefined : solo} />
  </div>);
  return { button: screen.getByRole('button'), toggle, solo, row };
}

describe('AudibilityLight', () => {
  it('acts once per pointer press and keeps gestures out of the parent row', () => {
    const { button, toggle, solo, row } = renderLight();
    fireEvent.pointerDown(button, { button: 0 });
    fireEvent.click(button, { detail: 1 });
    fireEvent.pointerDown(button, { button: 2 });
    fireEvent.pointerDown(button, { button: 1 });
    fireEvent.pointerDown(button, { button: 0, ctrlKey: true });
    expect(toggle).toHaveBeenCalledOnce();
    expect(solo).toHaveBeenCalledTimes(3);
    expect(row).not.toHaveBeenCalled();
  });

  it('handles keyboard activation and modified keyboard activation', () => {
    const { button, toggle, solo } = renderLight();
    fireEvent.click(button, { detail: 0 });
    fireEvent.click(button, { detail: 0, metaKey: true });
    expect(toggle).toHaveBeenCalledOnce();
    expect(solo).toHaveBeenCalledOnce();
  });

  it('allows the master to toggle without offering solo', () => {
    const { button, toggle, solo } = renderLight(true);
    fireEvent.pointerDown(button, { button: 2 });
    expect(toggle).not.toHaveBeenCalled();
    fireEvent.click(button);
    expect(toggle).toHaveBeenCalledOnce();
    expect(solo).not.toHaveBeenCalled();
  });
});
