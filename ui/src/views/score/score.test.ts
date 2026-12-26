import { describe, expect, it } from 'vitest';
import type { Channel, Note, NotationScore, Pattern, Project } from '../../api/types';
import { mockNotation, mockSong } from '../../api/mockNotation';
import { engrave, engraveParts, overflow, type EngraveOpts } from './engrave';
import { diaAt, diaToMidi, midiToDia, partAt, partOf, stepOfX, systemAt, systemOfStep, xOfStep, yOfDia, type Page } from './model';
import { finger, fingerScore, TUNINGS, type Attack } from './tab';

const chan = { id: 1, root: 60 } as Channel;
const note = (p: number, step: number, len: number, more: Partial<Note> = {}): Note => ({ ch: 1, step, len, p, trig: false, ...more });
const pat = (notes: Note[], bars = 1): Pattern => ({ id: 1, name: '', color: '', len: bars * 4, bar: 4, notes }) as unknown as Pattern;
const written = (notes: Note[], bars = 1, fifths = 0) => mockNotation(pat(notes, bars), chan, 'auto', fifths);
const set = (score: NotationScore, o: Partial<EngraveOpts> = {}): Page => engrave(score, { width: 120, layout: 'treble', staves: true, ...o });
const heads = (p: Page) => p.systems.flatMap(s => s.heads.map(h => ({ ...h, sys: s })));

describe('the page', () => {
  it('sets every note once, left to right in time', () => {
    const { score } = written([60, 62, 64, 65, 67, 69, 71, 72].map((p, i) => note(p, i * 2, 2)));
    const hs = heads(set(score));
    expect(hs.map(h => h.e.midi)).toEqual([60, 62, 64, 65, 67, 69, 71, 72]);
    for (let i = 1; i < hs.length; i++) expect(hs[i].x - hs[i - 1].x).toBeGreaterThan(hs[i].w);
  });

  it('never lets the notes of a dense chord share a place', () => {
    const { score } = written([60, 61, 62, 64, 65, 66].map(p => note(p, 0, 4)));
    const hs = heads(set(score));
    expect(hs).toHaveLength(6);
    for (const a of hs) for (const b of hs) if (a !== b) expect(Math.abs(a.x - b.x) > 0.9 || Math.abs(a.y - b.y) >= 0.99).toBe(true);
  });

  it('breaks bars into lines no wider than the page, keeping them all', () => {
    const notes = Array.from({ length: 16 * 16 }, (_, i) => note(60 + (i * 5) % 17, i, 1)), { score } = written(notes, 16);
    for (const width of [70, 110, 200]) {
      const page = set(score, { width });
      expect(page.systems.length).toBeGreaterThan(1);
      expect(page.systems.flatMap(s => s.measures.map(m => m.index))).toEqual(Array.from({ length: 16 }, (_, i) => i));
      for (const s of page.systems) expect(s.x1).toBeLessThanOrEqual(width + 0.01);
      for (let i = 1; i < page.systems.length; i++) expect(page.systems[i].y).toBeGreaterThanOrEqual(page.systems[i - 1].y + page.systems[i - 1].h);
    }
  });

  it('keeps everything inside its system, ledger lines and all', () => {
    const { score } = written([note(36, 0, 4), note(100, 4, 4), note(24, 8, 4), note(108, 12, 4)]);
    for (const layout of ['treble', 'bass', 'grand'] as const) {
      const page = set(mockNotation(pat([note(36, 0, 4), note(100, 4, 4)]), chan, layout, 0).score, { layout });
      for (const h of heads(page)) { expect(h.y).toBeGreaterThan(0); expect(h.y).toBeLessThan(h.sys.h); }
    }
    expect(heads(set(score, { layout: 'grand' }))).toHaveLength(4);
  });

  it('says when a bar is too full for its line, and by how much', () => {
    const { score } = written(Array.from({ length: 16 }, (_, i) => note(60 + i % 8, i, 1))), tight = set(score, { width: 25 });
    expect(overflow(set(score))).toBe(1);
    expect(overflow(tight)).toBeGreaterThan(1.2);
    expect(overflow(set(score, { width: 25 * overflow(tight) + 0.1 }))).toBe(1);
  });

  it('keeps bars on separate systems when the heading is wider than the viewport', () => {
    const { score } = written(Array.from({ length: 64 * 4 }, (_, i) => note(60 + i % 8, i * 4, 4)), 64);
    for (const width of [2, 8]) {
      const page = engraveParts([{ score, layout: 'treble', name: 'Instrument' }], { width, nameW: 8, staves: true });
      expect(page.systems.map(s => s.measures.map(m => m.index))).toEqual(Array.from({ length: 64 }, (_, i) => [i]));
      expect(overflow(page)).toBeGreaterThan(1);
    }
  });

  it('writes an empty part as bars of rest', () => {
    const page = set(written([], 4).score);
    expect(page.systems.flatMap(s => s.measures)).toHaveLength(4);
    expect(heads(page)).toEqual([]);
    expect(page.systems[0].marks.filter(m => m.t === 'glyph' && m.g === 'restWhole')).toHaveLength(4);
  });
});

