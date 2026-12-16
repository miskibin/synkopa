// Contextual "Start for me" note/chord suggestions for empty Piano roll channels.
//
// Phase 1 (`detectSuggestionContext`) is purely synchronous and cheap: it checks whether the
// active channel is empty, classifies its musical role (bass vs chords), and inspects the
// pattern/playlist for usable context (kick hits, MIDI chords, tonal audio clips, melody).
//
// Phase 2 (`generateSuggestions`) runs only when the user clicks "Start for me": it reuses the
// existing backend chord analyzer (`chordsAnalyze`) and harmonizer (`harmonizePlan` /
// `harmonizeSong`), builds 2-3 musical variations, and returns plain `Note[]` ready for a
// single undoable `putNotes` op.
import type {
  Channel,
  ChordAnalysis,
  ChordDetail,
  ChordQuality,
  ChordSegment,
  Clip,
  HarmonizePlanArgs,
  HarmonizeSongArgs,
  HarmonyPlan,
  Id,
  Note,
  Pattern,
  Project,
} from '../api/types';
import { chordsOfNotes, type Sounding } from './chordCoach';
import { chordName, chordsIn, keyUsesFlats, voiceChord } from './chords';
import { factoryFile } from './factory';
import { scaleMask } from './pattern';
import { pitchClass, playedNotes } from './projectKey';
import { channelIcon, sampleIcon, trackIcon, type SourceOf } from '../ui/instIcons';

export type SuggestRole = 'bass' | 'chords';

export type SuggestHintKind =
  | 'kickChords'
  | 'kickAudio'
  | 'kickMelody'
  | 'kickKey'
  | 'chords'
  | 'audio'
  | 'harmonize';

export interface ChordSpan {
  startStep: number;
  lenSteps: number;
  root: number;
  quality: ChordQuality;
  name: string;
}

export interface SuggestionContext {
  role: SuggestRole;
  patSteps: number;
  rangeFrom: number;
  rangeTo: number;
  /** Song beat that corresponds to pattern step 0 (accounts for a slipped clip's offset). */
  originBeat: number;
  kickSteps: number[];
  midiChords: ChordSpan[];
  audioClip: { id: Id; name: string; start: number; end: number; cacheKey: string } | null;
  melody:
    | { kind: 'pattern'; patternId: Id; channelId: Id; name: string }
    | { kind: 'song'; from: number; to: number }
    | null;
  key: { root: number; minor: boolean } | null;
  hintKind: SuggestHintKind;
  hintName?: string;
}

export type VariationLabelKind =
  | 'kickSync'
  | 'kickOctave'
  | 'sustained'
  | 'chordRoots'
  | 'pulse'
  | 'sampleChords'
  | 'barChords'
  | 'rhythmic'
  | 'voiced'
  | 'upperVoicing'
  | 'harmonyAlt';

export interface SuggestionVariation {
  id: string;
  labelKind: VariationLabelKind;
  /** Optional musical label (e.g. Roman numerals from Harmonize). */
  detail?: string;
  notes: Note[];
}

export interface SuggestionPlan {
  role: SuggestRole;
  hintKind: SuggestHintKind;
  hintName?: string;
  chordsSummary?: string;
  variations: SuggestionVariation[];
}

export interface SuggestBackend {
  chordsAnalyze(clipId: Id, detail?: ChordDetail, structure?: boolean): Promise<ChordAnalysis>;
  harmonizePlan(args: HarmonizePlanArgs): Promise<HarmonyPlan>;
  harmonizeSong(args: HarmonizeSongArgs): Promise<HarmonyPlan>;
}

const KICK_RE = /\b(kicks?|stopa)\b/i;
const BASS_RE = /bass|\bbas\b|\bbasy?\b|808|\bsub\b/i;
const EXCLUDE_CHORD_RE = /\b(lead|arp|solo|fx|riser|sweep|noise|impact|drum|kick|snare|hat|clap|perc|vocal|vox)\b/i;

const CHORD_CACHE_MAX = 16;
const chordCache = new Map<string, ChordAnalysis>();

/** Clears the cached audio chord analysis results (used by tests). */
export function clearSuggestCache(): void {
  chordCache.clear();
}

function cacheGet(key: string): ChordAnalysis | undefined {
  const hit = chordCache.get(key);
  if (!hit) return undefined;
  // Refresh LRU order.
  chordCache.delete(key);
  chordCache.set(key, hit);
  return hit;
}

function cacheSet(key: string, val: ChordAnalysis): void {
  if (chordCache.has(key)) chordCache.delete(key);
  else if (chordCache.size >= CHORD_CACHE_MAX) {
    const oldest = chordCache.keys().next().value;
    if (oldest !== undefined) chordCache.delete(oldest);
  }
  chordCache.set(key, val);
}

