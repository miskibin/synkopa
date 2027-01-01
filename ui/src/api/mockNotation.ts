// The mock's stand-in for the engine's notation (crates/engine/src/notation.rs), for `staff_view`
// in the browser. It writes music that is on the grid the way the engine does — values that show
// the beat, ties over barlines, rests, triplets, accidentals, clefs — but with one voice to a
// staff and hands split at middle C, where the engine weighs voices and hands.
import type { Channel, NotationClef, NotationEvent, NotationScore, Note, Pattern, Project, SongScoreResult, StaffLayout } from './types';
import { mod } from '../lib/format';
import { chosenName } from '../lib/spell';
import { barOf, keyOf, loop16Of } from '../lib/pattern';
import { barAt, beatAtBar, compiledSig, sigAt } from '../lib/signatures';

const PLAIN: [number, string][] = [[192, 'whole'], [96, 'half'], [48, 'quarter'], [24, 'eighth'], [12, '16th'], [6, '32nd'], [3, '64th']];
const TRIPLET: [number, string][] = [[64, 'half'], [32, 'quarter'], [16, 'eighth'], [8, '16th'], [4, '32nd']];
const SHARPS = [3, 0, 4, 1, 5, 2, 6], FLATS = [6, 2, 5, 1, 4, 0, 3];
const UP: [number, number][] = [[0, 0], [0, 1], [1, 0], [1, 1], [2, 0], [3, 0], [3, 1], [4, 0], [4, 1], [5, 0], [5, 1], [6, 0]];
const DOWN: [number, number][] = [[0, 0], [1, -1], [1, 0], [2, -1], [2, 0], [3, 0], [4, -1], [4, 0], [5, -1], [5, 0], [6, -1], [6, 0]];

interface Piece { at: number; units: number; type: string; dots: number; tuplet?: [number, number] }
/** The values that write `from`..`to` within a bar: each one starts where the beat allows it. */
function pieces(from: number, to: number, rest: boolean): Piece[] {
  const out: Piece[] = [];
  for (let at = from; at < to;) {
    const left = to - at, onGrid = at % 3 === 0;
    const third = !onGrid || (left % 3 !== 0 && left < 48);
    const fit = third ? TRIPLET.find(([u]) => u <= left && at % u % 16 === 0) ?? TRIPLET.find(([u]) => u <= left)
      : PLAIN.find(([u]) => u <= left && (at % u === 0 || (!rest && u === left && u <= 48 && at % (u / 2) === 0)));
    const [u, type] = fit ?? PLAIN[PLAIN.length - 1], dotted = !third && !rest && u >= 12 && left >= u * 1.5 && at % (u * 2) === 0;
    out.push({ at, units: dotted ? u * 1.5 : Math.min(u, left), type, dots: dotted ? 1 : 0, ...(third ? { tuplet: [3, 2] as [number, number] } : {}) });
    at += dotted ? u * 1.5 : u;
  }
  return out;
}

/** The channel's notes as they sound (model.rs `played_notes_ix`): its loop repeats over the pattern. */
function played(pat: Pattern, ch: number): { n: Note; i: number }[] {
  const own = pat.notes.map((n, i) => ({ n, i })).filter(x => x.n.ch === ch && !x.n.slide && !x.n.muted), loop = loop16Of(pat, ch), steps = pat.len * 4;
  if (!(loop > 0 && loop < steps)) return own;
  const out: { n: Note; i: number }[] = [];
  for (let k = 0; k * loop < steps; k++) for (const { n, i } of own) if (n.step < loop - 1e-4 && n.step + k * loop < steps - 1e-4) out.push({ n: { ...n, step: n.step + k * loop }, i });
  return out;
}

export function mockNotation(pat: Pattern, chan: Channel, want: StaffLayout | 'auto', fifths: number, mode?: string): { layout: StaffLayout; score: NotationScore; notes: number[] } {
  if (!['auto', 'grand', 'treble', 'bass'].includes(want)) throw new Error(`unknown layout ${JSON.stringify(want)} (auto, grand, treble or bass)`);
  const heard = played(pat, chan.id), bar = barOf(pat), [num, den] = meterOf(bar), units = num * 192 / den;
  const bars = Array.from({ length: Math.max(1, Math.ceil(pat.len * 48 / units - 1e-6)) }, (_, m) => ({ from: m * units, units, num, den }));
  return { ...write(heard.map(x => ({ midi: keyOf(x.n, chan), step: x.n.step, len: x.n.len, spell: x.n.spell })), bars, want, fifths, mode), notes: heard.map(x => x.i) };
}