describe('places on the page', () => {
  const { score } = written([note(60, 0, 1), note(64, 1, 1), note(67, 2, 2), note(72, 4, 12), note(60, 16, 16)], 2), page = set(score, { width: 60 });
  it('finds a step again from its x', () => {
    for (const step of [0, 0.5, 1, 2, 3, 4, 9, 15.5, 16, 24, 31]) { const s = systemOfStep(page, step)!; expect(stepOfX(s, xOfStep(s, step))).toBeCloseTo(step, 5); }
  });
  it('finds systems like a linear scan, including bar boundaries and the gaps between systems', () => {
    const long = set(written(Array.from({ length: 64 * 4 }, (_, i) => note(60 + i % 8, i * 4, 4)), 64).score, { width: 65 });
    const slowStep = (step: number) => long.systems.find(s => step < s.time[s.time.length - 1].step - 1e-6) ?? long.systems.at(-1);
    const slowY = (y: number) => long.systems.reduce<{ value?: Page['systems'][number]; distance: number }>((best, s) => {
      const d = Math.max(0, s.y - y, y - s.y - s.h);
      return d < best.distance ? { value: s, distance: d } : best;
    }, { distance: Infinity }).value;
    for (const [i, s] of long.systems.entries()) {
      const end = s.time.at(-1)!.step;
      for (const step of [end - 1, end - 2e-6, end - 1e-6, end, end + 1e-6]) expect(systemOfStep(long, step)).toBe(slowStep(step));
      const next = long.systems[i + 1], middle = next && (s.y + s.h + next.y) / 2;
      for (const y of [s.y - 0.01, s.y, s.y + s.h, s.y + s.h + 0.01, ...(middle != null ? [middle - 0.01, middle, middle + 0.01] : [])]) expect(systemAt(long, y)).toBe(slowY(y));
    }
    const empty = { ...long, systems: [] };
    expect(systemAt(empty, 0)).toBeUndefined(); expect(systemOfStep(empty, 0)).toBeUndefined();
  });

  it('reads a pitch back from the line it is written on, in any key', () => {
    const s = page.systems[0], b = s.staves[0];
    for (let fifths = -7; fifths <= 7; fifths++) for (let d = 28; d <= 56; d++) {
      expect(diaAt(s, s.x0, yOfDia(b, s.x0, d))?.d).toBe(d);
      expect(midiToDia(diaToMidi(d, fifths), fifths)).toBe(d);
    }
  });
  it('puts each head on the line of its pitch', () => {
    for (const h of heads(page)) expect(diaToMidi(diaAt(h.sys, h.x, h.y)!.d, 0)).toBe(h.e.midi);
  });
});

