// The Song Starter: one op batch that turns the fresh project into a playable genre
// sketch. The lanes are instruments the genre names would promise — recorded one-shots
// from the standard library (piano, organ, strings, harp, kalimba, an 808) where the
// genre wants real instruments, synth presets from the engine's own catalog
// (api/synthCatalog.ts is generated from crates/engine/src/poly) where its voice really
// is a synth (trap's pad and bells, house and pop basses, the pop pluck) — every lane on
// its own mixer insert, all written as editable patterns, never baked audio. The rhythms are beat math here, not the seeded generators: bass follows
// the kick's euclidean grid, house stabs land on the offbeats, and the melody picks
// chord tones, so the sketch grooves like a song rather than a scale exercise. Same
// seed, same sketch: the seed drives only the melody's rests (mulberry32) and the drum
// velocity shades (the engine's euclidDrums verb).
import { SYNTH_CATALOG } from '../api/synthCatalog';
import { FACTORY_FILES, STARTER_KIT, libPath, type FactoryFile } from '../lib/factory';
import { scaleMask } from '../lib/pitch';
import { PROGRESSION_TEMPLATES, euclideanOnsets } from '../lib/transforms';
import { newSynthChannel } from '../lib/synth';
import { samplerDefault, VOL_UNITY, type Channel, type Fx, type Id, type Note, type Op, type Pattern, type Project } from '../api/types';
import { allocId } from './store';

export type StarterId = 'lofi' | 'pop' | 'trap' | 'house' | 'ambient';

/** A starter-kit drum slot by its rack name (`addStarterKit`'s names). */
type KitName = 'Kick' | 'Clap' | 'Hat' | 'Snare';

/** One euclidean drum voice over the whole sketch: `k` onsets in `n` sixteenth slots
 *  per bar, repeated for every bar; `shift` moves the grid that many beats (0.25·n
 *  slots of the scaled span — a full backbeat is a 1-beat shift for k/n pairs). */
interface KitVoice { kit: KitName; k: number; n: number; shift?: number; vel?: number }

/** A melody step: `step` beats into the bar, `tone` indexes the chord's stack (0 root,
 *  1 third, 2 fifth, 3 seventh, 4 octave), `len` in beats. */
interface MelodyStep { step: number; tone: number; len: number }

/** A melodic lane's sound: a recorded one-shot from the standard library (`file`, pitched
 *  by the channel's root note, `oct` octaves above the written register) or a synth
 *  preset from the catalog (where the genre's voice really is a synth). */
interface Lane { preset?: string; file?: string; oct?: number }

interface StarterStyle {
  bpm: number;
  /** MIDI key 0..11 and `pitch.rs` scale id for the chords and melody. */
  key: number; scale: number;
  bars: number;
  /** `PROGRESSION_TEMPLATES` id; a named template cycles, so the chords are known. */
  template: string;
  seventh: boolean;
  chords: Lane; melody: Lane | null; bass: Lane;
  /** The chords' rhythm: [beat in the bar, length in beats] per bar. */
  stabs: [number, number][];
  /** The melody's grid per bar (null = no melody lane, like house). A step may cross the
   *  bar line (`melodyBars` phrases): its chord follows the bar it lands in. */
  melodySteps: MelodyStep[];
  /** The melody phrase's length in bars (default 1): the phrase repeats whole across
   *  the pattern, so a motif written over two chords stays over two chords. */
  melodyBars?: number;
  /** Chance a melody step becomes a rest (per step, seeded). */
  melodyRest: number;
  drums: KitVoice[];
  /** Whole passes of the patterns on the playlist (2 = the sketch plays twice). */
  passes: number;
  swing?: number;
}

