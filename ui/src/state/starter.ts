// The Song Starter: one op batch that turns the fresh project into a playable genre
// sketch. The lanes are instruments the genre names would promise — recorded one-shots
// from the standard library (piano, organ, strings, harp, kalimba, an 808) where the
// genre wants real instruments, synth presets from the engine's own catalog
// (api/synthCatalog.ts is generated from crates/engine/src/poly) where its voice really
// is a synth (trap's pad, house's keys, pluck and bass) — every lane on
// its own mixer insert, all written as editable patterns, never baked audio. The rhythms are beat math here, not the seeded generators: bass follows
// the kick (house's sits between the kicks), house stabs are syncopated, and the melody picks
// chord tones, so the sketch grooves like a song rather than a scale exercise. Same
// seed, same sketch: the seed drives only the melody's rests (mulberry32) and the drum
// velocity shades (the engine's euclidDrums verb).
import { SYNTH_CATALOG } from '../api/synthCatalog';
import { FACTORY_FILES, STARTER_KIT, libPath, type FactoryFile } from '../lib/factory';
import { scaleMask } from '../lib/pitch';
import { PROGRESSION_TEMPLATES } from '../lib/transforms';
import { newSynthChannel } from '../lib/synth';
import { keysInstrument } from '../lib/keysCatalog';
import { KEYS_DYNAMICS, samplerDefault, VOL_UNITY, type Channel, type Fx, type Id, type Note, type Op, type Pattern, type Project } from '../api/types';
import { allocId, plain } from './store';

export type StarterId = 'trap' | 'house' | 'lofi';

/** A drum voice by its Channel Rack name. The first four are a new project's kit channels
 *  (`addStarterKit`), re-pointed at the genre's sample; the others are added when used. */
export type KitName = 'Kick' | 'Snare' | 'Clap' | 'Hat' | 'Open Hat' | 'Perc';
const KIT_ORDER: KitName[] = ['Kick', 'Snare', 'Clap', 'Hat', 'Open Hat', 'Perc'];

/** One drum voice: the sixteenth steps (0..15) it hits in every bar and its velocity
 *  (`accent` steps a little louder). Written out rather than generated, so the guided
 *  start can show the same steps as hints. */
export interface KitVoice { kit: KitName; steps: number[]; vel: number; accent?: number[] }

/** A melody step: `step` beats into the bar, `tone` indexes the chord's stack (0 root,
 *  1 third, 2 fifth, 3 seventh, 4 octave), `len` in beats. */
interface MelodyStep { step: number; tone: number; len: number }

/** A melodic lane's sound: a recorded one-shot from the standard library (`file`, pitched
 *  by the channel's root note, `oct` octaves above the written register) or a synth
 *  preset from the catalog (where the genre's voice really is a synth). */
interface Lane { preset?: string; file?: string; keys?: string; oct?: number }

interface StarterStyle {
  bpm: number;
  /** MIDI key 0..11 and `pitch.rs` scale id for the chords and melody. */
  key: number; scale: number;
  bars: number;
  /** `PROGRESSION_TEMPLATES` id; a named template cycles, so the chords are known. */
  template: string;
  seventh: boolean;
  /** Add the major ninth where the scale has one over the chord root (house's m9/maj9;
   *  a minor ninth would rub, so that chord stays a seventh). */
  ninth?: boolean;
  /** Voice the chords downward: a chord whose root reaches this MIDI note drops an octave,
   *  so the stabs stay in one dark register instead of climbing (house). */
  chordCeil?: number;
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
  /** Lane levels in dB (defaults: drums 0, bass -2, chords -6, melody -8): the drums lead. */
  mix?: { drums?: number; bass?: number; chords?: number; melody?: number };
  /** The genre's drum samples (standard-library files) per kit voice. */
  kit: Partial<Record<KitName, string>>;
  drums: KitVoice[];
  /** Whole passes of the patterns on the playlist (2 = the sketch plays twice). */
  passes: number;
  swing?: number;
  /** The bass's own sixteenth steps per bar and length in steps (default: on the kick,
   *  held to the next one) and octave below the written chord register (default 1). */
  bass16?: { steps: number[]; len: number; oct: number };
  /** Effects after the lane reverbs, per lane insert (house's pump, drive and delay). */
  fx?: Partial<Record<'bass' | 'chords' | 'melody', { type: string; params: Record<string, number> }[]>>;
}