function sourceLookup(p: Project): SourceOf {
  const byId = new Map(p.sources.map(s => [s.id, s]));
  return id => byId.get(id);
}

/** True if `c` is a kick drum channel (by standard-library group or name). */
export function isKickChannel(c: Channel, srcOf: SourceOf): boolean {
  const s = c.kind === 'sample' && c.source != null ? srcOf(c.source) : undefined;
  if (s?.path && factoryFile(s.path)?.group === 'Kicks') return true;
  return KICK_RE.test(c.name) || (s != null && KICK_RE.test(s.name));
}

/** Classifies a channel into a suggestion role, or null when suggestions do not apply. */
export function suggestRole(c: Channel, p: Project): SuggestRole | null {
  const srcOf = sourceLookup(p);
  const icon = channelIcon(c, srcOf);
  if (icon === 'bass') return 'bass';
  if (BASS_RE.test(c.name)) return 'bass';
  if (icon === 'piano' || icon === 'guitar') return 'chords';
  if (icon === 'synth') {
    if (EXCLUDE_CHORD_RE.test(c.name)) return null;
    return 'chords';
  }
  return null;
}

/** Project beat range corresponding to `pt`: its first non-muted Playlist clip (preserving slip `offset`), else loop, else `0..pt.len`. */
function targetBeatRange(p: Project, pt: Pattern): { from: number; to: number; originBeat: number } {
  const len = Math.max(1, pt.len);
  const clip = p.clips
    .filter(c => c.kind === 'pat' && c.ref === pt.id && !c.muted)
    .sort((a, b) => a.start - b.start)[0];
  if (clip) {
    const offset = clip.offset ?? 0;
    const originBeat = clip.start - offset;
    const from = clip.start;
    const maxEnd = originBeat + len;
    const to = Math.max(from + 0.25, Math.min(clip.start + Math.max(0.25, clip.len), maxEnd));
    return { from, to, originBeat };
  }
  if (p.loop && p.loop.b > p.loop.a + 1e-6) {
    const from = p.loop.a;
    return { from, to: from + Math.min(p.loop.b - from, len), originBeat: from };
  }
  return { from: 0, to: len, originBeat: 0 };
}

/** True for minor-third scales (natural/harmonic minor, minor pentatonic, blues, dorian, phrygian), derived from `scaleMask`. */
function isMinorScale(scale: number | undefined): boolean {
  if (scale == null) return false;
  const mask = scaleMask(scale);
  return (mask & (1 << 3)) !== 0 && (mask & (1 << 4)) === 0;
}

/** Collects kick 16th-note steps within `[0, patSteps)` from this pattern or overlapping Playlist clips. */
function findKickSteps(
  p: Project,
  pt: Pattern,
  curChId: Id,
  patSteps: number,
  from: number,
  to: number,
  originBeat: number,
  srcOf: SourceOf,
): number[] {
  const chans = new Map((p.channels ?? []).map(c => [c.id, c]));
  const kickIds = new Set<Id>();
  for (const c of chans.values()) {
    if (c.id !== curChId && !c.mute && isKickChannel(c, srcOf)) kickIds.add(c.id);
  }
  if (!kickIds.size) return [];

  const steps = new Set<number>();
  for (const n of playedNotes(pt)) {
    if (!kickIds.has(n.ch) || n.slide) continue;
    const s = Math.round(n.step);
    if (s >= 0 && s < patSteps) steps.add(s);
  }
  if (steps.size > 0) return [...steps].sort((a, b) => a - b);

  // Fall back to overlapping Playlist pattern clips, mapped through `originBeat`.
  const pats = new Map(p.patterns.map(x => [x.id, x]));
  for (const c of p.clips) {
    if (c.kind !== 'pat' || c.muted || c.start >= to - 1e-6 || c.start + c.len <= from + 1e-6) continue;
    const tr = p.tracks[c.track];
    if (!tr || tr.muted) continue;
    const other = pats.get(c.ref);
    if (!other || other.len < 0.25) continue;
    const origin = c.start - c.offset;
    const winA = Math.max(from, c.start);
    const winB = Math.min(to, c.start + c.len);
    const first = Math.floor((winA - origin) / other.len);
    const last = Math.ceil((winB - origin) / other.len);
    for (let rep = first; rep < last; rep++) {
      const repStart = origin + rep * other.len;
      for (const n of playedNotes(other)) {
        if (!kickIds.has(n.ch) || n.slide) continue;
        const beat = repStart + n.step / 4;
        if (beat < winA - 1e-6 || beat >= winB - 1e-6) continue;
        const s = Math.round((beat - originBeat) * 4);
        if (s >= 0 && s < patSteps) steps.add(s);
      }
    }
  }
  return [...steps].sort((a, b) => a - b);
}

