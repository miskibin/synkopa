// Pitch Correct, drawn like a hardware tuner: which frames the meter reacts to, what it holds
// between phrases, and what a user reads (target note, cents, key ribbon, BYPASS).
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { hzToMidi, scaleMask } from '../../lib/pitch';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { TuneViz, displayedTune, tuneMask, tuneNextMask } from './tune';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} roundRect() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'tune', bypass, params, name: 'Pitch Correct' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array): FxFrame => ({
  id: 1, inPeak: 0.5, outPeak: 0.4, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

/** A voiced frame singing `hz`, heard `inC` cents off, corrected `corr` cents, confidence c. */
const sung = (seq: number, hz: number, inC = 20, corr = -15, conf = 1) => {
  const m = new Float32Array(6);
  m[0] = hz; m[1] = hz * Math.pow(2, -inC / 1200); m[2] = hz; m[3] = conf; m[4] = inC; m[5] = corr;
  return frame(seq, m);
};

const draw = (steps: Array<[FxFrame, number]>, params: Record<string, number> = {}, bypass = false, width = 600) => {
  const v = new TuneViz();
  steps.forEach(([a, now]) => v.update(fx(bypass, params), a, now));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  g.measureText = text => ({ width: text.length * 6 } as TextMetrics);
  v.draw(g, width, 240, fx(bypass, params), null, { selBand: null, fxId: 1, now: 1000 });
  return ctx;
};

describe('TuneViz.update', () => {
  it('reacts to a new voiced frame, and not to the same seq twice', () => {
    const v = new TuneViz();
    expect(v.update(fx(), sung(1, 440), 1000)).toBe(true);
    // the same seq is ignored even when the pitch under it changed: the kept target stays 440's
    expect(v.update(fx(), sung(1, 550), 1100)).toBe(true); // held live for 250 ms, so still redrawing
    expect((v as unknown as { target: number }).target).toBe(Math.round(hzToMidi(440)));
    // the new pitch only lands with a new seq
    expect(v.update(fx(), sung(2, 550), 1150)).toBe(true);
    expect((v as unknown as { target: number }).target).toBe(Math.round(hzToMidi(550)));
    expect(v.update(fx(), null, 1200)).toBe(true);
  });
  it('holds the last note briefly after a phrase, then sends everything home', () => {
    const v = new TuneViz();
    v.update(fx(), sung(1, 440), 1000);
    expect(v.update(fx(), null, 1200)).toBe(true); // still inside the 250 ms hold
    const s = v as unknown as { inC: number; corrC: number; conf: number; target: number };
    expect(s.inC).toBe(20);
    expect(s.target).toBe(Math.round(hzToMidi(440)));
    expect(v.update(fx(), null, 1400)).toBe(false); // past the hold: needles home, nothing moves
    expect(s.inC).toBe(0);
    expect(s.conf).toBe(0);
  });
  it('ignores unvoiced frames but keeps the last target', () => {
    const v = new TuneViz();
    v.update(fx(), sung(1, 440), 1000);
    const target = (v as unknown as { target: number }).target;
    const silent = new Float32Array(6); // m[0] = 0: nothing detected
    v.update(fx(), frame(2, silent), 1100);
    expect((v as unknown as { target: number }).target).toBe(target);
  });
  it('clamps the shown offsets to ±100 cents and the confidence to 0..1', () => {
    const v = new TuneViz();
    v.update(fx(), sung(1, 220, 500, 300, 4), 1000);
    const s = v as unknown as { inC: number; corrC: number; conf: number };
    expect(s.inC).toBe(100);
    expect(s.corrC).toBe(-100);
    expect(s.conf).toBe(1);
  });
});

describe('TuneViz.draw', () => {
  it('reads the sung note with its octave and the input frequency', () => {
    const t = texts(draw([[sung(1, 440, 20, 15, 1), 1000], [sung(2, 440, 20, 15, 1), 1100]]));
    expect(t).toContain(tr('c.viz.targetNote'));
    expect(t).toContain('A'); // hzToMidi(440) = 69 → A4
    expect(t).toContain('4');
    expect(t.some(s => s.includes('440.0 Hz'))).toBe(true);
    expect(t).toContain(tr('c.viz.correctionCaps'));
    expect(t).toContain('−15 c');
  });
  it('shows an empty dial before anything is sung, in any language’s quiet word', () => {
    const t = texts(draw([]));
    expect(t).toContain('—');
    expect(t).toContain(tr('a.ex.silence'));
    expect(t).toContain('TRACKING');
  });
  it('writes BYPASS instead of the correction when the effect is off', () => {
    const t = texts(draw([[sung(1, 440, 20, 15, 1), 1000], [sung(2, 440, 20, 15, 1), 1100]], {}, true));
    expect(t).toContain('BYPASS');
    expect(t).not.toContain('−15 c');
  });
  it('names the key and scale, and lights the twelve-note ribbon from the key root', () => {
    const t = texts(draw([[sung(1, 440), 1000], [sung(2, 440), 1100]], { key: 2, scale: 1 }));
    expect(t).toContain('D major');
    // the ribbon lists all twelve note names, starting at D
    const notes = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
    for (const n of notes) expect(t).toContain(n);
  });
  it('survives extreme parameters and an unvoiced draw', () => {
    expect(() => texts(draw([], { key: 11, scale: 4 }))).not.toThrow();
    expect(() => texts(draw([[sung(1, 440), 1000], [sung(2, 440), 1100]], { key: 7, scale: 3 }))).not.toThrow();
  });
});

describe('custom scale (the ribbon clicks, #232)', () => {
  const fx = (params: Partial<Fx['params']>): Fx => ({ id: 1, type: 'tune', bypass: false, params }) as Fx;

  it('uses the automated key and custom notes without modifying the saved scale', () => {
    const saved = fx({ key: 0, scale: 1, customScale: 3 });
    const view = displayedTune(saved, p => ({ key: 9, scale: 12, customScale: 16 })[p]);
    expect(view.params.key).toBe(9);
    expect(tuneMask(view)).toBe(16);
    expect(tuneNextMask(view, 4)).toBeNull();
    expect(tuneMask(displayedTune(saved, p => p === 'scale' ? 12 : null))).toBe(3);
    expect(tuneMask(displayedTune(saved, p => p === 'scale' ? 12 : 0))).toBe(0xfff);
    expect(displayedTune(saved, () => null)).toBe(saved);
    expect(saved.params).toEqual({ key: 0, scale: 1, customScale: 3 });
  });

  it('named scales light their notes, Custom lights the clicked bits', () => {
    expect(tuneMask(fx({ key: 0, scale: 1 }))).toBe(scaleMask(1)); // major
    const m = tuneMask(fx({ key: 0, scale: 12, customScale: 0b1010_1011_0101 & ~(1 << 4) }));
    expect(m).toBe(scaleMask(1) & ~(1 << 4)); // major minus E
    expect(tuneMask(fx({ key: 0, scale: 12 }))).toBe(0xfff); // the default: all notes
    expect(tuneMask(fx({ key: 0, scale: 12, customScale: 0 }))).toBe(0xfff); // empty reads chromatic, like the engine
  });

  it('a ribbon click flips the bit; starting from a named scale keeps its other notes', () => {
    // turning Major's E off: the other white keys stay, scale switches to Custom
    expect(tuneNextMask(fx({ key: 0, scale: 1 }), 4)).toBe(scaleMask(1) & ~(1 << 4));
    // toggling back on from the custom state restores Major's mask exactly
    expect(tuneNextMask(fx({ key: 0, scale: 12, customScale: scaleMask(1) & ~(1 << 4) }), 4)).toBe(scaleMask(1));
    expect(tuneNextMask(fx({ key: 0, scale: 0 }), 3)).toBe(0xfff & ~(1 << 3)); // chromatic minus D#
  });

  it('the last enabled note cannot go off', () => {
    expect(tuneNextMask(fx({ key: 0, scale: 12, customScale: 1 << 4 }), 4)).toBeNull();
  });

  it('keeps only the key when the translated scale would overlap the legend', () => {
    const params = { key: 2, scale: 9 };
    const label = 'D ' + tr('b.sc.phrygianDom');
    expect(texts(draw([], params))).toContain(label);
    const narrow = draw([], params, false, 420);
    expect(texts(narrow)).not.toContain(label);
    // Inspect the legend position, since D also appears on the note ribbon.
    expect(narrow.calls).toContainEqual(['fillText', ['D', 410, 19]]);
  });

  it('names the other seven scales and the custom mask', () => {
    const names = ['Harmonic minor', 'Blues', 'Dorian', 'Phrygian', 'Phrygian dominant', 'Lydian', 'Mixolydian', 'custom'];
    names.forEach((name, i) => expect(texts(draw([], { key: 2, scale: i + 5 }))).toContain('D ' + name));
  });
});
