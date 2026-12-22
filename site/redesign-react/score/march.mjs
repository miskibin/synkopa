// Mendelssohn's Wedding March (Op. 61, 1842, public domain) for piano: the trumpet call, the
// first theme. Steps are 16ths, a bar has 16.
const T = 4 / 3
export const BPM = 140
export const BARS = 13
export const notes = [] // { p, step, len, v, hand }

const midi = (name) => {
  const [, l, acc, oct] = name.match(/^([A-G])(#?)(\d)$/)
  return { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[l] + (acc ? 1 : 0) + 12 * (+oct + 1)
}
const put = (hand, bar, at, len, chord, v) => {
  const ps = chord.split(' ').map(midi).sort((a, b) => a - b)
  ps.forEach((p, i) => {
    // the top of the right hand sings, the bottom of the left carries
    const lead = hand === 'r' ? i === ps.length - 1 : i === 0
    notes.push({ p, step: (bar - 1) * 16 + at, len, v: +(lead ? v : v * 0.8).toFixed(3), hand })
  })
}
const triplet = (hand, bar, at, chords, v) =>
  chords.forEach((c, i) => put(hand, bar, at + i * T, T, c, v * [0.92, 0.88, 1][i]))
const same = (c) => [c, c, c]

// the call
triplet('r', 1, 12, same('C4'), 0.55)
for (const [bar, v] of [[2, 0.6], [3, 0.66]]) {
  put('r', bar, 0, 8, 'C4', v)
  triplet('r', bar, 12, same('C4'), v)
}
for (const [bar, chord, v] of [[4, 'C4 E4', 0.72], [5, 'C4 E4 G4', 0.8]])
  for (const at of [0, 8]) {
    put('r', bar, at, 4, chord, v + 0.05)
    triplet('r', bar, at + 4, same(chord), v)
  }

// the theme
{
  const b = 6, v = 0.86
  const bass = (bar, at, len, chord) => put('l', bar, at, len, chord, v * 0.9)
  for (const k of [0, 4]) {
    const up = k ? 1.05 : 1
    put('r', b + k, 0, 8, 'F#5 A5 C6', v * 1.08 * up)
    put('r', b + k, 8, 6, 'D#5 F#5 B5', v * up)
    put('r', b + k, 14, 2, 'A4 D#5 F#5', v * 0.86)
    bass(b + k, 0, 8, 'A2 E3 A3')
    bass(b + k, 8, 6, 'B2 A3')
    bass(b + k, 14, 2, 'B2 A3')
    put('r', b + k + 1, 0, 4, 'D#5 F#5 A5', v * up)
    put('r', b + k + 1, 4, 4, 'B4 E5 G5', v * 0.88)
    put('r', b + k + 1, 8, 4, 'A4 D5 F5', v * 0.92)
    put('r', b + k + 1, 12, 4, 'F4 A4 D5', v * 0.88)
    bass(b + k + 1, 0, 8, 'E3 B3')
    bass(b + k + 1, 8, 4, 'F3 A3')
    put('l', b + k + 1, 12, 4, 'D2 D3', v * 0.85)
    put('r', b + k + 2, 0, 6, 'E4 G4 C5', v)
    put('r', b + k + 2, 6, 1, 'B4', v * 0.75)
    put('r', b + k + 2, 7, 1, 'C5', v * 0.8)
    put('l', b + k + 2, 0, 8, k ? 'G1 G2' : 'G2', v * 0.9)
    put('l', b + k + 2, 8, 4, 'G3', v * 0.75)
    put('l', b + k + 2, 12, 4, 'G2', v * 0.8)
  }
  put('r', b + 2, 8, 4, 'F4 B4 D5', v * 0.9)
  put('r', b + 2, 12, 3, 'G4', v * 0.8)
  put('r', b + 2, 15, 1, 'B4 D5', v * 0.8)
  put('r', b + 3, 0, 4, 'G4 C5 E5', v)
  put('l', b + 3, 0, 4, 'C3 G3', v * 0.85)
  ;['C4', 'E4', 'G4', 'C5', 'E5', 'G5'].forEach((n, i) => put('r', b + 3, 4 + 2 * i, 2, n, v * (0.86 + i * 0.03)))
  ;['C2', 'E2', 'G2', 'C3'].forEach((n, i) => put('l', b + 3, 4 + 2 * i, 2, n, v * 0.8))
  put('r', b + 6, 8, 4, 'G4 C5 E5', v)
  put('r', b + 6, 12, 3, 'F4 B4 D5', v * 0.9)
  put('r', b + 6, 15, 1, 'B4 E5', v * 0.82)
  put('r', b + 7, 0, 8, 'F4 B4 D5', v)
  put('l', b + 7, 0, 8, 'G2 G3', v * 0.85)
  put('r', b + 7, 8, 8, 'E4 G4 C5', v * 0.95)
  put('l', b + 7, 8, 8, 'C2 C3', v * 0.85)
}

notes.sort((a, b) => a.step - b.step || a.p - b.p)
/** What a guitar would take of it: the top line. */
export const melody = Object.values(
  Object.groupBy(notes.filter((n) => n.hand === 'r'), (n) => n.step.toFixed(3)),
).map((c) => c.at(-1)).sort((a, b) => a.step - b.step)
