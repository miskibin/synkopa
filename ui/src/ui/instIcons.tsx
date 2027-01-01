import { factoryFile } from '../lib/factory';
import { t, type TranslationKey } from '../lib/i18n';

/** Instrument glyph: an outline on a 24×24 box, stroked at `strokeWidth` with round ends. The same
 *  drawing everywhere: track headers, menus and the Playlist's clips (canvas). */
type Glyph = { vb: string; d: string; label: string; strokeWidth: number };

const line = (d: string, label: TranslationKey): Glyph => ({ vb: '0 0 24 24', d, strokeWidth: 2.2, get label() { return t(label); } });

/** Track icons in picker order. Ids are saved in the project, never rename them. */
export const INST_ICONS: Record<string, Glyph> = {
  flute: line('M2 19L19 2l3 3L5 22z M6 15l3 3 M11 13l.4-.4 M14 10l.4-.4 M17 7l.4-.4', 'd.fl.name'),
  vocal: line('M8 6a4 4 0 0 1 8 0v5a4 4 0 0 1-8 0Z M4 10v1a8 8 0 0 0 16 0v-1 M12 19v3', 'b.ii.vocal'),
  guitar: line('M12 9c-2-2-4-1-5 2-5 0-6 5-3 8s8 2 8-3c3-1 4-3 2-5Z M10 13l10-10 M18 3h3v3', 'b.ii.guitar'),
  bass: line('M4 7c7-8 17 0 10 8l-7 6 M6 11a2 2 0 1 1 0-4 2 2 0 1 1 0 4 M20 8v.4 M20 13v.4', 'b.ii.bass'),
  piano: line('M3 4h18v16H3z M9 4v16 M15 4v16 M7 5v7 M13 5v7', 'b.ii.piano'),
  drums: line('M3 10q9-4 18 0v9q-9 4-18 0Z M3 10q9 4 18 0 M8 12v8 M16 12v8 M5 2l6 4 M20 2l-5 3', 'b.ii.drums'),
  synth: line('M2 12h3l3-9 5 18 3-14 3 5h3', 'b.ii.synth'),
  sample: line('M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0', 'b.ii.sample'),
  fx: line('M10 4l2 7 7 2-7 2-2 7-2-7-6-2 6-2Z M19 2v6 M16 5h6', 'b.ii.fx'),
  bus: line('M3 15v-3a9 9 0 0 1 18 0v3 M3 14h5v6H3z M16 14h5v6h-5z', 'b.ii.bus'),
  other: line('M9 17V6l12-3v12 M9 17a3.5 3 0 1 1-7 0 3.5 3 0 1 1 7 0 M21 15a3.5 3 0 1 1-7 0 3.5 3 0 1 1 7 0', 'b.ii.other'),
};

// Distinguish neighbouring drum lanes without introducing new project icon IDs.
function drumOutline(name: string) {
  if (/\b(kicks?|stopa)\b/i.test(name)) return 'M21 11a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z M6 18l-2 4 M18 18l2 4 M12 20v-6 M10 13h4';
  if (/\b(snares?|werbel)\b/i.test(name)) return 'M3 9h18v9H3z M3 12h18 M7 12v6 M17 12v6 M5 3l8 4 M19 3l-5 3';
  if (/\b((hi[- ]?)?hats?|cymbals?|talerz)\b/i.test(name)) return 'M12 2v3 M3 10Q12 4 21 10Z M3 14h18 M12 14v7 M8 22l4-3 4 3';
  return INST_ICONS.drums.d;
}

/** What an icon draws: a drum lane named after a kick, snare or hat gets that drum. */
const instOutline = (id: string, name?: string) => (id === 'drums' && name ? drumOutline(name) : INST_ICONS[id].d);

export function InstIcon(props: { id?: string | null; size?: number; name?: string }) {
  const g = () => props.id ? INST_ICONS[props.id] : undefined;
  return <>{g() && (
    <svg class="insticon" width={props.size ?? 14} height={props.size ?? 14} viewBox="0 0 24 24"
      fill="none" stroke="currentColor" stroke-width={2.2} stroke-linejoin="round" stroke-linecap="round" aria-label={g()!.label}>
      <path d={instOutline(props.id!, props.name)} />
    </svg>
  )}</>;
}

// ---------------------------------------------------------------- automatic icons
// Shown whenever the user has not picked one: a guess from the name, else from what plays.

