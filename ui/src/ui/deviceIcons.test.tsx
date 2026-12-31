import { render } from '@solidjs/testing-library';
import { describe, expect, it } from 'vitest';
import type { Channel } from '../api/types';
import { setPref } from '../state/prefs';
import { channelDevice, DeviceIcon, fxDevice, monogram, pluginGlyph } from './deviceIcons';
import { FXMETA } from './icons';

describe('pluginGlyph', () => {
  it('draws an effect by its VST3 subcategory or LV2 class', () => {
    expect(pluginGlyph('Fx|Delay', false)).toBe(FXMETA.delay.icon);
    expect(pluginGlyph('Fx|EQ', false)).toBe(FXMETA.eq.icon);
    expect(pluginGlyph('Equaliser', false)).toBe(FXMETA.eq.icon);
    expect(pluginGlyph('Fx|Dynamics', false)).toBe(FXMETA.comp.icon);
    expect(pluginGlyph('Limiter', false)).toBe(FXMETA.limit.icon);
    expect(pluginGlyph('Fx|Reverb', false)).toBe(FXMETA.reverb.icon);
  });
  it('falls back to the plain plugin glyph for an effect it cannot place', () => {
    expect(pluginGlyph('Fx', false)).toBe(FXMETA.plugin.icon);
    expect(pluginGlyph(undefined, false)).toBe(FXMETA.plugin.icon);
  });
  it('tells a sampler from a synth, and draws an unknown instrument as a synth', () => {
    const synth = pluginGlyph('Instrument|Synth', true);
    expect(pluginGlyph('Instrument|Sampler', true)).not.toBe(synth);
    expect(pluginGlyph('Instrument|Drum', true)).toBe(pluginGlyph('Instrument|Sampler', true));
    expect(pluginGlyph('Instrument', true)).toBe(synth);
    // an instrument never borrows an effect glyph, even when its category says "Delay"
    expect(pluginGlyph('Instrument|Delay', true)).toBe(synth);
  });
});

describe('monogram', () => {
  it.each([
    ['Valhalla Room', 'VR'], ['Pro-Q 3', 'PQ'], ['Vital 2', 'V2'], ['EchoBoy', 'EB'],
    ['Sitala', 'Si'], ['OTT', 'OT'], ['kontakt', 'Ko'], ['Ü-Filter', 'ÜF'], ['', '?'],
  ])('%s → %s', (name, want) => expect(monogram(name)).toBe(want));
});

const base = { id: 1, name: 'Ch', color: '#fff', vol: 0.8, pan: 0, mute: false, solo: false, insert: null, root: 60 };

describe('channelDevice', () => {
  it('gives built-in instruments their own artwork and a plugin its outline', () => {
    expect(channelDevice({ ...base, kind: 'keys' } as Channel)).toEqual({ t: 'inst', kind: 'keys' });
    expect(channelDevice({ ...base, kind: 'musicbox' } as Channel)).toEqual({ t: 'inst', kind: 'musicbox' });
    expect(channelDevice({ ...base, kind: 'piano' } as Channel)).toEqual({ t: 'inst', kind: 'piano' });
    expect(channelDevice({ ...base, kind: 'choir' } as Channel)).toEqual({ t: 'inst', kind: 'choir' });
    expect(channelDevice({ ...base, kind: 'guitar' } as Channel)).toEqual({ t: 'inst', kind: 'guitar' });
    expect(channelDevice({ ...base, kind: 'flute' } as Channel)).toEqual({ t: 'inst', kind: 'flute' });
    expect(channelDevice({ ...base, kind: 'resonator' } as Channel)).toEqual({ t: 'inst', kind: 'resonator' });
    const plug = { ...base, kind: 'plugin', plugin: { format: 'vst3', path: 'x', cid: 'c', name: 'Kontakt 7', vendor: 'NI' } } as Channel;
    expect(channelDevice(plug)).toMatchObject({ t: 'plugin', instrument: true, name: 'Kontakt 7' });
  });
  it('has no device for a sample channel: it plays a sample', () => {
    expect(channelDevice({ ...base, kind: 'sample', source: 1 } as unknown as Channel)).toBeNull();
  });
});

describe('fxDevice', () => {
  it('keeps a built-in effect, and draws a hosted plugin as a third-party effect', () => {
    expect(fxDevice({ type: 'delay' })).toEqual({ t: 'fx', kind: 'delay' });
    expect(fxDevice({ type: 'plugin', plugin: { format: 'vst3', path: 'x', cid: 'c', name: 'EchoBoy', vendor: 'Soundtoys' } }))
      .toMatchObject({ t: 'plugin', instrument: false, name: 'EchoBoy' });
  });
});

describe('DeviceIcon', () => {
  it('draws a third-party instrument round and an effect square, and switches to initials with the preference', () => {
    setPref('pluginIcons', 'glyph');
    const { container } = render(() => <>
      <DeviceIcon d={{ t: 'plugin', instrument: true, name: 'Vital', category: 'Instrument|Synth' }} size={20} />
      <DeviceIcon d={{ t: 'plugin', instrument: false, name: 'EchoBoy', category: 'Fx|Delay' }} size={20} />
    </>);
    const [inst, fx] = container.querySelectorAll('.devicon.ext');
    expect(inst.classList.contains('inst')).toBe(true);
    expect(fx.classList.contains('fx')).toBe(true);
    expect(fx.querySelector('path')!.getAttribute('d')).toBe(FXMETA.delay.icon);
    setPref('pluginIcons', 'letters');
    expect(fx.textContent).toBe('EB');
    expect(fx.querySelector('svg')).toBeNull();
    setPref('pluginIcons', 'glyph');
  });
  it('puts a built-in instrument on its own plate, untouched by the preference', () => {
    setPref('pluginIcons', 'letters');
    const { container } = render(() => <DeviceIcon d={{ t: 'inst', kind: 'synth' }} size={24} />);
    expect(container.querySelector('.devicon.own .art svg')).not.toBeNull();
    expect(container.textContent!.trim()).toBe('');
    setPref('pluginIcons', 'glyph');
  });
});
