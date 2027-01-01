// The name a note is written with (crates/engine/src/notation/spelling.rs `chosen`): a place on the
// line of fifths, C = 0, G = 1, F = -1, C♯ = 7, D♭ = -5. It holds in any octave, and only while the
// note's key is one the name stands for: a note moved elsewhere is named by the notation again.

/** An accidental: flat, natural or sharp. */
export type Accidental = -1 | 0 | 1;

const LETTER_PC = [0, 2, 4, 5, 7, 9, 11], FIFTHS_LETTER = [3, 0, 4, 1, 5, 2, 6];
const mod = (a: number, b: number) => ((a % b) + b) % b;

/** The key of a staff position (C-1 = 0) without any accidental. */
export const naturalAt = (d: number): number => Math.floor(d / 7) * 12 + LETTER_PC[mod(d, 7)];
/** The name of a staff position with an accidental; undefined past a single one. */
export const spellOf = (d: number, alter: number): number | undefined =>
  (Math.abs(alter) > 1 ? undefined : FIFTHS_LETTER.indexOf(mod(d, 7)) - 1 + 7 * alter);
/** Where a key is written under the name chosen for it; null when that name is another key's. */
export function chosenName(midi: number, spell: number | undefined): { d: number; alter: number } | null {
  if (spell == null || spell < -8 || spell > 12 || mod(spell * 7 - midi, 12)) return null;
  const alter = Math.floor((spell + 1) / 7);
  return { d: Math.floor((midi - alter) / 12) * 7 + FIFTHS_LETTER[mod(spell + 1, 7)], alter };
}
