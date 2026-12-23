import { describe, expect, it } from 'vitest';
import { satCurve, migrateSatParams, satDriveDb } from './saturator';

describe('saturator params', () => {
  it('migrates the old drive in dB to the same gain on the new knob, once', () => {
    const p: Record<string, number> = { drive: 9, mix: 80, out: -3 };
    expect(migrateSatParams(p)).toBe(true);
    expect(satDriveDb(p)).toBeCloseTo(9, 6);
    expect(p).toMatchObject({ style: 0, auto: 0, mix: 80, out: -7.5 });
    expect(migrateSatParams(p)).toBe(false);
  });
  it('punish adds 20 dB', () => {
    expect(satDriveDb({ drive: 100, punish: 1 })).toBe(56);
  });
});

it('draws the curve the engine runs (the same table is checked in dsp/saturator.rs)', () => {
  // per style: Drive 40 % at −0.5 and 0.5, Drive 80 % at 0.25 and −0.25
  const table = [
    [-0.8769, 0.8442, 1.5355, -1.5948], [-0.9278, 0.9163, 1.9275, -2.0048], [-0.9015, 0.8644, 1.6781, -1.8024],
    [-0.7182, 0.7607, 1.1663, -0.9891], [-0.8409, 0.8409, 1.1104, -1.1104],
  ];
  table.forEach((row, style) => [[40, -0.5], [40, 0.5], [80, 0.25], [80, -0.25]].forEach(([drive, x], i) =>
    expect(satCurve({ style, drive })(x)).toBeCloseTo(row[i], 3)));
  expect(satCurve({ style: 0, drive: 40 })(0)).toBe(0);
});
