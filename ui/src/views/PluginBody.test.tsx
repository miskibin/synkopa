// A hosted plugin's grouped parameter surface (PluginBody).
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PluginParam } from '../api/types';
import { settle } from '../test/settle';
import { resetDblCheck, resetKnobClick } from '../ui/drag';

const params: PluginParam[] = [
  { id: 0, name: 'Drive', value: 0.2, def: 0.5, display: '20 %' },
  { id: 1, name: 'Tone', value: 0.7, def: 0.5, display: '70 %' },
  { id: 2, name: 'Bypass', value: 0, def: 0, display: 'Off', toggle: true },
];
const fake = {
  // a fresh object per parameter on every call, like the engine's reply
  pluginParams: vi.fn(async () => structuredClone(params)),
  pluginSetParam: vi.fn(async (_fx: number, id: number, v: number) => {
    const p = params.find(x => x.id === id)!;
    p.value = v;
    p.display = p.toggle ? (v >= 0.5 ? 'On' : 'Off') : (v * 100).toFixed(0) + ' %';
  }),
  appInfo: vi.fn(async () => ({ pluginEditors: true })),
  pluginIsolation: vi.fn(async () => false),
};
vi.mock('../api/backend', async orig => ({ ...(await orig<typeof import('../api/backend')>()), be: () => fake }));
// automation capture (the record filter's automation, armed while the song plays): a drag records an envelope
const capture = vi.hoisted(() => ({ armed: false, moves: [] as number[], ended: 0 }));
vi.mock('../state/automation', async orig => ({
  ...(await orig<typeof import('../state/automation')>()),
  captureArmed: () => capture.armed,
  autoTweak: () => ({ move: (v: number) => capture.moves.push(v), end: () => { capture.ended++; } }),
}));

const { PluginBody } = await import('./FxWindow');

const knobCell = (name: string) => screen.getByRole('slider', { name }) as HTMLElement;
const dialOf = (name: string) => knobCell(name).querySelector('.dial') as HTMLElement;

beforeEach(async () => {
  resetDblCheck();
  resetKnobClick();
  params[0].value = 0.2; params[0].display = '20 %';
  params[1].value = 0.7; params[1].display = '70 %';
  params[2].value = 0; params[2].display = 'Off';
  fake.pluginParams.mockClear(); fake.pluginSetParam.mockClear();
  capture.armed = false; capture.moves = []; capture.ended = 0;
  render(() => <PluginBody id={7} />);
  await vi.waitFor(() => expect(screen.getAllByRole('slider')).toHaveLength(2));
});

describe('PluginBody', () => {
  it('keeps the knob being dragged in the page while its value changes', () => {
    const el = knobCell('Drive'), other = knobCell('Tone'), dial = dialOf('Drive');
    // 150 px vertical travel = full 0..1 range (from 0.2: -15px → 0.3, -60px → 0.6, -105px → 0.9)
    fireEvent.pointerDown(dial, { button: 0, clientY: 200 });
    fireEvent.pointerMove(window, { clientY: 185 });
    settle();
    expect(el.isConnected).toBe(true);
    expect(knobCell('Drive')).toBe(el);
    fireEvent.pointerMove(window, { clientY: 140 });
    fireEvent.pointerMove(window, { clientY: 95 });
    settle();
    fireEvent.pointerUp(window, {});
    expect(knobCell('Drive')).toBe(el);
    expect(knobCell('Tone')).toBe(other);
    expect(fake.pluginSetParam.mock.calls.map(c => Number(c[2].toFixed(2)))).toEqual([0.3, 0.6, 0.9]);
    expect(el.getAttribute('aria-valuenow')).toBe('0.9');
  });

  it('follows the engine on a refresh without rebuilding the controls', async () => {
    const el = knobCell('Drive'), sw = screen.getByRole('switch', { name: 'Bypass' });
    fireEvent.pointerDown(dialOf('Drive'), { button: 0, clientY: 200 });
    fireEvent.pointerMove(window, { clientY: 170 }); // +0.2 → 0.4
    fireEvent.pointerUp(window, {});
    settle();
    await vi.waitFor(() => expect(fake.pluginParams.mock.calls.length).toBeGreaterThan(1), { timeout: 2000 });
    await vi.waitFor(() => expect(screen.getByText('40 %')).toBeTruthy());
    expect(knobCell('Drive')).toBe(el);
    expect(screen.getByRole('switch', { name: 'Bypass' })).toBe(sw);
    expect(el.getAttribute('aria-valuenow')).toBe('0.4');
  });

  it('a capture drag records the envelope and keeps its value over a refresh', async () => {
    capture.armed = true;
    const el = knobCell('Drive'), dial = dialOf('Drive');
    fireEvent.pointerDown(dial, { button: 0, clientY: 200 });
    fireEvent.pointerMove(window, { clientY: 140 }); // +0.4 → 0.6
    fireEvent.pointerMove(window, { clientY: 125 }); // +0.1 → 0.7
    settle();
    expect(capture.moves.map(v => Number(v.toFixed(2))), 'the envelope gets the drag').toEqual([0.6, 0.7]);
    expect(fake.pluginSetParam, 'the static value is not written while capturing').not.toHaveBeenCalled();
    // a refresh mid-drag (triggered by toggling Bypass) brings the engine's 0.2 for Drive
    fireEvent.click(screen.getByRole('switch', { name: 'Bypass' }));
    const calls = fake.pluginParams.mock.calls.length;
    await vi.waitFor(() => expect(fake.pluginParams.mock.calls.length).toBeGreaterThan(calls), { timeout: 2000 });
    settle();
    expect(knobCell('Drive')).toBe(el);
    expect(el.getAttribute('aria-valuenow'), 'the knob stays under the pointer').toBe('0.7');
    fireEvent.pointerUp(window, {});
    expect(capture.ended, 'the release closes the capture').toBe(1);
  });

  it('switches between Knobs and List view and filters edited parameters', async () => {
    expect(screen.getByRole('switch', { name: 'Bypass' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'List' }));
    settle();
    expect(document.querySelectorAll('.pbody-barctrl')).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: 'Knobs' }));
    settle();
    expect(document.querySelectorAll('.pbody-knobcell')).toHaveLength(2);
    // Drive (0.2 vs 0.5) and Tone (0.7 vs 0.5) are edited; Bypass (0 vs 0) is not
    fireEvent.click(screen.getByRole('button', { name: /Edited/ }));
    settle();
    expect(screen.getAllByRole('slider')).toHaveLength(2);
    expect(screen.queryByRole('switch', { name: 'Bypass' })).toBeNull();
  });
});
