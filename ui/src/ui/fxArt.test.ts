// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { FX_ART } from './fxArt';
import { FX_ORDER } from './icons';

describe('effect artwork', () => {
  it('distinguishes all built-in effects including FET', () => {
    expect(new Set(FX_ORDER.map(k => FX_ART[k])).size).toBe(FX_ORDER.length);
  });
  it.each(FX_ORDER)('has scalable, self-contained artwork for %s', kind => {
    const host = document.createElement('span');
    host.innerHTML = FX_ART[kind];
    const svg = host.querySelector('svg');
    expect(svg?.getAttribute('viewBox')).toBe('0 0 24 24');
    expect(svg?.querySelector('path[d]')).toBeTruthy();
    expect(host.querySelector('script, [id], [href]')).toBeNull();
  });
});