function segmentsToSpans(segs: readonly ChordSegment[], originBeat: number, patSteps: number): ChordSpan[] {
  const out: ChordSpan[] = [];
  for (const seg of segs) {
    const a = Math.max(0, Math.round((seg.start - originBeat) * 4));
    const b = Math.min(patSteps, Math.round((seg.end - originBeat) * 4));
    if (b <= a) continue;
    const prev = out[out.length - 1];
    if (prev && prev.root === seg.root && prev.quality === seg.quality && prev.startStep + prev.lenSteps >= a) {
      prev.lenSteps = b - prev.startStep;
    } else {
      out.push({ startStep: a, lenSteps: b - a, root: seg.root, quality: seg.quality, name: seg.name });
    }
  }
  return out;
}

/** Extracts chord spans from pitched non-drum, non-bass MIDI channels in the pattern or overlapping Playlist clips. */
function findMidiChords(
  p: Project,
  pt: Pattern,
  curChId: Id,
  patSteps: number,
  from: number,
  to: number,
  originBeat: number,
  srcOf: SourceOf,
  flats: boolean,
): ChordSpan[] {
  const chans = new Map((p.channels ?? []).map(c => [c.id, c]));
  const isHarmonicChan = (c: Channel | undefined): c is Channel => {
    if (!c || c.id === curChId || c.mute) return false;
    const ic = channelIcon(c, srcOf);
    return ic !== 'drums' && ic !== 'fx' && ic !== 'bass';
  };

  const fromPattern: Sounding[] = [];
  for (const n of playedNotes(pt)) {
    if (n.slide || n.trig) continue;
    const c = chans.get(n.ch);
    if (!isHarmonicChan(c)) continue;
    const key = n.p ?? c.root;
    const pc = pitchClass(p, c, key);
    if (pc == null) continue;
    const start = n.step / 4;
    const end = Math.min(pt.len, (n.step + Math.max(n.len, 0.25)) / 4);
    if (end <= start) continue;
    fromPattern.push({ start, end, key: key - (((key % 12) + 12) % 12) + pc, vel: Math.max(0.05, n.v ?? 1) });
  }
  const patSegs = chordsOfNotes(fromPattern, 'full', flats);
  if (patSegs.length > 0) return segmentsToSpans(patSegs, 0, patSteps);

  // Fall back to overlapping Playlist pattern clips, mapped through `originBeat`.
  const pats = new Map(p.patterns.map(x => [x.id, x]));
  const fromClips: Sounding[] = [];
  for (const cl of p.clips) {
    if (cl.kind !== 'pat' || cl.muted || cl.start >= to - 1e-6 || cl.start + cl.len <= from + 1e-6) continue;
    const tr = p.tracks[cl.track];
    if (!tr || tr.muted) continue;
    const other = pats.get(cl.ref);
    if (!other || other.len < 0.25) continue;
    const origin = cl.start - cl.offset;
    const winA = Math.max(from, cl.start);
    const winB = Math.min(to, cl.start + cl.len);
    const first = Math.floor((winA - origin) / other.len);
    const last = Math.ceil((winB - origin) / other.len);
    for (let rep = first; rep < last; rep++) {
      const repStart = origin + rep * other.len;
      for (const n of playedNotes(other)) {
        if (n.slide || n.trig) continue;
        const c = chans.get(n.ch);
        if (!isHarmonicChan(c)) continue;
        const key = n.p ?? c.root;
        const pc = pitchClass(p, c, key);
        if (pc == null) continue;
        const start = Math.max(winA, repStart + n.step / 4);
        const end = Math.min(winB, repStart + (n.step + Math.max(n.len, 0.25)) / 4);
        if (end <= start) continue;
        fromClips.push({ start, end, key: key - (((key % 12) + 12) % 12) + pc, vel: Math.max(0.05, n.v ?? 1) });
      }
    }
  }
  const clipSegs = chordsOfNotes(fromClips, 'full', flats);
  return segmentsToSpans(clipSegs, originBeat, patSteps);
}

