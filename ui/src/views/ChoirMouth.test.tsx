import { expect, it } from 'vitest';
import { face } from './ChoirMouth';

const turn = (s: string) => Number(/rotate\(([\d.]+)/.exec(s)![1]), push = (s: string) => Number(/translate\(([\d.]+)/.exec(s)![1]);

it('opens the jaw with the vowel, closes it to hum and rounds the lips of a back vowel', () => {
  const a = face(0.5, 1, 0), i = face(1, 0, 0), u = face(0, 0, 0), hum = face(0.5, 1, 1);
  expect(turn(a.jaw)).toBeGreaterThan(turn(i.jaw) + 5);
  expect(turn(hum.jaw)).toBeLessThan(turn(a.jaw) / 2);
  expect(push(u.jaw)).toBeGreaterThan(push(i.jaw));
});