const EIGHTHS = [0, 2, 4, 6, 8, 10, 12, 14];
/** The fader position for `db` (cube law: 0.7937 = 0 dB, 1.0 = +6 dB). */
export const fader = (db: number) => Math.min(1, Math.cbrt(10 ** (db / 20) / 2));

export const STYLES: (StarterStyle & { id: StarterId })[] = [
  {
    id: 'trap', bpm: 140, key: 5, scale: 2, bars: 4, template: 'andalusian', seventh: false,
    chords: { preset: 'Pad Dark' }, melody: { keys: 'grand-piano' }, bass: { file: 'bass-808-plugg.flac', oct: -1 },
    stabs: [[0, 3.75]],
    melodySteps: [
      { step: 0, tone: 4, len: 1.5 }, { step: 1.5, tone: 1, len: 1 }, { step: 2.5, tone: 2, len: 1.5 },
    ],
    melodyRest: 0.4,
    mix: { bass: -5, chords: -8, melody: -10 },
    kit: { Kick: 'kick-trap-tight.flac', Snare: 'snare-trap-sharp.flac', Clap: 'clap-hand-soft.flac', Hat: 'hat-trap-metal.flac' },
    drums: [
      { kit: 'Kick', steps: [0, 7, 10], vel: 1.0 },
      { kit: 'Snare', steps: [8], vel: 0.9 },
      { kit: 'Clap', steps: [8], vel: 0.6 },
      { kit: 'Hat', steps: [0, 2, 4, 6, 8, 10, 12, 13, 14, 15], vel: 0.5, accent: [0, 8] },
    ],
    passes: 2,
  },
  {
    // current deep/tech house (MusicRadar, Native Instruments guides): a short kick on every
    // beat, the bass in the gaps between kicks and ducked by them, syncopated m9 stabs, a
    // sparse call-and-response hook, a 16th shaker and a little swing
    id: 'house', bpm: 124, key: 9, scale: 2, bars: 4, template: 'doowop', seventh: true, ninth: true, chordCeil: 60,
    chords: { preset: 'Keys Soft' }, melody: { preset: 'Pluck Future' }, bass: { preset: 'Warm Bass' },
    stabs: [[0.75, 0.5], [1.5, 0.5], [2.5, 0.5], [3.5, 0.375]],
    // the hook answers in every second bar
    melodySteps: [
      { step: 4.5, tone: 3, len: 0.25 }, { step: 5, tone: 4, len: 0.25 }, { step: 5.75, tone: 3, len: 0.5 },
      { step: 6.5, tone: 2, len: 0.25 }, { step: 7, tone: 3, len: 0.5 },
    ],
    melodyBars: 2,
    melodyRest: 0.1,
    mix: { drums: 0, bass: -3, chords: -9, melody: -12 },
    kit: { Kick: 'kick-808-short.flac', Clap: 'clap-group-2.flac', Hat: 'hat-trap-tight.flac', 'Open Hat': 'hat-trap-open-short.flac', Perc: 'shaker-small.flac' },
    drums: [
      { kit: 'Kick', steps: [0, 4, 8, 12], vel: 1.0 },
      { kit: 'Clap', steps: [4, 12], vel: 0.9 },
      { kit: 'Hat', steps: [1, 3, 5, 7, 9, 11, 13, 15], vel: 0.42, accent: [3, 7, 11, 15] },
      { kit: 'Open Hat', steps: [2, 6, 10, 14], vel: 0.6 },
      { kit: 'Perc', steps: [0, 2, 4, 6, 8, 10, 12, 14, 15], vel: 0.25, accent: [0, 4, 8, 12] },
    ],
    bass16: { steps: [2, 6, 10, 14], len: 2.5, oct: 2 },
    fx: {
      bass: [
        { type: 'pump', params: { curve: 0, hi: 0, hold: 60, len: 1, lo: 100, mix: 80, slope: 0, split: 0, thr: -24, trig: 0, xover: 150 } },
        { type: 'sat', params: { auto: 1, drive: 20, highcut: 20000, hq: 0, lowcut: 10, mix: 100, out: 2.5, punish: 0, steep: 0, style: 0, thump: 0, tone: 0 } },
      ],
      chords: [{ type: 'pump', params: { curve: 0, hi: 0, hold: 60, len: 1, lo: 100, mix: 45, slope: 0, split: 0, thr: -24, trig: 0, xover: 150 } }],
      melody: [{ type: 'delay', params: { beats: 0.75, bits: 24, cutoff: 6000, diff: 0, dist: 1, dry: 100, dspread: 50, duck: 0, fb: 35, ftype: 1, input: 100, keep: 0, knee: 50, level: 0, mcut: 0, mix: 14, model: 1, mtime: 0, offset: 0, pan: -60, rate: 0.5, res: 0, smooth: 40, spread: 100, srate: 48000, sym: 0, sync: 0, time: 375, tone: 0 } }],
    },
    passes: 2, swing: 0.16,
  },
  {
    id: 'lofi', bpm: 82, key: 9, scale: 2, bars: 4, template: 'minloop', seventh: true,
    chords: { preset: 'EP FM' }, melody: { keys: 'grand-piano', oct: 1 }, bass: { preset: 'Warm Bass' },
    stabs: [[0, 3.75]],
    melodySteps: [
      { step: 0, tone: 0, len: 0.75 }, { step: 1.5, tone: 2, len: 0.5 }, { step: 2.5, tone: 4, len: 0.75 },
      { step: 4, tone: 3, len: 0.5 }, { step: 5.5, tone: 1, len: 0.75 }, { step: 7, tone: 0, len: 0.75 },
    ],
    melodyBars: 2,
    melodyRest: 0.35,
    mix: { drums: 2, bass: -8, chords: -7, melody: -7 },
    kit: { Kick: 'kick-rock-tape.flac', Snare: 'snare-rock-tape.flac', Hat: 'hat-rock-warm.flac', 'Open Hat': 'hat-open-choked.flac', Perc: 'shaker-small.flac' },
    drums: [
      { kit: 'Kick', steps: [0, 7, 10], vel: 0.9 },
      { kit: 'Snare', steps: [4, 12], vel: 0.75 },
      { kit: 'Hat', steps: EIGHTHS, vel: 0.4, accent: [0, 8] },
      { kit: 'Open Hat', steps: [14], vel: 0.4 },
      { kit: 'Perc', steps: [3, 11], vel: 0.35 },
    ],
    passes: 2, swing: 0.14,
  },
];