export const STYLES: (StarterStyle & { id: StarterId })[] = [
  {
    id: 'lofi', bpm: 82, key: 9, scale: 2, bars: 4, template: 'minloop', seventh: true,
    chords: { file: 'fm-piano.flac' }, melody: { file: 'kalimba.flac', oct: 1 }, bass: { preset: 'Sub Clean' },
    stabs: [[0, 3.75]],
    melodySteps: [
      { step: 0, tone: 0, len: 0.75 }, { step: 1.5, tone: 2, len: 0.5 }, { step: 2.5, tone: 4, len: 0.75 },
      { step: 4, tone: 3, len: 0.5 }, { step: 5.5, tone: 1, len: 0.75 }, { step: 7, tone: 0, len: 0.75 },
    ],
    melodyBars: 2,
    melodyRest: 0.35,
    drums: [
      { kit: 'Kick', k: 2, n: 16, vel: 0.9 },
      { kit: 'Snare', k: 2, n: 16, shift: 1, vel: 0.72 },
      { kit: 'Hat', k: 8, n: 16, vel: 0.42 },
    ],
    passes: 2, swing: 0.14,
  },
  {
    id: 'pop', bpm: 112, key: 0, scale: 1, bars: 4, template: 'pop', seventh: false,
    chords: { file: 'upright-piano.flac' }, melody: { preset: 'Pluck Nylon' }, bass: { preset: 'Melodic Bass' },
    stabs: [[0, 3.75]],
    melodySteps: [
      { step: 0, tone: 0, len: 0.5 }, { step: 1, tone: 2, len: 0.5 }, { step: 2, tone: 4, len: 0.5 },
      { step: 3, tone: 3, len: 0.5 }, { step: 3.5, tone: 4, len: 0.5 },
    ],
    melodyRest: 0.3,
    drums: [
      { kit: 'Kick', k: 2, n: 16, vel: 0.9 },
      { kit: 'Snare', k: 2, n: 16, shift: 1, vel: 0.78 },
      { kit: 'Clap', k: 2, n: 16, shift: 1, vel: 0.5 },
      { kit: 'Hat', k: 8, n: 16, vel: 0.4 },
    ],
    passes: 2,
  },
  {
    id: 'trap', bpm: 140, key: 5, scale: 2, bars: 4, template: 'andalusian', seventh: false,
    chords: { preset: 'Pad Dark' }, melody: { preset: 'FM Bell' }, bass: { file: 'bass-808-sub.flac', oct: -1 },
    stabs: [[0, 3.75]],
    melodySteps: [
      { step: 0, tone: 4, len: 1.5 }, { step: 1.5, tone: 1, len: 1 }, { step: 2.5, tone: 2, len: 1.5 },
    ],
    melodyRest: 0.4,
    drums: [
      { kit: 'Kick', k: 6, n: 16, vel: 1.0 },
      { kit: 'Hat', k: 16, n: 16, vel: 0.45 },
    ],
    passes: 2,
  },
  {
    id: 'house', bpm: 124, key: 9, scale: 2, bars: 4, template: 'minloop', seventh: true,
    chords: { file: 'pipe-organ.flac' }, melody: null, bass: { preset: 'Jack Bass' },
    stabs: [[0.5, 0.4], [1.5, 0.4], [2.5, 0.4], [3.5, 0.4]],
    melodySteps: [],
    melodyRest: 0,
    drums: [
      { kit: 'Kick', k: 4, n: 16, vel: 1.0 },
      { kit: 'Clap', k: 2, n: 16, shift: 1, vel: 0.85 },
      { kit: 'Hat', k: 4, n: 16, shift: 0.5, vel: 0.5 },
    ],
    passes: 2,
  },
  {
    id: 'ambient', bpm: 72, key: 0, scale: 1, bars: 8, template: 'canon', seventh: true,
    chords: { file: 'strings-tremolo.flac' }, melody: { file: 'harp.flac', oct: 1 }, bass: { preset: 'Sub Clean' },
    stabs: [[0, 3.9]],
    melodySteps: [
      { step: 0, tone: 4, len: 3.5 }, { step: 2, tone: 2, len: 1.75 },
    ],
    melodyRest: 0.25,
    drums: [],
    passes: 1,
  },
];

export const starterStyle = (id: StarterId) => STYLES.find(s => s.id === id)!;

/** The seed the factory sketches open with: the same genre always opens the same sketch
 *  (this is the seed the tests and the rendered reference audio use). "Generate variation"
 *  in the New project dialog re-rolls it. */
export const STARTER_CANON_SEED = 7;

const LANE_COLORS = { drums: '#e0a44a', bass: '#7c8cf8', chords: '#47b8a8', melody: '#d9678f' } as const;

const factoryFile = (file: string): FactoryFile => {
  const f = FACTORY_FILES.find(x => x.file === file);
  if (!f) throw new Error(`starter: ${file} is not in the standard library`);
  return f;
};