/** Finds the best tonal (non-drum, non-fx) audio clip to extract chords from. */
function findAudioClip(p: Project, from: number, to: number): SuggestionContext['audioClip'] {
  const srcs = new Map(p.sources.map(s => [s.id, s]));
  const candidates: { clip: Clip; src: { name: string; path: string; dur: number; sr: number }; overlap: number }[] = [];
  for (const cl of p.clips) {
    if (cl.kind !== 'audio' || cl.muted || cl.len < 0.5) continue;
    const tr = p.tracks[cl.track];
    if (!tr || tr.muted) continue;
    const trIcon = trackIcon(tr);
    if (trIcon === 'drums' || trIcon === 'fx') continue;
    const src = srcs.get(cl.ref);
    if (!src) continue;
    const sIcon = sampleIcon(src);
    if (sIcon === 'drums' || sIcon === 'fx') continue;
    const overlap = Math.max(0, Math.min(to, cl.start + cl.len) - Math.max(from, cl.start));
    candidates.push({ clip: cl, src, overlap });
  }
  if (!candidates.length) return null;
  candidates.sort((a, b) => (b.overlap !== a.overlap ? b.overlap - a.overlap : b.clip.len - a.clip.len));
  const best = candidates[0];
  const cl = best.clip;
  const tempoKey = p.tempoPoints?.length ? JSON.stringify(p.tempoPoints) : '';
  const warpKey = cl.warp?.length ? JSON.stringify(cl.warp) : '';
  const cacheKey = [
    cl.id,
    cl.ref,
    best.src.path,
    best.src.dur,
    best.src.sr,
    p.bpm,
    tempoKey,
    cl.start,
    cl.len,
    cl.offset,
    cl.pitch ?? 0,
    cl.stretch ?? 1,
    cl.resample ? 1 : 0,
    cl.rev ? 1 : 0,
    warpKey,
  ].join('|');
  return { id: cl.id, name: best.src.name, start: cl.start, end: cl.start + cl.len, cacheKey };
}

/** Finds a melodic channel in the pattern (for `harmonizePlan`) or a song range (for `harmonizeSong`). */
function findMelody(p: Project, pt: Pattern, curChId: Id, from: number, to: number, srcOf: SourceOf): SuggestionContext['melody'] {
  const chans = new Map((p.channels ?? []).map(c => [c.id, c]));
  const counts = new Map<Id, number>();
  for (const n of playedNotes(pt)) {
    if (n.ch === curChId || n.slide || n.trig) continue;
    const c = chans.get(n.ch);
    if (!c || c.mute || c.harmonyOf === pt.id) continue;
    const ic = channelIcon(c, srcOf);
    if (ic === 'drums' || ic === 'fx' || ic === 'bass') continue;
    counts.set(c.id, (counts.get(c.id) ?? 0) + 1);
  }
  let bestId: Id | null = null;
  let bestCount = 0;
  for (const [id, count] of counts) {
    if (count >= 2 && count > bestCount) {
      bestId = id;
      bestCount = count;
    }
  }
  if (bestId != null) {
    return { kind: 'pattern', patternId: pt.id, channelId: bestId, name: chans.get(bestId)?.name ?? '' };
  }
  // Check if there is any pitched clip on the Playlist overlapping [from, to) for harmonizeSong.
  const hasPitchedPlaylist = p.clips.some(cl => {
    if (cl.muted || cl.start >= to - 1e-6 || cl.start + cl.len <= from + 1e-6) return false;
    const tr = p.tracks[cl.track];
    if (!tr || tr.muted) return false;
    if (cl.kind === 'audio') {
      const s = p.sources.find(x => x.id === cl.ref);
      const ic = s ? sampleIcon(s) : null;
      return ic !== 'drums' && ic !== 'fx';
    }
    if (cl.kind === 'pat' && cl.ref !== pt.id) {
      const other = p.patterns.find(x => x.id === cl.ref);
      return !!other && playedNotes(other).some(n => {
        const c = chans.get(n.ch);
        if (!c || c.mute || c.id === curChId) return false;
        const ic = channelIcon(c, srcOf);
        return ic !== 'drums' && ic !== 'fx' && ic !== 'bass';
      });
    }
    return false;
  });
  return hasPitchedPlaylist ? { kind: 'song', from, to } : null;
}

/**
 * Synchronous, cheap check: returns a `SuggestionContext` when "Start for me" applies to
 * `(pattern, channel)`, or `null` when the button should stay hidden.
 */