describe('tab fingering', () => {
  const play = (chords: number[][], tuning: readonly number[] = TUNINGS.guitar, pins: Record<number, number> = {}) => {
    let id = 0;
    const attacks: Attack[] = chords.map((c, i) => ({ at: i * 24, notes: c.map(midi => ({ id: id++, midi, end: i * 24 + 24, pin: pins[id - 1] })) }));
    const by = finger(attacks, tuning);
    id = 0;
    return chords.map(c => c.map(() => { const p = by.get(id++); return p && `${p.string + 1}:${p.fret}`; }));
  };
  it('plays open chords the way they are taught', () => {
    expect(play([[40, 47, 52, 56, 59, 64]])).toEqual([['6:0', '5:2', '4:2', '3:1', '2:0', '1:0']]); // E
    expect(play([[43, 47, 50, 55, 59, 67]])).toEqual([['6:3', '5:2', '4:0', '3:0', '2:0', '1:3']]); // G
    expect(play([[48, 52, 55, 60, 64]])).toEqual([['5:3', '4:2', '3:0', '2:1', '1:0']]); // C
  });
  it('gives every note of a chord its own string', () => {
    for (const [c] of [play([[52, 55, 59, 62]]), play([[45, 52, 57, 61, 64]])]) expect(new Set(c.map(p => p?.split(':')[0])).size).toBe(c.length);
  });
  it('keeps the hand in one place through a scale', () => {
    const frets = play([57, 60, 62, 64, 67, 69, 72, 69, 67, 64, 62, 60, 57].map(m => [m])).flat().map(p => +p!.split(':')[1]).filter(f => f > 0);
    expect(Math.max(...frets) - Math.min(...frets)).toBeLessThanOrEqual(4);
  });
  it('plays every note where it sounds, on every tuning', () => {
    for (const tuning of Object.values(TUNINGS)) {
      const line = Array.from({ length: 20 }, (_, i) => Math.min(...tuning) + (i * 7) % 24);
      play(line.map(m => [m]), tuning).forEach(([p], i) => { const [s, f] = p!.split(':').map(Number); expect(tuning[s - 1] + f).toBe(line[i]); });
    }
  });
  it('keeps a string the user chose, unless the note is not on it', () => {
    expect(play([[64]], TUNINGS.guitar, { 0: 2 })).toEqual([['3:9']]);
    expect(play([[41]], TUNINGS.guitar, { 0: 0 })).toEqual([['6:1']]);
  });
  it('two notes sent to one string both stay on the tab', () => {
    const [c] = play([[60, 64]], TUNINGS.guitar, { 0: 1, 1: 1 });
    expect(c.every(Boolean)).toBe(true);
  });
  it('leaves out what no string reaches', () => {
    expect(play([[30], [40]])).toEqual([[undefined], ['6:0']]);
  });
  it('a note struck while a tied one still sounds goes on another string', () => {
    const e = (noteIx: number, midi: number, onset: number, tieStart: boolean, tieStop: boolean) => ({ measure: 0, staff: 1, voice: 1, rest: false, midi, noteIx, onset, lenSteps: 4, units: 48, noteType: 'quarter', dots: 0, tieStart, tieStop });
    const at = fingerScore({ events: [e(0, 64, 0, true, false), e(0, 64, 4, false, true), e(1, 65, 4, false, false)] } as unknown as NotationScore, TUNINGS.guitar);
    expect(at.get(0)!.string).toBe(at.get(1)!.string);
    expect(at.get(2)!.string).not.toBe(at.get(1)!.string);
  });
  it('a held note stays on the string it was struck on', () => {
    const { score } = written([note(52, 12, 12)], 2), at = fingerScore(score, TUNINGS.guitar), places = score.events.flatMap((e, i) => (e.rest ? [] : [at.get(i)]));
    expect(places.length).toBeGreaterThan(1);
    expect(new Set(places.map(p => `${p!.string}:${p!.fret}`)).size).toBe(1);
  });
});

