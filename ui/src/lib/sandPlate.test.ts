import { describe, expect, it } from 'vitest';
import { modeProfile } from './resonator';
import { SandPlate } from './sandPlate';

const shaken = (material: number, frames = 240) => {
  const p = new SandPlate();
  p.setModes(modeProfile(material, 10, 30, 66, 1.5));
  for (let i = 0; i < frames; i++) p.step(0.7);
  return p;
};
/** How much the plate moves under the grains, on average. */
const under = (p: SandPlate) => {
  let s = 0;
  for (let i = 0; i < p.pos.length; i += 2) s += Math.abs(p.at(p.pos[i], p.pos[i + 1]));
  return s / (p.pos.length / 2);
};

describe('sand plate', () => {
  it.each([0, 25, 50, 75, 100])('gathers the sand on the still lines (material %i)', m => {
    expect(under(shaken(m))).toBeLessThan(under(shaken(m, 0)) * 0.4);
  });

  it('leaves the sand alone while nothing sounds', () => {
    const p = shaken(50), before = p.pos.slice();
    p.step(0);
    expect(p.pos).toEqual(before);
  });

  it('keeps every grain on the plate, even shaken far too hard', () => {
    const p = shaken(75);
    for (let i = 0; i < 60; i++) p.step(50);
    expect(p.pos.every(v => v >= 0 && v <= 1)).toBe(true);
  });

  it('draws another figure for another material', () => {
    const glass = shaken(50), skin = shaken(100);
    // glass's sand does not lie on the still lines of a skin
    let s = 0;
    for (let i = 0; i < glass.pos.length; i += 2) s += Math.abs(skin.at(glass.pos[i], glass.pos[i + 1]));
    expect(s / (glass.pos.length / 2)).toBeGreaterThan(under(skin) * 2);
  });
});