export function detectSuggestionContext(p: Project, pt: Pattern, ch: Channel): SuggestionContext | null {
  // Only offer "Start for me" on an empty channel in this pattern.
  if (pt.notes.some(n => n.ch === ch.id)) return null;

  const role = suggestRole(ch, p);
  if (!role) return null;

  const srcOf = sourceLookup(p);
  const patSteps = Math.max(4, Math.round(pt.len * 4));
  const { from: rangeFrom, to: rangeTo, originBeat } = targetBeatRange(p, pt);
  const key = p.key != null ? { root: ((p.key % 12) + 12) % 12, minor: isMinorScale(p.scale) } : null;
  const flats = key ? keyUsesFlats(key.root, key.minor) : false;

  const kickSteps = role === 'bass' ? findKickSteps(p, pt, ch.id, patSteps, rangeFrom, rangeTo, originBeat, srcOf) : [];
  const midiChords = findMidiChords(p, pt, ch.id, patSteps, rangeFrom, rangeTo, originBeat, srcOf, flats);
  const audioClip = findAudioClip(p, rangeFrom, rangeTo);
  const melody = findMelody(p, pt, ch.id, rangeFrom, rangeTo, srcOf);

  if (role === 'bass') {
    const hasKick = kickSteps.length > 0;
    if (hasKick && midiChords.length > 0) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'kickChords' };
    }
    if (hasKick && audioClip) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'kickAudio', hintName: audioClip.name };
    }
    if (hasKick && melody) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'kickMelody', hintName: melody.kind === 'pattern' ? melody.name : undefined };
    }
    if (hasKick) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'kickKey', hintName: keyName(key) };
    }
    if (midiChords.length > 0) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'chords' };
    }
    if (audioClip) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'audio', hintName: audioClip.name };
    }
    if (melody) {
      return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'harmonize', hintName: melody.kind === 'pattern' ? melody.name : undefined };
    }
    return null;
  }

  // role === 'chords'
  if (audioClip) {
    return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'audio', hintName: audioClip.name };
  }
  if (melody && midiChords.length === 0) {
    return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'harmonize', hintName: melody.kind === 'pattern' ? melody.name : undefined };
  }
  if (midiChords.length > 0) {
    return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'chords' };
  }
  if (melody) {
    return { role, patSteps, rangeFrom, rangeTo, originBeat, kickSteps, midiChords, audioClip, melody, key, hintKind: 'harmonize', hintName: melody.kind === 'pattern' ? melody.name : undefined };
  }
  return null;
}

// ---------------------------------------------------------------- note builders

const clampPitch = (p: number) => Math.max(24, Math.min(108, Math.round(p)));

/** Places a pitch class (0..11) in the bass register (C2..B2 = 36..47). */
function bassPitch(pc: number): number {
  return 36 + (((pc % 12) + 12) % 12);
}

function rootAtStep(spans: readonly ChordSpan[], step: number, fallbackRoot: number): number {
  if (!spans.length) return fallbackRoot;
  let last = spans[0].root;
  for (const s of spans) {
    if (step >= s.startStep && step < s.startStep + s.lenSteps) return s.root;
    if (s.startStep <= step) last = s.root;
  }
  return last;
}

function nextChordChangeAfter(spans: readonly ChordSpan[], step: number, patSteps: number): number {
  for (const s of spans) {
    if (s.startStep > step) return s.startStep;
  }
  return patSteps;
}

function buildBassVariations(chId: Id, patSteps: number, kickSteps: readonly number[], spans: readonly ChordSpan[], fallbackRoot: number): SuggestionVariation[] {
  const variations: SuggestionVariation[] = [];

  if (kickSteps.length > 0) {
    // Variation 1: Kick sync — one bass root note on every kick hit, non-overlapping.
    const syncNotes: Note[] = [];
    for (let i = 0; i < kickSteps.length; i++) {
      const step = kickSteps[i];
      const nextKick = i + 1 < kickSteps.length ? kickSteps[i + 1] : patSteps;
      const nextChord = nextChordChangeAfter(spans, step, patSteps);
      const len = Math.max(1, Math.min(nextKick - step, nextChord - step, 16));
      syncNotes.push({ ch: chId, step, len, p: bassPitch(rootAtStep(spans, step, fallbackRoot)), v: 0.88 });
    }
    variations.push({ id: 'kickSync', labelKind: 'kickSync', notes: syncNotes });

    // Variation 2: Kick + octave bounce — off-beat kicks bounce +12 and long gaps get a pickup 5th/octave.
    const bounceNotes: Note[] = [];
    for (let i = 0; i < kickSteps.length; i++) {
      const step = kickSteps[i];
      const nextKick = i + 1 < kickSteps.length ? kickSteps[i + 1] : patSteps;
      const rootPc = rootAtStep(spans, step, fallbackRoot);
      const base = bassPitch(rootPc);
      const offbeat = step % 8 !== 0 && i % 2 === 1;
      const gap = nextKick - step;
      const hasPickup = gap >= 6 && step + gap - 2 < patSteps;
      const mainLen = Math.max(1, Math.min(hasPickup ? gap - 2 : gap, nextChordChangeAfter(spans, step, patSteps) - step, 12));
      bounceNotes.push({ ch: chId, step, len: mainLen, p: offbeat ? clampPitch(base + 12) : base, v: offbeat ? 0.78 : 0.88 });
      if (hasPickup) {
        const pickupStep = nextKick - 2;
        const pickupRoot = rootAtStep(spans, pickupStep, fallbackRoot);
        bounceNotes.push({ ch: chId, step: pickupStep, len: 2, p: clampPitch(bassPitch(pickupRoot) + 7), v: 0.7 });
      }
    }
    variations.push({ id: 'kickOctave', labelKind: 'kickOctave', notes: bounceNotes });
  } else {
    // Variation 1 (no kick): Chord roots on each chord change.
    const rootNotes = sustainedBassNotes(chId, patSteps, spans, fallbackRoot);
    variations.push({ id: 'chordRoots', labelKind: 'chordRoots', notes: rootNotes });

    // Variation 2 (no kick): Syncopated rhythmic pulse (0, 3, 6, 8, 12 per bar).
    const pulseOffsets = [0, 3, 6, 8, 12];
    const pulseNotes: Note[] = [];
    for (let bar = 0; bar * 16 < patSteps; bar++) {
      for (let i = 0; i < pulseOffsets.length; i++) {
        const step = bar * 16 + pulseOffsets[i];
        if (step >= patSteps) break;
        const next = i + 1 < pulseOffsets.length ? bar * 16 + pulseOffsets[i + 1] : Math.min(patSteps, (bar + 1) * 16);
        const len = Math.max(1, Math.min(next - step, patSteps - step));
        pulseNotes.push({ ch: chId, step, len, p: bassPitch(rootAtStep(spans, step, fallbackRoot)), v: step % 8 === 0 ? 0.86 : 0.74 });
      }
    }
    variations.push({ id: 'pulse', labelKind: 'pulse', notes: pulseNotes });
  }

  // Variation 3 (when kicks exist): Sustained chord roots.
  if (kickSteps.length > 0) {
    variations.push({ id: 'sustained', labelKind: 'sustained', notes: sustainedBassNotes(chId, patSteps, spans, fallbackRoot) });
  }

  return variations;
}