/** score_actions.rs `song_score`: what the Playlist's patterns play, over the bars of the song. */
export function mockSong(p: Project, isDrum: (c: Channel) => boolean, fifths: number, mode?: string): SongScoreResult {
  const clips = p.clips.flatMap(c => { const pat = p.patterns.find(x => x.id === c.ref); return c.kind === 'pat' && !c.muted && pat && p.tracks[c.track] && !p.tracks[c.track].muted ? [{ c, pat }] : []; });
  const map = compiledSig(p.sigPoints), end = Math.max(0, ...clips.map(({ c }) => c.start + c.len));
  const bars = Array.from({ length: Math.max(1, barAt(map, end - 1e-6) + 1) }, (_, m) => {
    const from = Math.round(beatAtBar(map, m) * 48), units = Math.round(beatAtBar(map, m + 1) * 48) - from, at = sigAt(map, from / 48);
    // a bar a change cuts short is counted in the meter that fits it
    const [num, den] = units === at.num * 192 / at.den ? [at.num, at.den] : meterOf(units / 48);
    return { from, units, num, den };
  });
  const parts: SongScoreResult['parts'] = [], drums: string[] = [];
  for (const chan of p.channels ?? []) {
    const own = clips.flatMap(({ c, pat }) => {
      const cell = played(pat, chan.id), out: (Heard & { clip: number; i: number })[] = [], stop = c.start + c.len;
      for (let base = c.start - mod(c.offset, pat.len); base < stop; base += pat.len) for (const { n, i } of cell) {
        const at = base + n.step / 4;
        if (n.step / 4 < pat.len && at >= c.start - 1e-9 && at < stop) out.push({ midi: keyOf(n, chan), step: at * 4, len: Math.min(n.len, (stop - at) * 4), spell: n.spell, clip: c.id, i });
      }
      return out;
    }).sort((a, b) => a.step - b.step || a.midi - b.midi || b.len - a.len);
    const heard = own.filter((n, k) => !(k && own[k - 1].midi === n.midi && Math.abs(own[k - 1].step - n.step) < 1e-3));
    if (!heard.length) continue;
    if (isDrum(chan)) drums.push(chan.name);
    else parts.push({ ch: chan.id, ...write(heard, bars, 'auto', fifths, mode), clips: heard.map(n => n.clip), notes: heard.map(n => n.i) });
  }
  return { parts, drums };
}

interface Heard { midi: number; step: number; len: number; spell?: number }
interface MockBar { from: number; units: number; num: number; den: number }
/** notation.rs `bar_to_time_sig`: the smallest sensible unit that counts the bar exactly. */
function meterOf(bar: number): [number, number] {
  for (const d of [4, 2, 8, 16, 1]) { const k = bar * d / 4; if (Number.isInteger(k) && k >= 1 && k <= 32) return [k, d]; }
  return [Math.max(1, Math.round(bar)), 4];
}