const RULES: [RegExp, string][] = [
  // "rap" and "chór" only as words: "Kick Trap" is a drum, "Chord" a synth
  [/vo[ck]|wokal|g[łl]os|\brap\b|\bch[óo]r(?!d)|adlib|\bmic|\bvox|\bvoice|zwrotk|refren|nagran/i, 'vocal'],
  // drum words before bass: "808 Kick" is a drum, "808 Bass" a bass
  [/kick|snare|hat|clap|perc|drum|b[ęe]b|beat|\btoms?\b|cymb|\bride\b|crash|shaker|\brim|stopa|werbel|talerz|conga|bongo|cajon|cowbell|tambo|clave|maraca|\bsnap\b|stick/i, 'drums'],
  [/bass|\bbas\b|\bbasy?\b|808|\bsub\b/i, 'bass'],
  [/piano|pian|keys|rhodes|klaw|organ|organy/i, 'piano'],
  [/guit|gitar/i, 'guitar'],
  [/synth|syntez|lead|\bpad|pluck|arp|chord|akord|string|smycz|bell/i, 'synth'],
  [/\bfx\b|riser|sweep|impact|noise|efekt|transition|whoosh/i, 'fx'],
  [/loop|sampl|vinyl|chop|p[ęe]tl|\btape\b/i, 'sample'],
  [/\bbus\b|send|grup|odsłuch|reverb|delay|pog[łl]os/i, 'bus'],
];

/** Names already guessed: the rules are pure, and the same few names are read on every edit (each pattern, lane and channel). */
const guessed = new Map<string, string | null>();
const GUESSED_MAX = 1024;

/** Icon id guessed from a name, or null. */
export function guessIcon(name: string | null | undefined): string | null {
  if (!name) return null;
  const hit = guessed.get(name);
  if (hit !== undefined) return hit;
  let id: string | null = null;
  for (const [re, r] of RULES) if (re.test(name)) { id = r; break; }
  if (guessed.size >= GUESSED_MAX) guessed.clear();
  guessed.set(name, id);
  return id;
}

/** A track's icon: the picked one, else a guess from its name. */
export const trackIcon = (t: { icon?: string | null; name: string }): string | null => t.icon ?? guessIcon(t.name);

/** What each standard-library group is: the library already knows, the name need not be read. */
const LIB_GROUP_ICON: Record<string, string> = {
  Kicks: 'drums', Snares: 'drums', Claps: 'drums', Hats: 'drums', Cymbals: 'drums', Toms: 'drums', Percussion: 'drums',
  808: 'bass', FX: 'fx',
};
/** The icon of a standard-library file's group, when the group says what the file is (not Tonal, Orchestra, Loops). */
const libIcon = (path: string | null | undefined): string | null => {
  const f = path ? factoryFile(path) : undefined;
  return (f && LIB_GROUP_ICON[f.group]) || null;
};

/** A sample's icon: its standard-library group (Kicks, 808…) when it is one of the library's files, else a guess from its name. */
export function sampleIcon(s: { name: string; path?: string | null }): string | null {
  return libIcon(s.path) ?? guessIcon(s.name);
}

type ChannelKind = 'sample' | 'synth' | 'hybrid' | 'keys' | 'musicbox' | 'resonator' | 'piano' | 'choir' | 'guitar' | 'flute' | 'plugin';
type ChannelLike = { name: string; kind: ChannelKind; source?: number };
/** A source by id (a sample channel's sample), for icons read from what the sample is. */
export type SourceOf = (id: number) => { name: string; path: string } | undefined;

/** What a channel's sample group or names say it plays (Kick, Lead…), or null when they say nothing. */
export function channelHint(c: ChannelLike, src?: SourceOf): string | null {
  const s = c.kind === 'sample' && c.source != null ? src?.(c.source) : undefined;
  return libIcon(s?.path) ?? guessIcon(c.name) ?? (s ? guessIcon(s.name) : null);
}

/**
 * A Channel Rack row's icon: a standard-library sample's group first (the library knows a
 * "Sleigh Bells" is percussion), then the channel's name, then its sample's name, then
 * 'piano', 'synth' (also a plugin instrument) or 'sample'.
 */