describe('the mock engine’s notation', () => {
  const sum = (score: NotationScore, staff: number, measure: number) => {
    const at = new Map<number, number>();
    for (const e of score.events) if (e.staff === staff && e.measure === measure) at.set(e.onset, e.units);
    return [...at.values()].reduce((a, b) => a + b, 0);
  };
  it('fills every bar exactly', () => {
    const { score } = written([note(60, 0.5, 1), note(64, 3, 6), note(67, 11, 9), note(72, 20 + 4 / 3, 4 / 3), note(48, 24, 2)], 2);
    for (const m of score.measures) for (const staff of [1, 2]) if (score.events.some(e => e.staff === staff && e.measure === m.index)) expect(sum(score, staff, m.index)).toBe(m.units);
  });
  it('points each written note at the stored one', () => {
    const notes = [note(72, 8, 4), note(60, 0, 4, { muted: true }), note(64, 0, 4), note(67, 4, 4, { slide: true })];
    const r = written(notes);
    expect(r.score.events.filter(e => !e.rest).map(e => r.notes[e.noteIx!])).toEqual([2, 0]);
  });
  it('ties a note over the barline and spells the key', () => {
    const { score } = written([note(66, 14, 4), note(65, 18, 2)], 2, 1);
    const ns = score.events.filter(e => !e.rest);
    expect(ns.map(e => [e.midi, e.tieStart, e.tieStop, e.accidental])).toEqual([[66, true, false, undefined], [66, false, true, undefined], [65, false, false, 'natural']]);
  });
  it('picks one staff when the notes fit it', () => {
    expect(written([note(72, 0, 4)]).layout).toBe('treble');
    expect(written([note(36, 0, 4)]).layout).toBe('bass');
    expect(written([note(36, 0, 4), note(84, 0, 4)]).layout).toBe('grand');
    // a second staff would not help a line that is too low or too high for the one
    expect(written([note(28, 0, 4)]).layout).toBe('bass');
    expect(written([note(100, 0, 4)]).layout).toBe('treble');
  });
});

describe('the full score', () => {
  const read = (notes: Note[], bars = 4) => { const m = mockNotation(pat(notes, bars), chan, 'auto', 0); return { score: m.score, layout: m.layout }; };
  const violin = read(Array.from({ length: 32 }, (_, i) => note(72 + (i * 5) % 9, i * 2, 2))), cello = read([note(45, 0, 6), note(43, 6, 26), note(40, 33, 3)]);
  const piano = read([note(72, 0, 16), note(48, 0, 8), note(52, 8, 8)]), none = read([]);
  const parts = [{ ...violin, name: 'Violin' }, { ...cello, name: 'Cello' }, { ...piano, name: 'Piano' }, { ...none, name: 'Flute' }];
  const page = engraveParts(parts, { width: 90, staves: true, nameW: 5 });

  it('puts what sounds together under each other', () => {
    expect(page.systems.length).toBeGreaterThan(1);
    const at = new Map<number, number>();
    for (const h of heads(page)) {
      const key = h.e.onset, x = h.x - h.w / 2;
      if (at.has(key)) expect(Math.abs(at.get(key)! - x), `step ${key}`).toBeLessThan(0.01); else at.set(key, x);
    }
    expect(at.size).toBeGreaterThan(32);
  });
  it('gives every instrument its staves and its name on every line, none over another', () => {
    for (const s of page.systems) {
      expect(s.staves.map(b => [b.part, b.staff])).toEqual([[0, 1], [1, 2], [2, 1], [2, 2], [3, 1]]);
      expect(s.marks.flatMap(m => (m.t === 'text' && m.name != null ? [m.s] : []))).toEqual(['Violin', 'Cello', 'Piano', 'Flute']);
      for (let i = 1; i < s.staves.length; i++) expect(s.staves[i].y - s.staves[i - 1].y).toBeGreaterThanOrEqual(9);
      expect(s.x1).toBeLessThanOrEqual(90.01);
      expect(s.left).toBeGreaterThan(5);
    }
  });
  it('one instrument of it is a page of its own, on the same places', () => {
    const base = violin.score.events.length, own = partOf(page, 1, base), hs = heads(own);
    expect(hs.map(h => h.e.midi)).toEqual(cello.score.events.filter(e => !e.rest).map(e => e.midi));
    for (const h of hs) expect(cello.score.events[h.ev]).toBe(h.e);
    expect(own.systems.every((s, i) => s.y === page.systems[i].y && s.staves.length === 1)).toBe(true);
    expect(partOf(page, -1, 0).systems.every(s => !s.staves.length && !s.heads.length)).toBe(true);
  });
  it('finds the instrument at a height', () => {
    const s = page.systems[0];
    for (const b of s.staves) expect(partAt(s, b.y + 2)).toBe(b.part);
    expect([partAt(s, -5), partAt(s, 999)]).toEqual([0, 3]);
  });
  it('one part alone is set as before', () => {
    expect(engraveParts([violin], { width: 90, staves: true })).toEqual(engrave(violin.score, { width: 90, layout: violin.layout, staves: true }));
  });
});