export const starterStyle = (id: StarterId) => STYLES.find(s => s.id === id)!;

/** The seed the factory sketches open with: the same genre always opens the same sketch
 *  (this is the seed the tests and the rendered reference audio use). "Generate variation"
 *  in the New project dialog re-rolls it. */
export const STARTER_CANON_SEED = 7;

/** The rack's filter groups the sketch sorts its channels into (FL's channel filter). */
export const DRUMS = 'Drums', INSTRUMENTS = 'Instruments';

const LANE_COLORS = { drums: '#e0a44a', bass: '#7c8cf8', chords: '#47b8a8', melody: '#d9678f' } as const;

const factoryFile = (file: string): FactoryFile => {
  const f = FACTORY_FILES.find(x => x.file === file);
  if (!f) throw new Error(`starter: ${file} is not in the standard library`);
  return f;
};

/** The kit channel `kit` names in the rack: the existing one by name (a new project's
 *  Kick/Clap/Hat/Snare), re-pointed at `source` when the genre brings its own sample, or a
 *  new sampler channel when the project has none by that name. Without a `source` the
 *  new project's own kit sample is kept. */
function kitChannel(p: Project, kit: KitName, source?: Id, file?: string, vol = VOL_UNITY): { id: Id; ops: Op[] } {
  const have = p.channels?.find(c => c.kind === 'sample' && c.name === kit);
  if (have && have.kind === 'sample') {
    if ((source == null || have.source === source) && have.group === DRUMS && have.vol === vol) return { id: have.id, ops: [] };
    return { id: have.id, ops: [{ op: 'putChannel', channel: { ...plain(have), source: source ?? have.source, group: DRUMS, vol } }] };
  }
  const base = STARTER_KIT.find(([, n]) => n === kit)?.[0];
  const f = factoryFile(file ?? base ?? 'hat-808-open.flac');
  const src = source ?? p.sources.find(x => x.path === libPath(f.file))?.id ?? allocId();
  const c: Channel = { id: allocId(), name: kit, group: DRUMS, color: f.color, kind: 'sample', source: src, sampler: samplerDefault(), vol, pan: 0, mute: false, solo: false, insert: null, root: f.root };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** A synth channel playing catalog preset `preset` on mixer insert `insert`. */
function synthChannel(p: Project, preset: string, insert: Id, color: string, vol: number): { id: Id; ops: Op[] } {
  const have = p.channels?.find(c => c.kind === 'synth' && c.synth.preset === preset);
  if (have) return { id: have.id, ops: [] };
  const c = { ...newSynthChannel(SYNTH_CATALOG, allocId(), preset, color), insert, vol, group: INSTRUMENTS };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** A sampler channel of an imported one-shot, on mixer insert `insert`: `oct` transposes
 *  what the sketch writes by setting the channel's root note off the sample's natural
 *  pitch (sounding = written + 12·oct). `source` is the id `importAudio` returned. */
function sampleLane(p: Project, lane: Lane, source: Id, insert: Id, color: string, vol: number): { id: Id; ops: Op[] } {
  const bySource = p.channels?.find(c => c.kind === 'sample' && c.source === source);
  if (bySource) return { id: bySource.id, ops: [] };
  const f = factoryFile(lane.file!);
  const c: Channel = { id: allocId(), name: f.name, group: INSTRUMENTS, color: f.color, kind: 'sample', source, sampler: samplerDefault(), vol, pan: 0, mute: false, solo: false, insert, root: f.root - 12 * (lane.oct ?? 0) };
  return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
}

/** The melodic lane's channel: the recorded one-shot `src` names (sampler), else the
 *  recipe's synth preset. */
function laneChannel(p: Project, lane: Lane, insert: Id, color: string, vol: number, src?: Id): { id: Id; ops: Op[] } {
  if (lane.keys) {
    const c: Channel = { id: allocId(), name: keysInstrument(lane.keys)?.name ?? lane.keys, group: INSTRUMENTS, color, kind: 'keys', keys: { instrument: lane.keys, dynamics: KEYS_DYNAMICS.def }, vol, pan: 0, mute: false, solo: false, insert, root: 60 };
    return { id: c.id, ops: [{ op: 'putChannel', channel: c }] };
  }
  if (lane.file) {
    if (src == null) throw new Error(`starter: ${lane.file} was not imported`);
    return sampleLane(p, lane, src, insert, color, vol);
  }
  return synthChannel(p, lane.preset!, insert, color, vol);
}

/** The standard-library files a style plays (melodic lanes, then the kit), in the order
 *  the action imports them before composing the batch. */
export const styleFiles = (id: StarterId): string[] => {
  const s = starterStyle(id);
  const lanes = [s.chords, s.melody, s.bass].flatMap(l => (l && l.file ? [l.file] : []));
  return [...new Set([...lanes, ...KIT_ORDER.flatMap(k => s.kit[k] ? [s.kit[k]!] : [])])];
};

/** The imported source ids the file-based lanes and the kit play. */
export interface StarterSources { chords?: Id; melody?: Id; bass?: Id; kit?: Partial<Record<KitName, Id>> }

/** Maps `importAudio`'s source ids (in `styleFiles` order) onto the style's lanes. */
export function starterSources(id: StarterId, files: string[], ids: Id[]): StarterSources {
  const s = starterStyle(id), by = new Map(files.map((f, k) => [f, ids[k]]));
  const src: StarterSources = { kit: {} };
  if (s.chords.file) src.chords = by.get(s.chords.file);
  if (s.melody?.file) src.melody = by.get(s.melody.file);
  if (s.bass.file) src.bass = by.get(s.bass.file);
  for (const k of KIT_ORDER) if (s.kit[k]) src.kit![k] = by.get(s.kit[k]!);
  return src;
}

/** The chord the sketch plays on scale degree `deg`, as written MIDI notes (C3..B3 base
 *  register — the same register the engine's progression verb spells). */
function chordTones(key: number, scale: number, deg: number, seventh: boolean, ninth = false): number[] {
  const offs: number[] = [];
  const mask = scaleMask(scale);
  for (let k = 0; k < 12; k++) if (mask & (1 << k)) offs.push(k);
  const n = offs.length;
  const at = (i: number) => { const d = deg + i; return 48 + key + offs[d % n] + 12 * Math.floor(d / n); };
  const tones = (seventh ? [0, 2, 4, 6] : [0, 2, 4]).map(at);
  if (ninth && at(8) - tones[0] === 14) tones.push(at(8));
  return tones;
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

/** The sketch's parts, apart, so the guided start can hand them out a step at a time:
 *  `setup` (inserts, channels, the kit's samples, tempo and key) and one pattern per lane
 *  with its notes. `drumBars` sets the drum pattern's length (the guided start teaches a
 *  one-bar beat; the sketch writes the whole form). */
export interface StarterPlan {
  setup: Op[];
  drums: Pattern; bass: Pattern; chords: Pattern; melody: Pattern | null;
  /** The kit channel per voice the recipe plays. */
  kit: Partial<Record<KitName, Id>>;
  /** Lane channels (the guided start selects them). */
  ch: { bass: Id; chords: Id; melody: Id | null };
}

/** The drum hits of one voice over `bars` bars: the recipe's steps every bar, the hats'
 *  velocities shaded by the seed so a loop does not sound like a machine gun. */
export function drumNotes(v: KitVoice, ch: Id, bars: number, seed: number): Note[] {
  const out: Note[] = [];
  for (let bar = 0; bar < bars; bar++) {
    for (const st of v.steps) {
      const shade = v.kit === 'Hat' ? (seeded(seed, bar * 16 + st + 101) - 0.5) * 0.12 : 0;
      const vel = Math.min(1, Math.max(0.05, v.vel + (v.accent?.includes(st) ? 0.15 : 0) + shade));
      out.push(note(ch, bar * 4 + st / 4, 0.25, undefined, Math.round(vel * 100) / 100, true));
    }
  }
  return out;
}

export function starterPlan(p: Project, id: StarterId, seed: number, src: StarterSources = {}, drumBars?: number): StarterPlan {
  const style = starterStyle(id);
  const setup: Op[] = [];
  const push = (...made: Op[]) => setup.push(...made);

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
  for (const [lane, insId] of [['bass', 5], ['chords', 6], ['melody', 7]] as const) {
    if (lane === 'melody' && !hasMelody) continue;
    for (const f of style.fx?.[lane] ?? []) push({ op: 'putFx', insertId: insId, fx: { id: allocId(), type: f.type, bypass: false, mix: 1, params: { ...f.params } } as Fx });
  }

  const mix = { drums: 0, bass: -2, chords: -6, melody: -8, ...style.mix };
  const chords = laneChannel(p, style.chords, 6, LANE_COLORS.chords, fader(mix.chords), src.chords);
  push(...chords.ops);
  const melody = hasMelody ? laneChannel(p, style.melody!, 7, LANE_COLORS.melody, fader(mix.melody), src.melody) : null;
  if (melody) push(...melody.ops);
  const bass = laneChannel(p, style.bass, 5, LANE_COLORS.bass, fader(mix.bass), src.bass);
  push(...bass.ops);

  // the kit: every voice the recipe plays, on the genre's own sample where it has one
  const kit: Partial<Record<KitName, Id>> = {};
  for (const v of style.drums) {
    if (kit[v.kit] != null) continue;
    const ch = kitChannel(p, v.kit, src.kit?.[v.kit], style.kit[v.kit], fader(mix.drums));
    push(...ch.ops);
    kit[v.kit] = ch.id;
  }
  // the new project's kit voices the genre does not play leave the rack (trap has no snare)
  for (const [, name] of STARTER_KIT) {
    if (kit[name as KitName] != null) continue;
    const c = p.channels?.find(x => x.kind === 'sample' && x.name === name);
    if (c && !p.patterns.some(pt => pt.notes.some(n => n.ch === c.id))) push({ op: 'removeChannel', id: c.id });
  }

  // the playlist rows the lanes play on carry the lanes' names (the sketch's clips go there)
  ['Drums', 'Bass', 'Chords', 'Melody'].forEach((name, i) => {
    const tr = p.tracks[i];
    if (tr && tr.name !== name) push({ op: 'putTrack', track: { ...plain(tr), name } });
  });
  push({ op: 'setBpm', bpm: style.bpm });
  push({ op: 'setKey', key: style.key, scale: style.scale });

  const len = style.bars * 4;
  const lane = (name: string, color: string, notes: Note[], beats = len): Pattern =>
    ({ id: allocId(), name, color, len: beats, minLen: beats, notes, bar: 4, ...(style.swing ? { swing: style.swing } : {}) });

  const dBars = drumBars ?? style.bars;
  const patDrums = lane('Drums', LANE_COLORS.drums, style.drums.flatMap(v => drumNotes(v, kit[v.kit]!, dBars, seed)), dBars * 4);

  // chords: the template's degrees spelled directly (a root's offset is not the degree —
  // inverting through the pitch once spelled half the progressions from the wrong degree)
  const roots = progressionRoots(style.key, style.scale, style.template, style.bars);
  const tpl = PROGRESSION_TEMPLATES.find(([tid]) => tid === style.template)?.[1] ?? [];
  const chordNotes: Note[] = roots.flatMap((_root, bar) =>
    style.stabs.map(([step, noteLen]) =>
      chordTones(style.key, style.scale, tpl[bar % tpl.length] ?? 0, style.seventh, style.ninth)
        .map((midi, i, all) => note(chords.id, bar * 4 + step, noteLen, midi - (style.chordCeil != null && all[0] >= style.chordCeil ? 12 : 0), i === 0 ? 0.9 : 0.8)))).flat();
  const patChords = lane('Chords', LANE_COLORS.chords, chordNotes);

  // bass: follows the kick (the genre's groove), the bar's root an octave down — or, where
  // the recipe gives its own steps (house), sits between the kicks so the two never mask
  const kick = style.drums.find(v => v.kit === 'Kick');
  const own = style.bass16;
  const bassSteps: number[] = [];
  for (let bar = 0; bar < style.bars; bar++) {
    for (const st of own ? own.steps : kick ? kick.steps : [0]) bassSteps.push(bar * 4 + st / 4);
  }
  const bassNotes: Note[] = bassSteps.map((step, i) => {
    const bar = Math.min(style.bars - 1, Math.floor(step / 4));
    let pitch = roots[bar] - 12 * (own?.oct ?? 1);
    while (pitch < 28) pitch += 12; // below E1 a bass is felt, not heard
    const next = bassSteps[i + 1] ?? len;
    const hold = own ? Math.min(own.len / 4, next - step) : Math.max(0.25, Math.min(1.5, next - step - 0.05));
    return note(bass.id, step, hold, pitch, own ? 0.9 : 0.95, false);
  });
  const patBass = lane('Bass', LANE_COLORS.bass, bassNotes);

  // melody: chord-tone steps with seeded rests, an octave above the written register. The
  // phrase (`melodyBars`, default one bar) repeats whole across the pattern, and each note
  // takes the chord of the bar it sounds in — a step past the bar line follows the next
  // chord, never the one it was written against; a phrase tail past the pattern end drops.
  const phraseBars = style.melodyBars ?? 1;
  // a synth preset has no root note to carry `oct` (a sample lane's does): its notes move
  const presetOct = style.melody && !style.melody.file ? 12 * (style.melody.oct ?? 0) : 0;
  let restSalt = 0;
  const melodyNotes: Note[] = hasMelody && melody
    ? Array.from({ length: Math.ceil(style.bars / phraseBars) }, (_, phrase) =>
        style.melodySteps.flatMap(ms => {
          if (seeded(seed, ++restSalt) < style.melodyRest) return [];
          const at = phrase * phraseBars * 4 + ms.step;
          if (at >= len) return [];
          const tones = chordTones(style.key, style.scale, tpl[Math.floor(at / 4) % tpl.length] ?? 0, style.seventh, style.ninth);
          const wide = tones.concat(tones[0] + 12); // the octave the melody steps can reach
          return [note(melody.id, at, ms.len, wide[Math.min(ms.tone, wide.length - 1)] + 12 + presetOct, 0.75)];
        })).flat()
    : [];
  const patMelody = hasMelody ? lane('Melody', LANE_COLORS.melody, melodyNotes) : null;

  return { setup, drums: patDrums, bass: patBass, chords: patChords, melody: patMelody, kit, ch: { bass: bass.id, chords: chords.id, melody: melody?.id ?? null } };
}

/** Playlist clips laying `pats` (track order) end to end for `beats` beats (the last one
 *  cut to fit). */
export function laneClips(pats: (Pattern | null)[], beats: number, from = 0): Op {
  const clips = pats.flatMap((pt, track) => {
    if (!pt) return [];
    const n = Math.max(1, Math.ceil(beats / pt.len - 1e-9));
    return Array.from({ length: n }, (_, k) => clip(allocId(), track, from + k * pt.len, Math.min(pt.len, beats - k * pt.len), pt.id));
  });
  return { op: 'putClips', clips };
}

/** The whole sketch as one op batch (one undo step on the fresh project). `src` names
 *  the imported sources the file-based lanes and the kit play (`styleFiles`, imported by
 *  the action like every sample); everything else is written note by note from the
 *  recipe and the progression template's degrees. The seed drives only the melody's
 *  rests and the hats' velocity shades, so the same `seed` produces the same music. */
export function starterOps(p: Project, id: StarterId, seed: number, src: StarterSources = {}): Op[] {
  const style = starterStyle(id);
  const plan = starterPlan(p, id, seed, src);
  const pats = [plan.drums, plan.bass, plan.chords, plan.melody];
  return [
    ...plan.setup,
    ...pats.flatMap(pt => pt ? [{ op: 'putPattern', pattern: pt } as Op] : []),
    laneClips(pats, style.bars * 4 * style.passes),
  ];
}