export function channelIcon(c: ChannelLike, src?: SourceOf): string {
  const i = channelHint(c, src);
  if (i) return i;
  if (c.kind === 'keys' || c.kind === 'piano') return 'piano';
  if (c.kind === 'flute') return 'flute';
  if (c.kind === 'choir') return 'vocal';
  if (c.kind === 'guitar') return 'guitar';
  if (c.kind === 'musicbox' || c.kind === 'resonator') return 'synth';
  return c.kind === 'synth' || c.kind === 'hybrid' || c.kind === 'plugin' ? 'synth' : 'sample';
}

/**
 * A pattern's icon. A pattern that plays one channel (what "Split by channel" makes) shows that
 * channel's icon: its name repeats the parent pattern's ("Beat – 808"). Otherwise the name, else
 * the most used channel icon among its notes.
 */
export function patternIcon(p: { name: string; notes: readonly { ch: number }[] }, chans: ReadonlyMap<number, ChannelLike>, src?: SourceOf): string | null {
  const ch0 = p.notes[0]?.ch;
  if (ch0 !== undefined && p.notes.every(x => x.ch === ch0)) { const c = chans.get(ch0); if (c) return channelIcon(c, src); }
  const g = guessIcon(p.name); if (g) return g;
  // Notes per channel first, then one icon per channel: a long pattern has thousands of notes on a few channels.
  // Channels keep the order of their first note, so icons keep theirs too and ties go the same way.
  const perCh = new Map<number, number>();
  for (const x of p.notes) perCh.set(x.ch, (perCh.get(x.ch) ?? 0) + 1);
  const n = new Map<string, number>();
  for (const [ch, k] of perCh) { const c = chans.get(ch); if (c) { const id = channelIcon(c, src); n.set(id, (n.get(id) ?? 0) + k); } }
  return mostUsed(n);
}

function mostUsed(n: ReadonlyMap<string, number>): string | null {
  let best: string | null = null, bn = 0;
  for (const [id, k] of n) if (k > bn) { best = id; bn = k; }
  return best;
}

/**
 * Per track, the icon shown when the track has none of its own and its name says nothing ("Track 7"):
 * the most common icon of the clips on it, so the lanes "Split by channel" fills are marked like
 * their clips. Null where the track has its own icon or holds no clip with one.
 */
export function laneAutoIcons(p: {
  tracks: readonly { icon?: string | null; name: string }[];
  clips: readonly { track: number; kind: string; ref: number }[];
  patterns: readonly { id: number; name: string; notes: readonly { ch: number }[] }[];
  channels?: readonly (ChannelLike & { id: number })[];
  sources: readonly { id: number; name: string; path: string }[];
}): (string | null)[] {
  const need = p.tracks.map(t => !trackIcon(t));
  if (!need.some(Boolean)) return p.tracks.map(() => null);
  const srcs = new Map(p.sources.map(s => [s.id, s])), src: SourceOf = id => srcs.get(id);
  const chans = new Map((p.channels ?? []).map(c => [c.id, c]));
  const pats = new Map(p.patterns.map(x => [x.id, x]));
  const patIcon = new Map<number, string | null>(), counts = p.tracks.map(() => new Map<string, number>());
  for (const c of p.clips) {
    if (!need[c.track]) continue;
    let id: string | null = null;
    if (c.kind === 'pat') {
      id = patIcon.get(c.ref) ?? null;
      if (!patIcon.has(c.ref)) { const pt = pats.get(c.ref); id = pt ? patternIcon(pt, chans, src) : null; patIcon.set(c.ref, id); }
    } else if (c.kind === 'audio') { const s = srcs.get(c.ref); id = s ? sampleIcon(s) : null; }
    if (id) counts[c.track].set(id, (counts[c.track].get(id) ?? 0) + 1);
  }
  return counts.map((n, i) => (need[i] ? mostUsed(n) : null));
}

const paths = new Map<string, Path2D>();
/** Draw an instrument icon with the current fillStyle into a size×size box at (x, y): [`InstIcon`] on a canvas. */
export function drawGlyph(g: CanvasRenderingContext2D, id: string, x: number, y: number, size: number, name?: string) {
  if (!INST_ICONS[id]) return;
  const d = instOutline(id, name); // one of a dozen drawings: the cache stays small
  let p = paths.get(d);
  if (!p) paths.set(d, p = new Path2D(d));
  g.save();
  g.translate(x, y); g.scale(size / 24, size / 24);
  g.strokeStyle = g.fillStyle; g.lineWidth = INST_ICONS[id].strokeWidth; g.lineCap = g.lineJoin = 'round';
  g.stroke(p);
  g.restore();
}