/** The starter-kit sampler channel by rack name; its lib source is the fallback match
 *  (a renamed channel still resolves). Missing kit channels are created (a project
 *  without channels would have had them re-added by migrate — this is belt and braces). */
function kitChannel(p: Project, kit: KitName): { id: Id; ops: Op[] } {
  const [file, name] = STARTER_KIT.find(([, n]) => n === kit)!;
  const byName = p.channels?.find(c => c.kind === 'sample' && c.name === kit);
  if (byName) return { id: byName.id, ops: [] };
  const path = libPath(file);
  const src = p.sources.find(s => s.path === path);
  const bySource = p.channels?.find(c => c.kind === 'sample' && c.source === src?.id);
  if (bySource) return { id: bySource.id, ops: [] };
  const f = factoryFile(file);
  const c: Channel = { id: allocId(), name, color: f.color, kind: 'sample', source: src?.id ?? allocId(), sampler: samplerDefault(), vol: VOL_UNITY, pan: 0, mute: false, solo: false, insert: null, root: f.root };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** A synth channel playing catalog preset `preset` on mixer insert `insert`. */
function synthChannel(p: Project, preset: string, insert: Id, color: string, vol: number): { id: Id; ops: Op[] } {
  const have = p.channels?.find(c => c.kind === 'synth' && c.synth.preset === preset);
  if (have) return { id: have.id, ops: [] };
  const c = { ...newSynthChannel(SYNTH_CATALOG, allocId(), preset, color), insert, vol };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** A sampler channel of an imported one-shot, on mixer insert `insert`: `oct` transposes
 *  what the sketch writes by setting the channel's root note off the sample's natural
 *  pitch (sounding = written + 12·oct). `source` is the id `importAudio` returned. */
function sampleLane(p: Project, lane: Lane, source: Id, insert: Id, color: string, vol: number): { id: Id; ops: Op[] } {
  const bySource = p.channels?.find(c => c.kind === 'sample' && c.source === source);
  if (bySource) return { id: bySource.id, ops: [] };
  const f = factoryFile(lane.file!);
  const c: Channel = { id: allocId(), name: f.name, color: f.color, kind: 'sample', source, sampler: samplerDefault(), vol, pan: 0, mute: false, solo: false, insert, root: f.root - 12 * (lane.oct ?? 0) };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** The melodic lane's channel: the recorded one-shot `src` names (sampler), else the
 *  recipe's synth preset. */
function laneChannel(p: Project, lane: Lane, insert: Id, color: string, vol: number, src?: Id): { id: Id; ops: Op[] } {
  if (lane.file) {
    if (src == null) throw new Error(`starter: ${lane.file} was not imported`);
    return sampleLane(p, lane, src, insert, color, vol);
  }
  return synthChannel(p, lane.preset!, insert, color, vol);
}

/** The standard-library files a style's melodic lanes play, in `StarterSources` order
 *  (the action imports them before composing the batch). */
export const styleFiles = (id: StarterId): string[] => {
  const s = starterStyle(id);
  return [s.chords, s.melody, s.bass].flatMap(l => (l && l.file ? [l.file] : []));
};

/** The imported source ids the file-based lanes play, keyed by lane. */
export interface StarterSources { chords?: Id; melody?: Id; bass?: Id }

/** The chord the sketch plays on scale degree `deg`, as written MIDI notes (C3..B3 base
 *  register — the same register the engine's progression verb spells). */
function chordTones(key: number, scale: number, deg: number, seventh: boolean): number[] {
  const offs: number[] = [];
  const mask = scaleMask(scale);
  for (let k = 0; k < 12; k++) if (mask & (1 << k)) offs.push(k);
  const n = offs.length;
  const idxs = seventh ? [0, 2, 4, 6] : [0, 2, 4];
  return idxs.map(i => {
    const d = deg + i;
    return 48 + key + offs[d % n] + 12 * Math.floor(d / n);
  });
}

/** The chord roots the engine's progression templates cycle through, as written MIDI
 *  notes (the degrees of `template`, one per bar). */
export function progressionRoots(key: number, scale: number, template: string, bars: number): number[] {
  const tpl = PROGRESSION_TEMPLATES.find(([tid]) => tid === template)?.[1] ?? [];
  const offs: number[] = [];
  const mask = scaleMask(scale);
  for (let k = 0; k < 12; k++) if (mask & (1 << k)) offs.push(k);
  const n = offs.length;
  return Array.from({ length: bars }, (_, b) => {
    const deg = tpl[b % tpl.length] ?? 0;
    return 48 + key + offs[deg % n] + 12 * Math.floor(deg / n);
  });
}

/** Deterministic 0..1 for the melody's rests (mulberry32 round; same seed, same rests). */
const seeded = (seed: number, salt: number) => {
  let t = (seed + salt * 0x9E3779B9) | 0;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

/** The recipe math thinks in beats; `Note.step`/`len` are sixteenth steps (model.rs),
 *  so this is the one place beats become steps. Pattern and clip lengths stay in beats. */
const note = (ch: Id, step: number, len: number, p: number | undefined, v: number, trig = false): Note =>
  ({ ch: ch, step: step * 4, len: len * 4, p, v, trig, pan: 0, fine: 0, slide: false, muted: false });

const clip = (id: Id, track: number, start: number, len: number, ref: Id) =>
  ({ id, track, start, len, offset: 0, kind: 'pat' as const, ref, muted: false, gain: 1, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false });

/** The whole sketch as one op batch (one undo step on the fresh project). `src` names
 *  the imported sources the file-based lanes play (`styleFiles`, imported by the action
 *  like every sample); the melody/bass/chords are written note by note from the recipe
 *  and the progression template's degrees. Seeds drive only the melody's rests and the
 *  drum velocity shades, so same `seed` produces the same music. */
export function starterOps(p: Project, id: StarterId, seed: number, src: StarterSources = {}): Op[] {
  const style = starterStyle(id);
  const ops: Op[] = [];
  const push = (...made: Op[]) => ops.push(...made);

  // mixer inserts per lane (the kit already sits on 1–4): the user can mix each lane
  // without opening its channel, and stems keep the lanes apart
  const ins = (insId: Id, name: string, color: string, reverb: number) => {
    push({ op: 'putInsert', insert: { id: insId, name, color, vol: VOL_UNITY, pan: 0, muted: false, solo: false, fx: [] } });
    if (reverb > 0) {
      const fx: Fx = { id: allocId(), type: 'reverb', bypass: false, mix: reverb, params: {} };
      push({ op: 'putFx', insertId: insId, fx });
    }
  };
  ins(5, 'Bass', LANE_COLORS.bass, 0);
  ins(6, 'Chords', LANE_COLORS.chords, 0.25);
  const hasMelody = style.melody != null && style.melodySteps.length > 0;
  if (hasMelody) ins(7, 'Melody', LANE_COLORS.melody, 0.3);

  const chords = laneChannel(p, style.chords, 6, LANE_COLORS.chords, 1.0, src.chords);
  push(...chords.ops);
  const melody = hasMelody ? laneChannel(p, style.melody!, 7, LANE_COLORS.melody, 0.95, src.melody) : null;
  if (melody) push(...melody.ops);
  const bass = laneChannel(p, style.bass, 5, LANE_COLORS.bass, 1.0, src.bass);
  push(...bass.ops);

  // drums: the scaled euclid grid per voice; `shift` beats move the whole voice (a
  // backbeat is shift 1 — the rotation collapses unless it is computed on the scaled span)
  const voices = style.drums.map(v => {
    const ch = kitChannel(p, v.kit);
    push(...ch.ops);
    const k = v.k * style.bars, n = v.n * style.bars;
    const rot = v.shift ? Math.round(v.shift * n / (style.bars * 4)) : 0;
    return { ch: ch.id, k, n, rotate: rot, vel: v.vel };
  });
  const len = style.bars * 4;
  const lane = (name: string, color: string, notes: Note[]): Pattern =>
    ({ id: allocId(), name, color, len, minLen: len, notes, bar: 4, ...(style.swing ? { swing: style.swing } : {}) });

  // trap's halftime clap lands where a grid cannot: written straight into the pattern
  // (a kit without a Clap channel gets one, in the same undo step as the rest)
  const clap = id === 'trap' ? kitChannel(p, 'Clap') : null;
  if (clap) push(...clap.ops);
  const trapClaps: Note[] = clap
    ? [2, 2 + style.bars * 4 / 2].map(step => note(clap.id, step, 0.3, undefined, 0.9, true))
    : [];
  const patDrums = style.drums.length || trapClaps.length ? lane('Drums', LANE_COLORS.drums, trapClaps) : null;

  // chords: the template's degrees spelled directly (a root's offset is not the degree —
  // inverting through the pitch once spelled half the progressions from the wrong degree)
  const roots = progressionRoots(style.key, style.scale, style.template, style.bars);
  const tpl = PROGRESSION_TEMPLATES.find(([tid]) => tid === style.template)?.[1] ?? [];
  const chordNotes: Note[] = roots.flatMap((root, bar) =>
    style.stabs.map(([step, noteLen]) =>
      chordTones(style.key, style.scale, tpl[bar % tpl.length] ?? 0, style.seventh)
        .map((midi, i) => note(chords.id, bar * 4 + step, noteLen, midi, i === 0 ? 0.9 : 0.8)))).flat();
  const patChords = lane('Chords', LANE_COLORS.chords, chordNotes);

  // bass: follows the kick's grid (the genre's groove), the bar's root an octave down
  const kick = style.drums.find(v => v.kit === 'Kick');
  const bassSteps: number[] = [];
  if (kick) {
    for (let bar = 0; bar < style.bars; bar++) {
      const onsets = euclideanOnsets(kick.k, kick.n, Math.round((kick.shift ?? 0) * kick.n / 4));
      const slot = 4 / kick.n;
      onsets.forEach((on, i) => { if (on) bassSteps.push(bar * 4 + i * slot); });
    }
  } else {
    for (let bar = 0; bar < style.bars; bar++) bassSteps.push(bar * 4);
  }
  const bassNotes: Note[] = bassSteps.map((step, i) => {
    const bar = Math.min(style.bars - 1, Math.floor(step / 4));
    const pitch = progressionRoots(style.key, style.scale, style.template, style.bars)[bar] - 12;
    const house = id === 'house';
    return note(bass.id, step, house ? 0.35 : 1.25, house && i % 4 === 3 ? pitch + 12 : pitch, house ? 0.9 : 0.95, false);
  });
  const patBass = lane('Bass', LANE_COLORS.bass, bassNotes);

  // melody: chord-tone steps with seeded rests, an octave above the written register. The
  // phrase (`melodyBars`, default one bar) repeats whole across the pattern, and each note
  // takes the chord of the bar it sounds in — a step past the bar line follows the next
  // chord, never the one it was written against; a phrase tail past the pattern end drops.
  const phraseBars = style.melodyBars ?? 1;
  let restSalt = 0;
  const melodyNotes: Note[] = hasMelody && melody
    ? Array.from({ length: Math.ceil(style.bars / phraseBars) }, (_, phrase) =>
        style.melodySteps.flatMap(ms => {
          if (seeded(seed, ++restSalt) < style.melodyRest) return [];
          const at = phrase * phraseBars * 4 + ms.step;
          if (at >= len) return [];
          const tones = chordTones(style.key, style.scale, tpl[Math.floor(at / 4) % tpl.length] ?? 0, style.seventh);
          const wide = tones.concat(tones[0] + 12); // the octave the melody steps can reach
          return [note(melody.id, at, ms.len, wide[Math.min(ms.tone, wide.length - 1)] + 12, 0.75)];
        })).flat()
    : [];
  const patMelody = hasMelody ? lane('Melody', LANE_COLORS.melody, melodyNotes) : null;

  push(...[patDrums, patBass, patChords, patMelody].flatMap(l => l ? [{ op: 'putPattern', pattern: l } as Op] : []));

  push({ op: 'setBpm', bpm: style.bpm });
  push({ op: 'setKey', key: style.key, scale: style.scale });

  if (patDrums && voices.length) {
    push({ op: 'transformNotes', pattern: patDrums.id, seed, verb: { kind: 'euclidDrums', voices, bars: style.bars } });
  }

  const lanes: [Pattern | null, number][] = [[patDrums, 0], [patBass, 1], [patChords, 2], [patMelody, 3]];
  const clips = lanes.flatMap(([l, track]) => l
    ? Array.from({ length: style.passes }, (_, pass) => clip(allocId(), track, pass * len, len, l.id))
    : []);
  push({ op: 'putClips', clips });

  return ops;
}
