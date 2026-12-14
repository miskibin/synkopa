// The grid chip (Snap in the Piano roll and the Playlist).
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { describe, expect, it, vi } from 'vitest';
import { createSignal } from '../lib/reactive';
import { settle } from '../test/settle';
import { GridChip, SnapChip } from './EditorBar';

function snap(initial = '1') {
  const [v, setV] = createSignal(initial);
  const onChange = vi.fn((x: string) => setV(x));
  render(() => (
    <GridChip label="Snap" value={v()} onChange={onChange}
      modes={[{ label: 'auto', value: '-1', note: 'now 1/32' }]}
      sections={[{ options: [['1/4', '4'], ['1/8', '2'], ['1/16', '1']] }, { label: 'Triplets', options: [['1/12', String(4 / 3)]] }]}
      implied={v() === '-1' ? '2' : undefined} />
  ));
  const chip = () => screen.getByRole('button', { name: /^Snap/ });
  const cell = (name: string) => screen.getByRole('radio', { name: new RegExp('^' + name) });
  return { onChange, chip, cell };
}

describe('GridChip', () => {
  it('shows the chosen value on the chip and opens every choice as a grid', () => {
    const s = snap();
    expect(s.chip().textContent).toContain('1/16');
    expect(screen.queryByRole('radiogroup')).toBeNull();
    fireEvent.click(s.chip());
    settle();
    expect(screen.getAllByRole('radio')).toHaveLength(5);
    expect(s.cell('1/16').getAttribute('aria-checked')).toBe('true');
    expect(screen.getByText('Triplets')).toBeTruthy();
  });

  it('a pick changes the value once and closes the grid; picking the current value changes nothing', () => {
    const s = snap();
    fireEvent.click(s.chip()); settle();
    fireEvent.click(s.cell('1/8')); settle();
    expect(s.onChange).toHaveBeenCalledWith('2', s.chip());
    expect(screen.queryByRole('radiogroup')).toBeNull();
    fireEvent.click(s.chip()); settle();
    fireEvent.click(s.cell('1/8')); settle();
    expect(s.onChange).toHaveBeenCalledOnce();
  });

  it('auto outlines the grid value it resolves to, with its note', () => {
    const s = snap('-1');
    expect(s.chip().textContent).toContain('auto');
    fireEvent.click(s.chip()); settle();
    expect(s.cell('auto').textContent).toContain('now 1/32');
    expect(s.cell('1/8').classList.contains('implied')).toBe(true);
    expect(s.cell('1/16').classList.contains('implied')).toBe(false);
  });

  it('Esc closes without a change and keeps the key from the editor behind', () => {
    const s = snap();
    const outer = vi.fn();
    document.body.addEventListener('keydown', outer);
    fireEvent.click(s.chip()); settle();
    fireEvent.keyDown(s.cell('1/16'), { key: 'Escape' }); settle();
    expect(screen.queryByRole('radiogroup')).toBeNull();
    expect(s.onChange).not.toHaveBeenCalled();
    expect(outer).not.toHaveBeenCalled();
    document.body.removeEventListener('keydown', outer);
  });

  it('a press outside closes it', () => {
    const s = snap();
    fireEvent.click(s.chip()); settle();
    fireEvent.pointerDown(document.body); settle();
    expect(screen.queryByRole('radiogroup')).toBeNull();
  });
});

it('both Snap controls show the current Auto unit and keep independent choices', () => {
  const [unit, setUnit] = createSignal(1);
  const playlist = vi.fn(), roll = vi.fn();
  const options: [string, number][] = [['1/4', 1], ['1/8', 0.5]];
  const name = (u: number) => options.find(([, v]) => v === u)?.[0];
  render(() => <>
    <SnapChip value={-1} auto={unit()} unitName={name} options={options} triplets={[['1/12', 1 / 3]]} onChange={playlist} />
    <SnapChip value={-1} auto={unit()} unitName={name} options={options} triplets={[['1/12', 1 / 3]]} onChange={roll} />
  </>);
  const chips = screen.getAllByRole('button', { name: /Snap/ });
  for (const chip of chips) {
    setUnit(1);
    fireEvent.click(chip); settle();
    expect(screen.getByRole('radio', { checked: true }).textContent).toContain('1/4');
    setUnit(0.5); settle();
    expect(screen.getByRole('radio', { checked: true }).textContent).toContain('1/8');
    expect(screen.getAllByRole('radio')).toHaveLength(5);
    fireEvent.click(screen.getByRole('radio', { name: '1/8' })); settle();
  }
  expect(playlist).toHaveBeenCalledExactlyOnceWith(0.5, chips[0]);
  expect(roll).toHaveBeenCalledExactlyOnceWith(0.5, chips[1]);
});
