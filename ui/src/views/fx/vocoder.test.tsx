import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { mockCatalog } from '../../api/mockData';
import engine from '../../lib/__fixtures__/fx-catalog.json';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { onVocoderPlot, vocoderFrequencies, vocoderGeom, vocoderPointToParams, VocoderViz } from './vocoder';

beforeAll(() => {
  patchCanvasRecording();
});

const fx = (params: Record<string, number> = {}, extra: Partial<Fx> = {}): Fx =>
  ({ id: 1, type: 'vocoder', bypass: false, params, ...extra } as Fx);

const frame = (seq: number, active = true): FxFrame => {
  const m = new Float32Array(32);
  if (active) {
    for (let i = 0; i < 24; i++) m[i] = 0.25 + 0.5 * Math.sin((i / 23) * Math.PI);
    m[24] = 0.7;
    m[25] = 0.65;
    m[26] = 0.8;
  }
  return {
    id: 1, inPeak: active ? 0.6 : 0, outPeak: active ? 0.5 : 0, grDb: 0, meters: m,
    specIn: new Float32Array(128), specOut: new Float32Array(128),
    scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
    xy: new Float32Array(2048), xyN: 0, seq, at: 0,
  };
};

const draw = (f: Fx, live = true) => {
  const v = new VocoderViz();
  if (live) v.update(f, frame(1, true));
  const rec = patchCanvasRecording();
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 760, 210, f);
  return rec;
};

describe('VocoderViz', () => {
  it('maps pointer coordinates inside the plot to Formant (-12..+12 st) and Tilt (-100..+100 %)', () => {
    const g = vocoderGeom(760, 210);
    expect(onVocoderPlot(g.x + 10, g.y + 10, 760, 210)).toBe(true);
    expect(onVocoderPlot(0, 0, 760, 210)).toBe(false);
    const mid = vocoderPointToParams(g.x + g.w / 2, g.y + g.h / 2, 760, 210);
    expect(mid.formant).toBe(0);
    expect(mid.tilt).toBe(0);
    const topRight = vocoderPointToParams(g.x + g.w, g.y, 760, 210);
    expect(topRight.formant).toBe(12);
    expect(topRight.tilt).toBe(100);
  });

  it('draws Filterbank and LPC topology badges, Freeze banner, and missing sidechain prompt', () => {
    const bank = texts(draw(fx({ engine: 0, bands: 2, scale: 0, slope: 0 })));
    expect(bank.some(s => s.includes('24B · ERB · 12 dB'))).toBe(true);
    expect(bank).toContain('V/UV');

    const lpc = texts(draw(fx({ engine: 1, bands: 2 })));
    expect(lpc.some(s => s.includes('LPC-24'))).toBe(true);

    const frozen = texts(draw(fx({ freeze: 1 })));
    expect(frozen).toContain('FROZEN');

    const missingSc = texts(draw(fx({ source: 1 })));
    expect(missingSc).toContain(tr('c.fx.voc.pickScHint'));
  });

  it('holds a repeated live frame and decays only when it becomes stale', () => {
    const v = new VocoderViz(), f = fx(), live = frame(1);
    expect(v.update(f, live, 0)).toBe(true);
    expect(v.update(f, live, 12)).toBe(false);
    expect(v.update(f, live, 121)).toBe(true);
  });

  it('labels low-rate bins below Nyquist and respects both frequency layouts', () => {
    const a = vocoderFrequencies(0, 24, 0, 8000), b = vocoderFrequencies(0, 24, 1, 8000);
    expect(a.every(f => f > 60 && f < 3600)).toBe(true);
    expect(a[8]).not.toBeCloseTo(b[8]);
    expect(vocoderFrequencies(1, 24, 1, 48000).at(-1)).toBeGreaterThan(12000);
  });

  it('matches engine catalog parameters and presets in mockData', () => {
    const mine = mockCatalog();
    const eng = engine as unknown as {
      types: Record<string, { params: { id: string; def: number; min: number; max: number }[] }>;
      presets: Record<string, { name: string; params: Record<string, number> }[]>;
    };
    expect(mine.types.vocoder!.params.map(p => [p.id, p.def, p.min, p.max]))
      .toEqual(eng.types.vocoder.params.map(p => [p.id, p.def, p.min, p.max]));
    expect(mine.presets.vocoder!.map(p => [p.name, p.params]))
      .toEqual(eng.presets.vocoder.map(p => [p.name, p.params]));
  });
});