function sustainedBassNotes(chId: Id, patSteps: number, spans: readonly ChordSpan[], fallbackRoot: number): Note[] {
  if (spans.length > 0) {
    return spans.map(s => ({ ch: chId, step: s.startStep, len: Math.max(1, s.lenSteps), p: bassPitch(s.root), v: 0.85 }));
  }
  const notes: Note[] = [];
  for (let step = 0; step < patSteps; step += 16) {
    notes.push({ ch: chId, step, len: Math.min(16, patSteps - step), p: bassPitch(fallbackRoot), v: 0.85 });
  }
  return notes;
}

function voiceSpansToNotes(chId: Id, spans: readonly ChordSpan[], opts: { includeBass: boolean; velocity: number }): Note[] {
  const notes: Note[] = [];
  let prevUpper: number[] | null = null;
  for (const s of spans) {
    const voiced = voiceChord(s.root, s.quality, prevUpper);
    const upper = voiced.slice(1);
    prevUpper = upper;
    const keys = opts.includeBass ? voiced : (upper.length ? upper : voiced);
    for (const key of keys) {
      notes.push({ ch: chId, step: s.startStep, len: Math.max(1, s.lenSteps), p: clampPitch(key), v: opts.velocity });
    }
  }
  return notes;
}

/** Simplifies chord spans to 1 dominant chord per bar (16 steps). */
function barSimplifiedSpans(spans: readonly ChordSpan[], patSteps: number): ChordSpan[] {
  const out: ChordSpan[] = [];
  for (let barStart = 0; barStart < patSteps; barStart += 16) {
    const barEnd = Math.min(patSteps, barStart + 16);
    const weights = new Map<string, { span: ChordSpan; dur: number }>();
    for (const s of spans) {
      const ov = Math.min(barEnd, s.startStep + s.lenSteps) - Math.max(barStart, s.startStep);
      if (ov <= 0) continue;
      const k = `${s.root}:${s.quality}`;
      const cur = weights.get(k);
      if (cur) cur.dur += ov;
      else weights.set(k, { span: s, dur: ov });
    }
    let best: { span: ChordSpan; dur: number } | null = null;
    for (const entry of weights.values()) {
      if (!best || entry.dur > best.dur) best = entry;
    }
    if (best) {
      out.push({ startStep: barStart, lenSteps: barEnd - barStart, root: best.span.root, quality: best.span.quality, name: best.span.name });
    }
  }
  return out;
}

/** Splits each chord span into half-bar (8-step) rhythmic pulses. */
function rhythmicChordNotes(chId: Id, spans: readonly ChordSpan[]): Note[] {
  const notes: Note[] = [];
  let prevUpper: number[] | null = null;
  for (const s of spans) {
    const voiced = voiceChord(s.root, s.quality, prevUpper);
    prevUpper = voiced.slice(1);
    const keys = voiced.slice(1).length ? voiced.slice(1) : voiced;
    const end = s.startStep + s.lenSteps;
    for (let step = s.startStep; step < end; step += 8) {
      const len = Math.max(1, Math.min(6, end - step));
      const v = step % 16 === 0 ? 0.8 : 0.68;
      for (const key of keys) {
        notes.push({ ch: chId, step, len, p: clampPitch(key), v });
      }
    }
  }
  return notes;
}

