// @vitest-environment jsdom
// Settings → MIDI velocity curve: dragging the slider previews, releasing saves to the backend,
// the range inputs clamp and swap like the engine, a struck key shows where it lands, and Reset
// goes back to the keyboard's own velocity.
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { t } from '../lib/i18n';
import type { MockBackend } from '../api/mock';
import type { VelocityCurve } from '../api/types';

let mock: MockBackend;
let midi: typeof import('../state/midi');
let view: typeof import('./VelocityCurveEditor');

const tick = async () => { for (let i = 0; i < 4; i++) { await nextTask(); settle(); } };

beforeAll(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  midi = await import('../state/midi');
  view = await import('./VelocityCurveEditor');
  midi.startMidi();
  await tick();
});

// every test starts from the keyboard's own velocity, whatever the one before it saved
beforeEach(async () => {
  await midi.setMidiVelocity(null);
  await midi.setMidiVelocityCurve({ curve: 0, min: 1, max: 127 });
  await tick();
});

afterEach(() => cleanup());

const errors: string[] = [];
const mount = async () => {
  render(() => <div class="form"><view.VelocityCurveRows run={p => { p.catch(e => errors.push(String(e))); }} /></div>);
  await tick();
};
const slider = () => document.getElementById('vcurve') as HTMLInputElement;
const minIn = () => screen.getByLabelText(t('d.set.vrange.min')) as HTMLInputElement;
const maxIn = () => screen.getByLabelText(t('d.set.vrange.max')) as HTMLInputElement;
const readout = () => screen.getByTestId('vcurve-readout').textContent;

describe('velocity curve rows', () => {
  it('start linear and ask for a key', async () => {
    await mount();
    expect(slider().value).toBe('0');
    expect(minIn().value).toBe('1');
    expect(maxIn().value).toBe('127');
    expect(readout()).toBe(t('d.set.vcurve.play'));
    expect(screen.queryByText(t('d.set.vcurve.reset'))).toBeNull();
  });

  it('a struck key shows its input and output, and the drag previews before it saves', async () => {
    await mount();
    expect(mock.mockMidiKey(60, 40)).toBe(40); // linear: unchanged
    await tick();
    expect(readout()).toBe(t('d.set.vcurve.last', { in: 40, out: 40 }));
    slider().value = '50';
    fireEvent.input(slider());
    await tick();
    expect(readout()).toBe(t('d.set.vcurve.last', { in: 40, out: 71 }));
    expect((await mock.midiStatus()).velocityCurve.curve).toBe(0); // not saved while dragging
    fireEvent.change(slider());
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 50, min: 1, max: 127 });
    expect(midi.midiStatus()?.velocityCurve.curve).toBe(50);
    // the keyboard now plays through the saved curve
    expect(mock.mockMidiKey(62, 64)).toBe(90);
    await tick();
    expect(readout()).toBe(t('d.set.vcurve.last', { in: 64, out: 90 }));
  });

  it('the output range clamps, swaps a reversed pair and resets', async () => {
    await midi.setMidiVelocityCurve({ curve: 50, min: 1, max: 127 });
    await mount();
    minIn().value = '0';
    fireEvent.change(minIn());
    await tick();
    expect(minIn().value).toBe('1');
    maxIn().value = '300';
    fireEvent.change(maxIn());
    await tick();
    expect(maxIn().value).toBe('127');
    minIn().value = '64';
    fireEvent.change(minIn());
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 50, min: 64, max: 127 });
    maxIn().value = '20'; // below the lowest: the engine swaps the pair
    fireEvent.change(maxIn());
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 50, min: 20, max: 64 });
    expect(minIn().value).toBe('20');
    expect(maxIn().value).toBe('64');
    fireEvent.click(screen.getByText(t('d.set.vcurve.reset')));
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 0, min: 1, max: 127 });
    expect(slider().value).toBe('0');
    expect(errors).toEqual([]);
  });

  it('edits made while a save is pending keep each other and land in order', async () => {
    await mount();
    const real = mock.midiSetVelocityCurve.bind(mock);
    const gates: (() => void)[] = [];
    const sent: VelocityCurve[] = [];
    const spy = vi.spyOn(mock, 'midiSetVelocityCurve').mockImplementation(c => {
      sent.push({ ...c });
      return new Promise(res => gates.push(() => res(real(c))));
    });
    slider().value = '30';
    fireEvent.input(slider());
    fireEvent.change(slider());
    minIn().value = '40'; // before the slider's save came back
    fireEvent.change(minIn());
    await tick();
    expect(slider().value).toBe('30'); // the pending slider edit stays on screen
    expect(sent).toEqual([{ curve: 30, min: 1, max: 127 }]); // the second waits for the first
    gates.shift()!();
    await tick();
    // the first save is back but the newer edit is still showing and is sent with the slider value
    expect(slider().value).toBe('30');
    expect(minIn().value).toBe('40');
    expect(sent[1]).toEqual({ curve: 30, min: 40, max: 127 });
    slider().value = '60';
    fireEvent.input(slider());
    gates.shift()!();
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 30, min: 40, max: 127 });
    expect(midi.midiStatus()?.velocityCurve).toEqual({ curve: 30, min: 40, max: 127 });
    expect(slider().value).toBe('60');
    expect(minIn().value).toBe('40');
    spy.mockRestore();
    fireEvent.change(slider());
    await tick();
    expect((await mock.midiStatus()).velocityCurve).toEqual({ curve: 60, min: 40, max: 127 });
  });

  it('double-clicking the slider goes back to linear, and a fixed velocity overrides the curve', async () => {
    await mount();
    await midi.setMidiVelocityCurve({ curve: -40, min: 1, max: 127 });
    await tick();
    fireEvent.dblClick(slider());
    await tick();
    expect((await mock.midiStatus()).velocityCurve.curve).toBe(0);
    await midi.setMidiVelocityCurve({ curve: 80, min: 1, max: 127 });
    await midi.setMidiVelocity(100);
    expect(mock.mockMidiKey(60, 10)).toBe(100);
    await midi.setMidiVelocity(null);
    expect(mock.mockMidiKey(60, 10)).toBeGreaterThan(10);
  });
});