function write(heard: Heard[], bars: MockBar[], want: StaffLayout | 'auto', fifths: number, mode?: string): { layout: StaffLayout; score: NotationScore } {
  const midi = heard.map(x => x.midi);
  const need = (past: (m: number) => number) => {
    const lines = midi.map(m => Math.floor((Math.max(past(m), 0) + 2) / 3)), all = Math.max(1, midi.length);
    return lines.reduce((a, b) => a + b, 0) / all + (lines.filter(l => l >= 3).length / all > 0.03 ? 1 : 0);
  };
  const treble = need(m => 60 - m), bass = need(m => m - 62);
  const layout = want !== 'auto' ? want : treble <= bass && treble < 0.4 ? 'treble' : bass < 0.4 ? 'bass' : 'grand';
  const whole = bars[bars.length - 1].from + bars[bars.length - 1].units;
  // onto the grid of 16ths and triplets
  let quantized = 0, shortened = 0;
  const grid = (step: number) => {
    const u = step * 12, a = Math.round(u / 6) * 6, b = Math.round(u / 8) * 8, at = Math.abs(a - u) <= Math.abs(b - u) ? a : b;
    if (Math.abs(at - u) > 0.5) quantized++;
    return at;
  };
  const notes = heard.map((x, ix) => { const at = grid(x.step); return { ix, at, end: Math.max(at + 6, Math.min(grid(x.step + x.len), whole)), midi: midi[ix], name: chosenName(midi[ix], x.spell) }; });
  const events: NotationEvent[] = [];
  for (const staff of [1, 2] as const) {
    if (layout === (staff === 1 ? 'bass' : 'treble')) continue;
    const here = notes.filter(n => (layout === 'treble' ? 1 : layout === 'bass' ? 2 : n.midi >= 60 ? 1 : 2) === staff);
    const onsets = [...new Set(here.map(n => n.at))].sort((a, b) => a - b);
    const put = (from: number, to: number, chord: typeof here) => {
      for (let m = bars.findIndex(b => from < b.from + b.units); m >= 0 && m < bars.length && bars[m].from < to; m++) {
        const { from: start, units } = bars[m], a = Math.max(from, start), b = Math.min(to, start + units);
        const base = { measure: m, staff, voice: 1 as const, tieStart: false, tieStop: false };
        if (!chord.length && b - a === units) { events.push({ ...base, rest: true, measureRest: true, units, noteType: 'whole', dots: 0, onset: a / 12, lenSteps: units / 12 }); continue; }
        for (const p of pieces(a - start, b - start, !chord.length)) {
          const at = p.at + start, value = { units: p.units, noteType: p.type, dots: p.dots, onset: at / 12, lenSteps: p.units / 12, ...(p.tuplet ? { tuplet: p.tuplet } : {}) };
          if (!chord.length) events.push({ ...base, ...value, rest: true });
          for (const n of chord) {
            const [step, alter] = n.name ? [n.name.d % 7, n.name.alter] : (fifths < 0 ? DOWN : UP)[n.midi % 12];
            events.push({ ...base, ...value, rest: false, step, alter, octave: Math.floor((n.midi - alter) / 12) - 1, midi: n.midi, noteIx: n.ix, tieStop: at > from, tieStart: at + p.units < to });
          }
        }
      }
    };
    let at = 0;
    onsets.forEach((on, k) => {
      if (on > at) put(at, on, []);
      const chord = here.filter(n => n.at === on).sort((a, b) => a.midi - b.midi), long = Math.max(...chord.map(n => n.end)), next = onsets[k + 1] ?? Infinity;
      if (long > next + 6) shortened += chord.filter(n => n.end > next + 6).length;
      // a gap too small to read is part of the note
      at = Math.min(next, next - long < 6 ? next : long);
      put(on, at, chord);
    });
    if (at < whole) put(at, whole, []);
  }
  events.sort((a, b) => a.measure - b.measure || a.staff - b.staff || a.onset - b.onset || (a.midi ?? 0) - (b.midi ?? 0));
  // accidentals hold to the barline, on their own line of the staff
  const inKey = (l: number) => (SHARPS.slice(0, Math.max(0, fifths)).includes(l) ? 1 : FLATS.slice(0, Math.max(0, -fifths)).includes(l) ? -1 : 0);
  const state = new Map<string, number>();
  let measure = -1;
  for (const e of events) {
    if (e.measure !== measure) { state.clear(); measure = e.measure; }
    if (e.rest || e.tieStop) continue;
    const key = `${e.staff}:${e.step}:${e.octave}`;
    if ((state.get(key) ?? inKey(e.step!)) !== e.alter) e.accidental = e.alter! > 0 ? 'sharp' : e.alter! < 0 ? 'flat' : 'natural';
    state.set(key, e.alter!);
  }
  const clefs: [NotationClef, NotationClef] = ['treble', 'bass'];
  const measures = bars.map((b, index) => ({ index, units: b.units, clefs, ...(index && (b.num !== bars[index - 1].num || b.den !== bars[index - 1].den) ? { time: [b.num, b.den] as [number, number] } : {}) }));
  return { layout, score: { divisions: 48, timeNum: bars[0].num, timeDen: bars[0].den, fifths, ...(mode ? { mode } : {}), measures, events, shortened, quantized } };
}