function buildChordVariations(chId: Id, patSteps: number, spans: readonly ChordSpan[], fromSample: boolean): SuggestionVariation[] {
  const variations: SuggestionVariation[] = [
    {
      id: fromSample ? 'sampleChords' : 'voiced',
      labelKind: fromSample ? 'sampleChords' : 'voiced',
      notes: voiceSpansToNotes(chId, spans, { includeBass: true, velocity: 0.76 }),
    },
  ];
  if (fromSample) {
    const barSpans = barSimplifiedSpans(spans, patSteps);
    if (barSpans.length > 0) {
      variations.push({
        id: 'barChords',
        labelKind: 'barChords',
        notes: voiceSpansToNotes(chId, barSpans, { includeBass: true, velocity: 0.72 }),
      });
    }
  } else {
    variations.push({
      id: 'upperVoicing',
      labelKind: 'upperVoicing',
      notes: voiceSpansToNotes(chId, spans, { includeBass: false, velocity: 0.74 }),
    });
  }
  const rhythm = rhythmicChordNotes(chId, spans);
  if (rhythm.length > 0) {
    variations.push({ id: 'rhythmic', labelKind: 'rhythmic', notes: rhythm });
  }
  return variations;
}

function harmonyPlanToVariations(chId: Id, patSteps: number, plan: HarmonyPlan, stepOffset = 0): SuggestionVariation[] {
  return plan.alternatives
    .map((alt, i): SuggestionVariation | null => {
      const notes: Note[] = [];
      for (const n of alt.notes) {
        const step = Math.round(n.step) + stepOffset;
        if (step < 0 || step >= patSteps) continue;
        const len = Math.max(1, Math.min(Math.round(n.len), patSteps - step));
        notes.push({ ch: chId, step, len, p: clampPitch(n.key), v: Math.max(0.1, Math.min(1, n.v)) });
      }
      if (!notes.length) return null;
      return { id: `harm-${i}`, labelKind: 'harmonyAlt', detail: alt.roman || alt.chords.map(c => c.name).join(' – '), notes };
    })
    .filter((v): v is SuggestionVariation => v !== null);
}

/** Extracts root spans from a Harmonize plan's first alternative (for bass when only melody exists). */
function harmonyPlanToRootSpans(plan: HarmonyPlan, patSteps: number, stepOffset = 0): ChordSpan[] {
  const alt = plan.alternatives[0];
  if (!alt) return [];
  const spans: ChordSpan[] = [];
  for (const c of alt.chords) {
    const rawStart = Math.round(c.start * 4);
    const rawEnd = Math.round((c.start + c.len) * 4);
    const startStep = Math.max(0, rawStart + stepOffset);
    const endStep = Math.min(patSteps, rawEnd + stepOffset);
    if (endStep <= startStep) continue;
    // Lowest note in this chord window gives the bass pitch class.
    const chordNotes = alt.notes.filter(n => n.step >= rawStart - 0.5 && n.step < rawEnd);
    if (!chordNotes.length) continue;
    const lowest = Math.min(...chordNotes.map(n => n.key));
    const root = ((lowest % 12) + 12) % 12;
    spans.push({ startStep, lenSteps: endStep - startStep, root, quality: 'maj', name: c.name });
  }
  return spans;
}

/** The key as a chord name, spelled the way the key is ("B♭m", not "A#m"); C when no key is set,
 *  the root the suggestions then fall back to. */
function keyName(key: { root: number; minor: boolean } | null | undefined): string {
  return key ? chordName(key.root, key.minor ? 'min' : 'maj', keyUsesFlats(key.root, key.minor)) : chordName(0, 'maj', false);
}

function summarizeChords(spans: readonly ChordSpan[], flats: boolean): string | undefined {
  if (!spans.length) return undefined;
  const names: string[] = [];
  for (const s of spans) {
    const nm = s.name || chordName(s.root, s.quality, flats);
    if (names[names.length - 1] !== nm) names.push(nm);
    if (names.length >= 4) break;
  }
  return names.join(' – ');
}

async function analyzeClipChords(
  clip: NonNullable<SuggestionContext['audioClip']>,
  fromBeat: number,
  toBeat: number,
  originBeat: number,
  patSteps: number,
  api: SuggestBackend,
): Promise<ChordSpan[]> {
  let analysis = cacheGet(clip.cacheKey);
  if (!analysis) {
    analysis = await api.chordsAnalyze(clip.id, 'full');
    cacheSet(clip.cacheKey, analysis);
  }
  // Prefer chords overlapping the pattern clip's visible window, mapped through `originBeat`
  // (so slipped clips land on the steps that actually play).
  const overlapping = chordsIn(analysis.segments, fromBeat, toBeat);
  if (overlapping.length > 0) return segmentsToSpans(overlapping, originBeat, patSteps);
  const fromStart = chordsIn(analysis.segments, analysis.start, analysis.start + patSteps / 4);
  return segmentsToSpans(fromStart, analysis.start, patSteps);
}