describe('the song score', () => {
  const two = [{ id: 1, root: 60, name: 'Lead' }, { id: 2, root: 60, name: 'Bass' }, { id: 3, root: 60, name: 'Kick' }] as Channel[];
  const clip = (id: number, ref: number, start: number, len: number, more = {}) => ({ id, kind: 'pat', ref, start, len, offset: 0, track: 0, ...more });
  const song = (clips: unknown[], sigPoints: unknown[] = []) => mockSong({
    channels: two, tracks: [{}, { muted: true }], sigPoints, clips,
    patterns: [{ ...pat([note(72, 0, 4), note(76, 8, 8)]), id: 11 }, { ...pat([{ ...note(45, 0, 16), ch: 2 }, { ...note(36, 0, 1), ch: 3 }]), id: 12 }],
  } as unknown as Project, c => c.name === 'Kick', 0);
  const struck = (s: NotationScore) => s.events.filter(e => !e.rest && !e.tieStop).map(e => [e.midi, e.onset]);

  // the same Playlist as app/src/score_actions_tests.rs `the_song_score_writes_what_the_playlist_plays`
  const r = song([clip(21, 11, 0, 7), clip(22, 11, 8, 2, { offset: 2 }), clip(23, 12, 4, 4), clip(24, 11, 0, 4, { muted: true }), clip(25, 11, 0, 40, { track: 1 }), clip(26, 12, 4, 4)],
    [{ beat: 0, num: 4, den: 4 }, { beat: 4, num: 4, den: 4 }, { beat: 8, num: 3, den: 4 }]);
  it('writes what the Playlist plays, and knows where it comes from', () => {
    expect(r.drums).toEqual(['Kick']);
    expect(r.parts.map(p => p.ch)).toEqual([1, 2]);
    expect(struck(r.parts[0].score)).toEqual([[72, 0], [76, 8], [72, 16], [76, 24], [76, 32]]);
    expect([r.parts[0].clips, r.parts[0].notes]).toEqual([[21, 21, 21, 21, 22], [0, 1, 0, 1, 1]]);
    expect(struck(r.parts[1].score)).toEqual([[45, 16]]);
    for (const p of r.parts) expect(p.score.measures.map(m => m.time)).toEqual([undefined, undefined, [3, 4]]);
  });
  it('sets a change of meter: its bars are as long as it says, and it is drawn on every staff', () => {
    const page = engraveParts(r.parts.map(p => ({ score: p.score, layout: p.layout })), { width: 200, staves: true });
    expect(page.steps).toBe(44);
    expect(page.systems).toHaveLength(1);
    const [s] = page.systems;
    expect(s.measures.map(m => [m.from, m.to])).toEqual([[0, 16], [16, 32], [32, 44]]);
    const threes = s.marks.filter(m => m.t === 'glyph' && m.g === 'time3');
    expect(threes).toHaveLength(2);
    // after the barline, before the first note, and on its beat all the same
    const bar = s.measures[2], first = s.heads.find(h => h.e.onset === 32)!;
    for (const m of threes) if (m.t === 'glyph') { expect(m.x).toBeGreaterThan(bar.x0); expect(m.x).toBeLessThan(first.x - 1); }
    expect(Math.abs(xOfStep(s, 32) - first.x)).toBeLessThan(0.01);
    expect(stepOfX(s, xOfStep(s, 38))).toBeCloseTo(38);
  });
  it('beams each bar by its own meter', () => {
    const p = pat(Array.from({ length: 14 }, (_, i) => note(72, i * 2, 2)), 2), run = mockSong({ channels: two, tracks: [{}], sigPoints: [{ beat: 4, num: 6, den: 8 }], clips: [clip(1, 1, 0, 7)], patterns: [p] } as unknown as Project, () => false, 0);
    const page = engraveParts([{ score: run.parts[0].score, layout: 'treble' }], { width: 200, staves: true });
    expect(page.systems.flatMap(s => s.marks).flatMap(m => (m.t === 'beam' ? [m.ev!.length] : []))).toEqual([4, 4, 3, 3]);
  });
  it('is empty with nothing in the Playlist, one bar long', () => {
    expect(song([])).toEqual({ parts: [], drums: [] });
  });
});