async function fetchHarmony(
  melody: NonNullable<SuggestionContext['melody']>,
  key: SuggestionContext['key'],
  api: SuggestBackend,
): Promise<HarmonyPlan> {
  const keyChoice = key ? { kind: 'project' as const } : { kind: 'infer' as const };
  if (melody.kind === 'pattern') {
    return api.harmonizePlan({ pattern: melody.patternId, channel: melody.channelId, keyChoice, style: 'basic', density: 1 });
  }
  return api.harmonizeSong({ from: melody.from, to: melody.to, keyChoice, style: 'basic', density: 1 });
}

/**
 * Generates 2–3 musical note variations for an empty bass or chord channel using the detected
 * project context. Returns `null` if no usable notes could be derived.
 */
export async function generateSuggestions(
  ctx: SuggestionContext,
  ch: Channel,
  api: SuggestBackend,
): Promise<SuggestionPlan | null> {
  const flats = ctx.key ? keyUsesFlats(ctx.key.root, ctx.key.minor) : false;
  const fallbackRoot = ctx.key?.root ?? 0;
  const songStepOffset = ctx.melody?.kind === 'song' ? Math.round((ctx.rangeFrom - ctx.originBeat) * 4) : 0;

  if (ctx.role === 'bass') {
    let spans: ChordSpan[] = ctx.midiChords;
    let hintKind = ctx.hintKind;
    let hintName = ctx.hintName;

    if (!spans.length && ctx.audioClip) {
      try {
        spans = await analyzeClipChords(ctx.audioClip, ctx.rangeFrom, ctx.rangeTo, ctx.originBeat, ctx.patSteps, api);
        if (spans.length) {
          hintKind = ctx.kickSteps.length ? 'kickAudio' : 'audio';
          hintName = ctx.audioClip.name;
        }
      } catch {
        // Fall through to melody / key fallback.
      }
    }
    if (!spans.length && ctx.melody) {
      try {
        const plan = await fetchHarmony(ctx.melody, ctx.key, api);
        spans = harmonyPlanToRootSpans(plan, ctx.patSteps, songStepOffset);
        if (spans.length) {
          hintKind = ctx.kickSteps.length ? 'kickMelody' : 'harmonize';
          hintName = ctx.melody.kind === 'pattern' ? ctx.melody.name : undefined;
        }
      } catch {
        // Fall through to key fallback.
      }
    }
    if (!spans.length && !ctx.kickSteps.length) return null;
    if (!spans.length && ctx.kickSteps.length) {
      hintKind = 'kickKey';
      hintName = keyName(ctx.key);
    }

    const variations = buildBassVariations(ch.id, ctx.patSteps, ctx.kickSteps, spans, fallbackRoot);
    if (!variations.length) return null;
    return {
      role: 'bass',
      hintKind,
      hintName,
      chordsSummary: summarizeChords(spans, flats),
      variations,
    };
  }

  // role === 'chords'
  if (ctx.audioClip) {
    try {
      const spans = await analyzeClipChords(ctx.audioClip, ctx.rangeFrom, ctx.rangeTo, ctx.originBeat, ctx.patSteps, api);
      if (spans.length > 0) {
        return {
          role: 'chords',
          hintKind: 'audio',
          hintName: ctx.audioClip.name,
          chordsSummary: summarizeChords(spans, flats),
          variations: buildChordVariations(ch.id, ctx.patSteps, spans, true),
        };
      }
    } catch {
      // Fall through to harmonize or MIDI chords.
    }
  }

  if (ctx.melody && !ctx.midiChords.length) {
    try {
      const plan = await fetchHarmony(ctx.melody, ctx.key, api);
      const variations = harmonyPlanToVariations(ch.id, ctx.patSteps, plan, songStepOffset);
      if (variations.length > 0) {
        return {
          role: 'chords',
          hintKind: 'harmonize',
          hintName: ctx.melody.kind === 'pattern' ? ctx.melody.name : undefined,
          variations,
        };
      }
    } catch {
      // Fall through to MIDI chords if any.
    }
  }

  if (ctx.midiChords.length > 0) {
    return {
      role: 'chords',
      hintKind: 'chords',
      chordsSummary: summarizeChords(ctx.midiChords, flats),
      variations: buildChordVariations(ch.id, ctx.patSteps, ctx.midiChords, false),
    };
  }

  if (ctx.melody) {
    try {
      const plan = await fetchHarmony(ctx.melody, ctx.key, api);
      const variations = harmonyPlanToVariations(ch.id, ctx.patSteps, plan, songStepOffset);
      if (variations.length > 0) {
        return {
          role: 'chords',
          hintKind: 'harmonize',
          hintName: ctx.melody.kind === 'pattern' ? ctx.melody.name : undefined,
          variations,
        };
      }
    } catch {
      // No chords could be produced.
    }
  }

  return null;
}
