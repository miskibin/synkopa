// Builds the Synkopa Instruments instrument kits: for every kit below it downloads the recordings it
// plays (pinned to a commit), records each file's SHA-256 and size in assets-manifest.json,
// and writes the instrument's SFZ mapping into crates/engine/instruments/. Run it when an
// instrument is added or changed; the app only reads the results.
//   node scripts/keys-kits.mjs [kit-id ...]
// Downloads are cached in target/keys-kits/<kit>/ (checked against the manifest on reuse).
import { createHash } from 'node:crypto';
import { mkdir, readFile, rename, stat, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const instDir = join(root, 'crates', 'engine', 'instruments');
const raw = (repo, commit, path) =>
  `https://raw.githubusercontent.com/${repo}/${commit}/${path.split('/').map(encodeURIComponent).join('/')}`;

const CC0 = { license: 'CC0-1.0', license_url: 'https://creativecommons.org/publicdomain/zero/1.0/' };
const CCBY3 = { license: 'CC-BY-3.0', license_url: 'https://creativecommons.org/licenses/by/3.0/' };
const VSCO = { repo: 'sgossner/VSCO-2-CE', commit: '440300901dfe9275fd84e0b7763af1f8443ae62e', author: 'Versilian Studios LLC', ...CC0 };
const VCSL = { repo: 'sgossner/VCSL', commit: 'c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e', author: 'Versilian Studios LLC', ...CC0 };
const GSEP = { repo: 'sfzinstruments/GregSullivan.E-Pianos', commit: '8c3e581acda3594b553948ff0222d4f84a698376', author: 'Greg Sullivan', ...CCBY3 };
const BG = { repo: 'sfzinstruments/karoryfer.black-and-green-guitars', commit: 'b3b3249d37dc977a1a297bd2dc053e6d9b6b805c', author: 'Karoryfer Samples (Brian Wood)', ...CC0 };
const KBC = { repo: 'sfzinstruments/karoryfer-bigcat.cello', commit: '6fd75fbfc1dbb3109bf26220ba1adea46188a18b', author: 'Karoryfer Samples and bigcat instruments (played by Kamila Borowiak)', ...CC0 };
const GROWLY = { repo: 'sfzinstruments/karoryfer.growlybass', commit: '4f483268fc66b5a6d5781d421c0d11b8d08d3fc6', author: 'Karoryfer Lecolds', ...CC0 };
/** Recordings mirrored as assets of a Synkopa pre-release (their original host needs a login):
 *  downloaded from `releases/download/<tag>/<file>`, never from a commit. */
const CELESTA = { repo: 'miskibin/synkopa', release: 'samples-celesta-v1', author: 'stamperadam', ...CC0 };
const SAL = { repo: 'sfzinstruments/SalamanderGrandPiano', commit: '3382bf9496bba2486f5ab0de55a264d1dfc38404', author: 'Alexander Holm', ...CCBY3 };

const NOTE = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 };
/** `F#3` → MIDI key, `c4offset` = the key the file names call C4 (60 scientific, 48 when C3 = middle C (C4 is key 72 in their names)). */
const key = (name, c4 = 60) => {
  const m = /^([A-Ga-g])(#|b)?(-?\d)$/.exec(name);
  if (!m) throw new Error(`not a note: ${name}`);
  return c4 + (Number(m[3]) - 4) * 12 + NOTE[m[1].toLowerCase()] + (m[2] === '#' ? 1 : m[2] === 'b' ? -1 : 0);
};

/** Key ranges for sampled roots: each root covers up to halfway to its neighbours. */
function spans(roots, lo, hi) {
  const r = [...new Set(roots)].sort((a, b) => a - b);
  return r.map((k, i) => ({
    root: k,
    lo: i === 0 ? Math.min(lo, k) : Math.floor((r[i - 1] + k) / 2) + 1,
    hi: i === r.length - 1 ? Math.max(hi, k) : Math.floor((k + r[i + 1]) / 2),
  }));
}

const header = (title, credit, src, notes = []) =>
  [`// Synkopa Instruments: ${title}.`, `// ${credit}, ${src.license}.`, (src.release ? `// https://github.com/${src.repo}/releases/tag/${src.release}` : `// https://github.com/${src.repo} (${src.commit.slice(0, 10)})`), ...notes.map(n => `// ${n}`), ''].join('\n');

// ------------------------------------------------------------------ the kits

let treeCache;
/** Every file path of VSCO 2 at the pinned commit: one GitHub API call, cached in
 *  target/keys-kits/vsco-tree.json (the recursive listing of this large repo can time out;
 *  GITHUB_TOKEN, if set, is sent with it). */
async function vscoTree() {
  if (treeCache) return treeCache;
  const cache = join(root, 'target', 'keys-kits', `vsco-tree-${VSCO.commit.slice(0, 10)}.json`);
  try {
    treeCache = JSON.parse(await readFile(cache, 'utf8'));
    return treeCache;
  } catch { /* not cached */ }
  const headers = process.env.GITHUB_TOKEN ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {};
  const res = await fetch(`https://api.github.com/repos/${VSCO.repo}/git/trees/${VSCO.commit}?recursive=1`, { headers });
  if (!res.ok) throw new Error(`VSCO tree: HTTP ${res.status}`);
  treeCache = (await res.json()).tree.filter(t => t.type === 'blob').map(t => t.path);
  await mkdir(dirname(cache), { recursive: true });
  await writeFile(cache, JSON.stringify(treeCache));
  return treeCache;
}

/** One guitar of Karoryfer's Black and Green Guitars: every semitone from E2 to D6, played
 *  sustained ("twang": three dynamics, up to four round robins) or staccato (four round robins),
 *  with a release sample per note. Keyswitches as Karoryfer placed them: C2 sustain, C#2 staccato. */
/** RMS level in dB of the first `seconds` of a PCM WAV (16/24-bit or float, every channel). */
async function wavDb(path, seconds) {
  const b = await readFile(path);
  let p = 12, fmt, data;
  while (p + 8 <= b.length) {
    const id = b.toString('ascii', p, p + 4), size = b.readUInt32LE(p + 4);
    if (id === 'fmt ') fmt = { tag: b.readUInt16LE(p + 8), ch: b.readUInt16LE(p + 10), sr: b.readUInt32LE(p + 12), bits: b.readUInt16LE(p + 22) };
    if (id === 'data') { data = { at: p + 8, size }; break; }
    p += 8 + size + (size & 1);
  }
  if (!fmt || !data) throw new Error(`${path}: not a WAV`);
  const bytes = fmt.bits / 8, frames = Math.min(Math.floor(data.size / bytes / fmt.ch), Math.floor(fmt.sr * seconds));
  let sum = 0;
  for (let i = 0; i < frames * fmt.ch; i++) {
    const o = data.at + i * bytes;
    const x = fmt.tag === 3 ? b.readFloatLE(o) : bytes === 3 ? b.readIntLE(o, 3) / 8388608 : b.readInt16LE(o) / 32768;
    sum += x * x;
  }
  return 10 * Math.log10(sum / (frames * fmt.ch) + 1e-12);
}

// The key each source's file names call C4 (found by measuring the recordings' pitch).
// The glockenspiel, kalimba and marimba files are named an octave below what they sound; a
// tubular bell is named by its strike tone (its strongest partials are an octave above it).
const GLOCK_C4 = 72, TB_C4 = 60, KAL_C4 = 72, MAR_C4 = 72, FM_C4 = 60;

const trees = {};
/** Every file path of a source repository at its pinned commit: one GitHub API call, cached in
 *  target/keys-kits/ (GITHUB_TOKEN, if set, is sent with it). */
async function repoTree(src, label) {
  if (trees[label]) return trees[label];
  const cache = join(root, 'target', 'keys-kits', `${label}-tree-${src.commit.slice(0, 10)}.json`);
  try { return (trees[label] = JSON.parse(await readFile(cache, 'utf8'))); } catch { /* not cached */ }
  const headers = process.env.GITHUB_TOKEN ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {};
  const res = await fetch(`https://api.github.com/repos/${src.repo}/git/trees/${src.commit}?recursive=1`, { headers });
  if (!res.ok) throw new Error(`${label} tree: HTTP ${res.status}`);
  trees[label] = (await res.json()).tree.filter(t => t.type === 'blob').map(t => t.path);
  await mkdir(dirname(cache), { recursive: true });
  await writeFile(cache, JSON.stringify(trees[label]));
  return trees[label];
}

/** Velocity bands for `n` recorded dynamics, soft to loud. */
const BANDS = { 1: [[1, 127]], 2: [[1, 80], [81, 127]], 3: [[1, 50], [51, 95], [96, 127]], 4: [[1, 40], [41, 75], [76, 105], [106, 127]] };

/** The regions of one folder of recordings: `parse(name)` gives a file's key, dynamic (a
 *  number, soft to loud) and round robin, or null to leave the file out. Each recorded note
 *  covers the keys halfway to its neighbours inside `lo..hi`; a dynamic missing at a note
 *  borrows the nearest recorded one. Returns the kit's files and the `<group>`s. */
function folderRegions({ tree, dir, parse, lo, hi, prefix = '' }) {
  const parsed = tree
    .filter(p => p.startsWith(dir + '/') && !p.slice(dir.length + 1).includes('/') && p.endsWith('.wav'))
    .map(p => { const n = p.slice(dir.length + 1, -4); const r = parse(n); return r && { n, path: p, rr: 1, v: 0, ...r }; })
    .filter(Boolean);
  if (!parsed.length) throw new Error(`${dir}: no recordings`);
  const dyns = [...new Set(parsed.map(p => p.v))].sort((a, b) => a - b);
  const sp = spans(parsed.map(p => p.k), lo, hi).filter(r => r.lo <= hi && r.hi >= lo);
  const files = [];
  /** The groups; `fix` (from [`evened`]) adds each recording's own `volume` and `tune`. */
  const text = (fix = new Map()) => {
    let o = '';
    dyns.forEach((d, i) => {
      const [lv, hv] = BANDS[dyns.length][i];
      o += `<group>${dyns.length > 1 ? ` lovel=${lv} hivel=${hv}` : ''}\n`;
      for (const r of sp) {
        const at = parsed.filter(p => p.k === r.root);
        const near = [...new Set(at.map(p => p.v))].sort((a, b) => Math.abs(dyns.indexOf(a) - i) - Math.abs(dyns.indexOf(b) - i))[0];
        const takes = at.filter(p => p.v === near).sort((a, b) => a.rr - b.rr);
        takes.forEach((t, j) => {
          const file = `${prefix}${t.n}.wav`;
          if (!files.some(f => f.path === t.path)) files.push({ file, path: t.path, k: t.k, v: t.v });
          const rr = takes.length > 1 ? ` seq_length=${takes.length} seq_position=${j + 1}` : '';
          const f = fix.get(file);
          const own = (f?.volume ? ` volume=${f.volume.toFixed(1)}` : '') + (f?.tune ? ` tune=${f.tune}` : '');
          o += `<region> sample=${file} lokey=${Math.max(r.lo, lo)} hikey=${Math.min(r.hi, hi)} pitch_keycenter=${r.root}${rr}${own}\n`;
        });
      }
    });
    return o;
  };
  text();
  return { files, text };
}

/** A WAV's samples, channels averaged; with `loudest`, each frame's largest channel magnitude
 *  instead (an attack in one channel of a spaced pair can cancel in the average). */
async function readMono(path, loudest = false) {
  const b = await readFile(path);
  let p = 12, fmt, data;
  while (p + 8 <= b.length) {
    const id = b.toString('ascii', p, p + 4), size = b.readUInt32LE(p + 4);
    if (id === 'fmt ') fmt = { tag: b.readUInt16LE(p + 8), ch: b.readUInt16LE(p + 10), sr: b.readUInt32LE(p + 12), bits: b.readUInt16LE(p + 22) };
    if (id === 'data') { data = { at: p + 8, size: Math.min(size, b.length - p - 8) }; break; }
    p += 8 + size + (size & 1);
  }
  if (!fmt || !data) throw new Error(`${path}: not a WAV`);
  const bytes = fmt.bits / 8, frames = Math.floor(data.size / bytes / fmt.ch);
  const x = new Float32Array(frames);
  for (let i = 0; i < frames; i++) {
    let s = 0, top = 0;
    for (let c = 0; c < fmt.ch; c++) {
      const o = data.at + (i * fmt.ch + c) * bytes;
      const v = fmt.tag === 3 ? b.readFloatLE(o) : bytes === 3 ? b.readIntLE(o, 3) / 8388608 : b.readInt16LE(o) / 32768;
      s += v;
      top = Math.max(top, Math.abs(v));
    }
    x[i] = loudest ? top : s / fmt.ch;
  }
  return { x, sr: fmt.sr };
}

/** How far (cents) the partial nearest `key`'s pitch is from it, over `secs` from `after` seconds
 *  (by default the half second after the attack): a Goertzel scan of ±`span` cents. `null` when the strongest point is at the scan's
 *  edge (no partial there: the note is not what its name says). */
function centsOff({ x, sr }, key, { span = 70, after = 0.06, secs = 0.5 } = {}) {
  const from = Math.min(Math.floor(after * sr), Math.max(0, x.length - 2048));
  const n = Math.min(Math.floor(secs * sr), x.length - from);
  const power = c => {
    const w = 2 * Math.PI * 440 * 2 ** ((key - 69 + c / 100) / 12) / sr, k = 2 * Math.cos(w);
    let a = 0, b = 0;
    for (let i = 0; i < n; i++) { const t = x[from + i] * (0.5 - 0.5 * Math.cos(2 * Math.PI * i / n)) + k * a - b; b = a; a = t; }
    return a * a + b * b - k * a * b;
  };
  let best = -span, bp = 0;
  for (let c = -span; c <= span; c += 2) { const pw = power(c); if (pw > bp) { bp = pw; best = c; } }
  return Math.abs(best) >= span ? null : best;
}

/** Each recording's own `volume` and `tune`, from measuring the files in `dir`.
 *  `level` (seconds of the start to measure): inside a dynamic, a note that stands out from its
 *  neighbours is brought to them, and the slope from one end of the range to the other is halved
 *  (as the guitars are levelled). `tune`: the note is brought onto its key when it is more than
 *  `tune` cents off. */
async function evened(dir, files, { level, tune }) {
  const fix = new Map(files.map(f => [f.file, {}]));
  const audio = new Map();
  for (const f of files) audio.set(f.file, await readMono(join(dir, f.file)));
  if (tune != null) {
    for (const f of files) {
      const c = centsOff(audio.get(f.file), f.k);
      if (c == null) console.warn(`  ${f.file}: no partial at its key`);
      else if (Math.abs(c) > tune) fix.get(f.file).tune = -c;
    }
  }
  if (level != null) {
    const db = ({ x, sr }) => { const n = Math.min(x.length, Math.floor(sr * level)); let s = 0; for (let i = 0; i < n; i++) s += x[i] * x[i]; return 10 * Math.log10(s / n + 1e-12); };
    for (const v of new Set(files.map(f => f.v))) {
      // one level per note: the mean of its round robins
      const keys = [...new Set(files.filter(f => f.v === v).map(f => f.k))].sort((a, b) => a - b);
      const lv = keys.map(k => { const at = files.filter(f => f.v === v && f.k === k); return at.reduce((s, f) => s + db(audio.get(f.file)), 0) / at.length; });
      const mean = lv.reduce((a, b) => a + b, 0) / lv.length;
      const near = i => { const w = lv.slice(Math.max(0, i - 2), i + 3).sort((a, b) => a - b); return w[w.length >> 1]; };
      keys.forEach((k, i) => {
        const d = Math.max(-6, Math.min(6, mean + 0.5 * (near(i) - mean) - lv[i]));
        for (const f of files.filter(f => f.v === v && f.k === k)) fix.get(f.file).volume = Math.abs(d) >= 0.5 ? d : 0;
      });
    }
  }
  return fix;
}

/** A VCSL instrument mapped straight from one folder (see [`folderRegions`]); `even` has its
 *  recordings measured and evened ([`evened`]). `kit` is the library kit, `id` the instrument. */
function vcslKit({ kit, id, name, title, description, what, dir, lo, hi, parse, global, even, notes = [] }) {
  return {
    id: kit,
    name,
    description,
    attribution: `${what} from the Versilian Community Sample Library (VCSL) by Versilian Studios LLC, released to the public domain under CC0-1.0.`,
    source: VCSL,
    files: async () => {
      const r = folderRegions({ tree: await repoTree(VCSL, 'vcsl'), dir, lo, hi, parse });
      const after = async cache => ({
        [id]: header(title, `${what} from the Versilian Community Sample Library by Versilian Studios`, VCSL, [
          'Mapping by Synkopa.',
          ...(even ? ['Each note is levelled against its neighbours (scripts/keys-kits.mjs measures the recordings).'] : []),
          ...notes,
        ]) + `\n<global> ${global}\n` + r.text(even ? await evened(cache, r.files, even) : undefined),
      });
      return { files: r.files, after };
    },
  };
}

/** Kits whose recordings begin with silence before the note (up to 100 ms on the kalimba): every
 *  region of theirs starts at its attack, so a note sounds when it is played. The value is the
 *  longest rise (ms) kept before the strike: a struck or plucked note is loud within a few
 *  milliseconds, so what comes earlier is the player (a finger settling on a tine); a blown note
 *  swells, and all of its rise is kept. */
const ATTACK_FROM = new Map([
  ['upright-piano', 8], ['harp', 8], ['vibraphone', 8], ['glockenspiel-keys', 8], ['tubular-bells', 8], ['kalimba', 8], ['marimba-keys', 8],
  ['flute', Infinity], ['cello', Infinity], ['clarinet', Infinity], ['celesta', 8],
]);

/** The frame a recording's note starts at: 2 ms before its attack. The attack begins at the first
 *  frame above −30 dB of the peak, or `rise` ms before the first frame above −12 dB if that is
 *  later (see [`ATTACK_FROM`]). */
async function attackFrame(path, rise) {
  // the loudest channel of each frame: the note starts when either side does
  const { x, sr } = await readMono(path, true);
  let peak = 0;
  for (const v of x) peak = Math.max(peak, v);
  const first = db => { const f = peak * 10 ** (db / 20); let i = 0; while (i < x.length && Math.abs(x[i]) < f) i++; return i; };
  const at = Math.max(first(-30), first(-12) - Math.round(rise * 0.001 * sr));
  return Math.max(0, at - Math.round(0.002 * sr));
}

/** `text` with an `offset` on every region whose recording (in `dir`) starts late. */
async function fromAttack(text, dir, rise) {
  const lines = text.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const m = /^<region> sample=(\S+)/.exec(lines[i]);
    if (!m || / offset=/.test(lines[i])) continue;
    const at = await attackFrame(join(dir, m[1]), rise);
    if (at > 0) lines[i] += ` offset=${at}`;
  }
  return lines.join('\n');
}

let bgCache;
/** Every sample file of Black and Green Guitars at the pinned commit (not every note has every
 *  round robin), cached in target/keys-kits/. */
async function bgTree() {
  if (bgCache) return bgCache;
  const cache = join(root, 'target', 'keys-kits', `bg-tree-${BG.commit.slice(0, 10)}.json`);
  try { return (bgCache = JSON.parse(await readFile(cache, 'utf8'))); } catch { /* not cached */ }
  const headers = process.env.GITHUB_TOKEN ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {};
  const res = await fetch(`https://api.github.com/repos/${BG.repo}/git/trees/${BG.commit}?recursive=1`, { headers });
  if (!res.ok) throw new Error(`Black and Green tree: HTTP ${res.status}`);
  bgCache = (await res.json()).tree.filter(t => t.type === 'blob').map(t => t.path);
  await mkdir(dirname(cache), { recursive: true });
  await writeFile(cache, JSON.stringify(bgCache));
  return bgCache;
}

function bgGuitar({ id, name, folder, description, attribution, gain }) {
  return {
    id,
    name,
    description,
    attribution,
    source: BG,
    files: async () => {
      const tree = new Set(await bgTree());
      const notes = [];
      for (const oct of [3, 4, 5, 6, 7]) for (const n of ['c', 'db', 'd', 'eb', 'e', 'f', 'gb', 'g', 'ab', 'a', 'bb', 'b']) {
        // Karoryfer names its notes an octave up: e3 is E2, key 40
        const k = 12 * oct + ['c', 'db', 'd', 'eb', 'e', 'f', 'gb', 'g', 'ab', 'a', 'bb', 'b'].indexOf(n);
        if (k >= 40 && k <= 86) notes.push({ n: n + oct, k });
      }
      const files = [];
      const take = (dir, f) => { if (!files.some(x => x.file === f)) files.push({ file: f, path: `Samples/${folder}/${dir}/${f}` }); return f; };
      /** The round robins `pattern(i)` (i = 1..) that exist. */
      const rrs = (dir, pattern) => { const out = []; for (let i = 1; tree.has(`Samples/${folder}/${dir}/${pattern(i)}`); i++) out.push(take(dir, pattern(i))); return out; };
      const rr = (list, attrs) => list.map((f, i) => `<region> sample=${f}${list.length > 1 ? ` seq_length=${list.length} seq_position=${i + 1}` : ''}${attrs}\n`).join('');
      const layers = [['p', 1, 42], ['mf', 43, 84], ['f', 85, 127]];
      const ord = notes.map(({ n }) => layers.map(([d]) => {
        const list = rrs('ord', i => `twang_${n}_${d}_rr${i}.wav`);
        if (!list.length) throw new Error(`${id}: no ${d} take of ${n}`);
        return list;
      }));
      const stac = notes.map(({ n }) => rrs('stac', i => `staccato_${n}_rr${i}.wav`));
      const rel = notes.map(({ n }) => rrs('rel', i => `release_${n}_rr${i}.wav`));
      // the mapping is written once the recordings are here: it evens out their levels
      const after = async dir => {
        // each note's pick, as loud as the first 150 ms of its mf takes; the staccato's the same way
        const lvl = async list => { let s = 0; for (const f of list) s += await wavDb(join(dir, f), 0.15); return s / list.length; };
        const sus = [], st = [];
        for (let i = 0; i < notes.length; i++) { sus.push(await lvl(ord[i][1])); st.push(await lvl(stac[i])); }
        // a note that stands out from its neighbours is brought to them, and the slope from the
        // booming low strings to the thin top is halved; the staccato is matched to the sustain
        const mean = sus.reduce((a, b) => a + b, 0) / sus.length;
        const near = i => { const w = sus.slice(Math.max(0, i - 3), i + 4).sort((a, b) => a - b); return w[w.length >> 1]; };
        const fix = sus.map((l, i) => Math.max(-6, Math.min(6, mean + 0.5 * (near(i) - mean) - l)));
        const fixSt = st.map((l, i) => Math.max(-15, Math.min(9, sus[i] + fix[i] - l)));
        const db = x => x.toFixed(1);
        let o = header(name, `${name.replace(/ Guitar$/, '')} from Black And Green Guitars by Karoryfer Samples`, BG,
          ['Every semitone sampled; one velocity curve across the dynamic layers; each note levelled against its',
            'neighbours (scripts/keys-kits.mjs measures the recordings); a release noise per note.']);
        // a guitar string falls away slowly while held and stops in a quarter second when the hand lets go
        o += `\n<global> sw_lokey=36 sw_hikey=37 sw_default=36 ampeg_attack=0.002 ampeg_release=0.25 amp_veltrack=70 global_volume=${gain}\n`;
        o += '\n<master> sw_last=36 sw_label=Sustain\n';
        notes.forEach(({ k }, i) => layers.forEach(([, lv, hv], j) => { o += `<group> key=${k} lovel=${lv} hivel=${hv} volume=${db(fix[i])}\n` + rr(ord[i][j], ''); }));
        o += '\n<master> sw_last=37 sw_label=Staccato\n';
        notes.forEach(({ k }, i) => { o += `<group> key=${k} volume=${db(fixSt[i])}\n` + rr(stac[i], ''); });
        // the hand damping the string as it lets go (Karoryfer's default is about −12 dB; −9 is heard without a chord's six stacking into a thud), fainter the longer the note rang
        o += '\n<master> trigger=release rt_decay=5 amp_veltrack=40\n';
        notes.forEach(({ k }, i) => { o += `<group> key=${k} volume=${db(fix[i] - 9)}\n` + rr(rel[i], ''); });
        return { [id]: o };
      };
      return { files, after };
    },
  };
}

/** Karoryfer's Growlybass: a Jazz Bass recorded direct, both pickups full up, at every minor
 *  third from C#1 (the E string tuned down) to D#4. Sustained in four dynamics (the string growls
 *  against the frets when hit hard) x 4 round robins, staccato and release noises x 5. */
const electricBass = {
  id: 'electric-bass',
  name: 'Electric Bass',
  description: 'Karoryfer Growlybass for Synkopa Instruments: 14 notes x 4 dynamics x 4 round robins, staccato, release noises',
  attribution: 'Growlybass by Karoryfer Lecolds, released to the public domain under CC0-1.0. Source: https://github.com/sfzinstruments/karoryfer.growlybass',
  source: GROWLY,
  files: async () => {
    const tree = await repoTree(GROWLY, 'growlybass');
    // they name their notes an octave up: e2 is E1, key 28
    const at = n => key(n, 48);
    const take = (dir, parse) => folderRegions({ tree, dir, parse, lo: 23, hi: 69 });
    const sus = take('sustain', n => { const m = /^([a-g]b?\d)_(pp|p|f|ff)_rr(\d)$/.exec(n); return m && { k: at(m[1]), v: ['pp', 'p', 'f', 'ff'].indexOf(m[2]), rr: Number(m[3]) }; });
    const stac = take('staccato', n => { const m = /^([a-g]b?\d)_staccato_rr(\d)$/.exec(n); return m && { k: at(m[1]), rr: Number(m[2]) }; });
    const rel = take('release', n => { const m = /^([a-g]b?\d)_rel_rr(\d)$/.exec(n); return m && { k: at(m[1]), rr: Number(m[2]) }; });
    const after = async cache => {
      let o = header('Electric Bass', 'Growlybass by Karoryfer Lecolds', GROWLY, [
        'Mapping by Synkopa: each note levelled against its neighbours and brought onto its key',
        '(scripts/keys-kits.mjs measures the recordings); a release noise per note.',
      ]);
      // one correction per note, from where its string settles: a hard hit starts sharp and
      // sinks onto it, which is the sound of it
      const tune = new Map();
      for (const k of new Set(sus.files.map(f => f.k))) {
        const c = [];
        for (const f of sus.files.filter(f => f.k === k)) c.push(centsOff(await readMono(join(cache, f.file)), k, { after: 1, secs: 1 }));
        const got = c.filter(v => v != null).sort((a, b) => a - b);
        tune.set(k, -got[got.length >> 1]);
      }
      const even = async (r, level) => {
        const fix = await evened(cache, r.files, { level });
        for (const f of r.files) if (Math.abs(tune.get(f.k)) > 3) fix.get(f.file).tune = tune.get(f.k);
        return r.text(fix);
      };
      // the fretting hand stops a bass string at once: a short release keeps lines tight
      o += '\n<global> sw_lokey=16 sw_hikey=17 sw_default=16 ampeg_release=0.12 amp_veltrack=70\n';
      o += '\n<master> sw_last=16 sw_label=Sustain global_volume=4\n' + await even(sus, 0.5);
      o += '\n<master> sw_last=17 sw_label=Staccato global_volume=4\n' + await even(stac, 0.2);
      o += '\n<master> trigger=release rt_decay=5 amp_veltrack=40 global_volume=-5\n' + rel.text();
      return { 'electric-bass': o };
    };
    return { files: [...sus.files, ...stac.files, ...rel.files], after };
  },
};

/** Loop points for a sustained recording that does not loop by itself (a bowed note):
 *  `[start, end, crossfade]` in frames, or null when the recording is too short. The loop
 *  ends before the recording fades out (its last steady frame) and starts as early as the
 *  note is steady (`from` seconds), at the point whose `crossfade` frames before it best
 *  match the loop's last ones: the player fades one into the other, so similar sound there
 *  (level and waveform) makes the pass through the loop's end unheard. */
function loopPoints({ x, sr }, key, { from = 0.8, minLen = 1.2, fade = 0.2 } = {}) {
  const win = Math.round(0.05 * sr);
  const rms = [];
  for (let i = 0; i + win <= x.length; i += win) { let e = 0; for (let j = i; j < i + win; j++) e += x[j] * x[j]; rms.push(Math.sqrt(e / win)); }
  const steady = rms.slice(Math.floor(from * sr / win)).sort((a, b) => a - b)[Math.floor((rms.length - from * sr / win) / 2)] ?? 0;
  // the last 50 ms block within 1.5 dB of the steady level (the bow keeps the note even to
  // there), less a block for safety
  let last = rms.length - 1;
  while (last > 0 && rms[last] < steady * 0.84) last--;
  const end = (last - 1) * win;
  const xf = Math.round(fade * sr);
  // as long a loop as the recording allows, at least `minLen` (a short loop is heard repeating)
  const lo = Math.max(Math.round(from * sr), xf);
  const hi = Math.max(Math.min(end - Math.round(2 * minLen * sr), Math.round((lo + end - minLen * sr) / 2)), Math.min(lo, end - Math.round(minLen * sr)));
  if (end - lo < minLen * sr) return null;
  const period = sr / (440 * 2 ** ((key - 69) / 12));
  const tail = x.subarray(end - xf, end);
  let te = 0; for (const v of tail) te += v * v;
  // correlation of the crossfade window before `s` with the loop's last one (1 = the same sound)
  const score = (s, step = 1) => {
    let c = 0, e = 0;
    for (let j = 0; j < xf; j += step) { const a = x[s - xf + j]; c += a * tail[j]; e += a * a; }
    // a level step is heard as much as a mismatched waveform: 1 dB costs 0.1
    return c / Math.sqrt(e * te / step + 1e-12) - 0.1 * Math.abs(10 * Math.log10((e * step + 1e-12) / (te + 1e-12)));
  };
  let best = lo, bs = -2;
  // coarse: whole periods back from the end, every 4th frame of the window; then the frame
  for (let m = Math.floor((end - hi) / period); end - m * period >= lo; m++) {
    const s = Math.round(end - m * period), sc = score(s, 4);
    if (sc > bs) { bs = sc; best = s; }
  }
  const around = best, half = Math.ceil(period / 2);
  for (let s = Math.max(lo, around - half); s <= Math.min(hi, around + half); s++) {
    const sc = score(s);
    if (sc > bs) { bs = sc; best = s; }
  }
  return [best, end - 1, xf / sr];
}

/** Karoryfer x bigcat cello: Kamila Borowiak's cello, close and dry, at every minor third from
 *  C2 to C6. Sustain (4 dynamics, down and up bow), staccato (4 dynamics x 4 round robins) and
 *  pizzicato (4 round robins, to A4). Their files name C4 as middle C an octave down (C1 is the
 *  open C string, key 36: checked by pitch). The sustains last 3.5 to 5 s and are looped. */
const cello = {
  id: 'cello',
  name: 'Solo Cello',
  description: 'Karoryfer x bigcat solo cello for Synkopa Instruments: sustain (4 dynamics, 2 bowings), staccato (4 x 4 round robins), pizzicato',
  attribution: 'Karoryfer x bigcat cello by Karoryfer Samples and bigcat instruments, played by Kamila Borowiak, released to the public domain under CC0-1.0. Source: https://github.com/sfzinstruments/karoryfer-bigcat.cello',
  source: KBC,
  files: async () => {
    const tree = await repoTree(KBC, 'cello');
    const dyn = { p: 0, mp: 1, mf: 2, f: 3 };
    const arts = [
      { dir: 'sus', sw: 24, label: 'Sustain', hi: 88, re: /^([A-G]b?\d)_(p|mp|mf|f)_(d|g)$/, rr: m => (m[3] === 'd' ? 1 : 2), level: 1.5 },
      { dir: 'staccato', sw: 25, label: 'Staccato', hi: 88, re: /^([A-G]b?\d)_(p|mp|mf|f)_?(\d)$/, rr: m => Number(m[3]), level: 0.25 },
      { dir: 'pizzcato', sw: 26, label: 'Pizzicato', hi: 76, re: /^([A-G]b?\d)_(\d)$/, rr: m => Number(m[2]), level: 0.3 },
    ].map(a => ({
      ...a,
      r: folderRegions({
        tree, dir: `Samples/${a.dir}`, lo: 36, hi: a.hi, prefix: `${a.dir === 'pizzcato' ? 'pizz' : a.dir}-`,
        parse: n => { const m = a.re.exec(n); return m && { k: key(m[1], 72), v: a.dir === 'pizzcato' ? 0 : dyn[m[2]], rr: a.rr(m) }; },
      }),
    }));
    const env = {
      Sustain: 'ampeg_attack=0.01 ampeg_release=0.4 amp_veltrack=45 global_volume=4 pitchlfo_depth=12 pitchlfo_freq=5.6 pitchlfo_delay=0.3 pitchlfo_fade=0.6 amplfo_depth=0.5 amplfo_freq=5.6 amplfo_delay=0.3 amplfo_fade=0.6',
      Staccato: 'ampeg_release=0.35 amp_veltrack=45 global_volume=3',
      Pizzicato: 'ampeg_release=0.6 amp_veltrack=70 global_volume=8',
    };
    const after = async cache => {
      let o = header('Solo Cello', 'Karoryfer x bigcat cello by Karoryfer Samples and bigcat instruments, played by Kamila Borowiak', KBC, [
        'Mapping by Synkopa: three articulations on keyswitches C0..D0 (keys 24..26), every recorded',
        'dynamic and round robin (the two sustain takes are a down and an up bow); each note levelled',
        'against its neighbours, and every sustain looped through a crossfade (scripts/keys-kits.mjs',
        'measures the recordings).',
      ]);
      o += '\n<global> sw_lokey=24 sw_hikey=26 sw_default=24\n';
      for (const a of arts) {
        let text = a.r.text(await evened(cache, a.r.files, { level: a.level }));
        if (a.dir === 'sus') text = (await sustainLoops('cello', cache, a.r.files))(text);
        o += `\n<master> sw_last=${a.sw} sw_label=${a.label} ${env[a.label]}\n` + text;
      }
      return { cello: o };
    };
    return { files: arts.flatMap(a => a.r.files), after };
  },
};

/** Loop points for every sustain of a kit (see [`loopPoints`]); a short take loops sooner and
 *  shorter, and a sustain that cannot loop stops the build: it would stop while held. */
async function sustainLoops(kit, cache, files) {
  const lp = new Map();
  for (const f of files) {
    const m = await readMono(join(cache, f.file));
    const p = loopPoints(m, f.k) ?? loopPoints(m, f.k, { from: 0.3, minLen: 0.6, fade: 0.12 });
    if (!p) throw new Error(`${kit}: no loop in ${f.file}`);
    lp.set(f.file, p);
  }
  return text => text.replace(/^(<region> sample=(\S+).*)$/gm, (line, l, file) => {
    const p = lp.get(file);
    return p ? `${l} loop_mode=loop_continuous loop_start=${p[0]} loop_end=${p[1]} loop_crossfade=${p[2].toFixed(3)}` : l;
  });
}

/** VSCO 2 CE B-flat clarinet: sustains (3 dynamics) and staccatos (3 dynamics x 2 round robins)
 *  at every third from concert D3 up. VSCO names its notes with C3 = middle C. */
const clarinet = {
  id: 'clarinet',
  name: 'Clarinet',
  description: 'VSCO 2 clarinet for Synkopa Instruments: sustain (3 dynamics, looped), staccato (3 dynamics x 2 round robins)',
  attribution: 'Clarinet from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
  source: VSCO,
  files: async () => {
    const tree = await vscoTree();
    const parse = re => n => { const m = re.exec(n); return m && { k: key(m[1], 72), v: Number(m[2]), rr: Number(m[3]) }; };
    const arts = [
      ['susLong', 24, 'Sustain', /^DCClar_susLong_([A-G]#?\d)_v(\d)_rr(\d)_sum$/, 1.5],
      ['stac', 25, 'Staccato', /^DCClar_stac_([A-G]#?\d)_v(\d)_rr(\d)_sum$/, 0.25],
    ].map(([dir, sw, label, re, level]) => ({ dir, sw, label, level, r: folderRegions({ tree, dir: `Woodwinds/Clarinet/${dir}`, parse: parse(re), lo: 50, hi: 94, prefix: `${dir}-` }) }));
    const env = {
      Sustain: 'ampeg_attack=0.01 ampeg_release=0.25 amp_veltrack=50 global_volume=6',
      Staccato: 'ampeg_release=0.18 amp_veltrack=50 global_volume=9',
    };
    const after = async cache => {
      let o = header('Clarinet', 'Clarinet from VSCO 2 Community Edition by Versilian Studios', VSCO, [
        'Mapping by Synkopa: two articulations on keyswitches C0 and C#0 (keys 24, 25), round robins',
        'where they were recorded; each note levelled against its neighbours, and every sustain looped',
        'through a crossfade (scripts/keys-kits.mjs measures the recordings).',
      ]);
      o += '\n<global> sw_lokey=24 sw_hikey=25 sw_default=24\n';
      for (const a of arts) {
        let text = a.r.text(await evened(cache, a.r.files, { level: a.level, tune: 5 }));
        if (a.dir === 'susLong') text = (await sustainLoops('clarinet', cache, a.r.files))(text);
        o += `\n<master> sw_last=${a.sw} sw_label=${a.label} ${env[a.label]}\n` + text;
      }
      return { clarinet: o };
    };
    return { files: arts.flatMap(a => a.r.files), after };
  },
};

/** stamperadam's celesta (Freesound pack 6166, CC0), mirrored as the `samples-celesta-v1`
 *  pre-release because Freesound needs a login to download: C, E and G# from C4 to G#7 at two
 *  dynamics, and the key mechanism's release noise. */
const celesta = {
  id: 'celesta',
  name: 'Celesta',
  description: 'Celesta for Synkopa Instruments: 12 notes x 2 dynamics, key-release mechanism noise',
  attribution: 'Celeste Samples by stamperadam (Freesound pack 6166), released to the public domain under CC0-1.0. Source: https://freesound.org/people/stamperadam/packs/6166/, mirrored at https://github.com/miskibin/synkopa/releases/tag/samples-celesta-v1',
  source: CELESTA,
  files: async () => {
    // the release's assets, as a tree for folderRegions
    const notes = ['C', 'E', 'Gs'].flatMap(n => [4, 5, 6, 7].map(o => `${n}${o}`));
    const tree = notes.flatMap(n => ['soft', 'hard'].map(d => `celesta/celesta-${n}-${d}.wav`));
    const r = folderRegions({
      tree, dir: 'celesta', lo: 60, hi: 108,
      parse: n => { const m = /^celesta-([A-G])(s?)(\d)-(soft|hard)$/.exec(n); return m && { k: key(`${m[1]}${m[2] ? '#' : ''}${m[3]}`), v: m[4] === 'hard' ? 1 : 0 }; },
    });
    const mech = { file: 'celesta-mech.wav', path: 'celesta-mech.wav' };
    const after = async cache => {
      let o = header('Celesta', 'Celeste Samples by stamperadam', CELESTA, [
        'Mapping by Synkopa: every recorded note and both dynamics, each note levelled against its',
        'neighbours and tuned onto its key (scripts/keys-kits.mjs measures the recordings); the',
        "dampers fall as a key comes up, with the mechanism's own noise.",
      ]);
      o += '\n<global> ampeg_release=0.35 amp_veltrack=60 global_volume=1\n<master>\n';
      o += r.text(await evened(cache, r.files, { level: 0.5, tune: 8 }));
      o += `\n<master> trigger=release rt_decay=4 amp_veltrack=40\n<region> sample=${mech.file} lokey=60 hikey=108 pitch_keytrack=0 volume=-14\n`;
      return { celesta: o };
    };
    return { files: [...r.files, mech], after };
  },
};

const KITS = [
  {
    id: 'salamander-piano',
    name: 'Salamander Grand Piano',
    description: 'Yamaha C5 grand for Synkopa Instruments: 30 notes x 4 dynamics, 88 key-release noises',
    attribution: 'Salamander Grand Piano V3 by Alexander Holm, licensed CC-BY-3.0. Source: https://github.com/sfzinstruments/SalamanderGrandPiano',
    source: SAL,
    // the mapping is hand-tuned (crates/engine/instruments/grand-piano.sfz): only the files
    files: () => {
      const notes = ['A0', 'C1', 'D#1', 'F#1', 'A1', 'C2', 'D#2', 'F#2', 'A2', 'C3', 'D#3', 'F#3', 'A3', 'C4', 'D#4', 'F#4', 'A4', 'C5', 'D#5', 'F#5', 'A5', 'C6', 'D#6', 'F#6', 'A6', 'C7', 'D#7', 'F#7', 'A7', 'C8'];
      const f = [];
      for (const l of [1, 6, 11, 16]) for (const n of notes) f.push({ file: `${n}v${l}.flac`, path: `Samples/${n}v${l}.flac` });
      for (let i = 1; i <= 88; i++) f.push({ file: `rel${i}.flac`, path: `Samples/rel${i}.flac` });
      return { files: f };
    },
  },
  {
    id: 'e-pianos',
    name: 'Electric Pianos',
    description: 'Wurlitzer EP200, Yamaha CP80 and Hohner Pianet T for Synkopa Instruments',
    attribution: "Greg Sullivan's E-Pianos (Wurlitzer EP200, Yamaha CP80, Hohner Pianet T) by Greg Sullivan, SFZ mapping by kinwie, licensed CC-BY-3.0. Source: https://github.com/sfzinstruments/GregSullivan.E-Pianos",
    source: GSEP,
    files: async () => {
      const files = [];
      const sfz = {};
      // `trim` (dB) levels each with the pianos: keys_demo plays them all the same phrase
      for (const [id, dir, file, prefix, title, trim] of [
        ['wurlitzer', 'Wurlitzer EP200', 'Wurlitzer EP200.sfz', 'wurli-', 'Wurlitzer EP200', 4.5],
        ['cp80', 'CP80', 'CP80.sfz', 'cp80-', 'Electric Grand CP80', 4],
        ['pianet', 'Pianet T', 'Pianet T.sfz', 'pianet-', 'Pianet T', 2.5],
      ]) {
        const res = await fetch(raw(GSEP.repo, GSEP.commit, `${dir}/${file}`));
        if (!res.ok) throw new Error(`${dir}/${file}: HTTP ${res.status}`);
        let text = await res.text();
        const ext = /#define \$EXT (\S+)/.exec(text)?.[1] ?? 'flac';
        // the kit's files are flat: the default path becomes the instrument's file prefix
        text = text.replace(/default_path=Samples\//, `default_path=${prefix}`);
        text = text.replace(/<global>\r?\n/, `<global>\nglobal_volume=${trim}\n`);
        // their release knob's default (0.1 s) gates chords off; 0.3 s lets them ring out
        text = text.replace('set_hdcc$RELEASE=0.05', 'set_hdcc$RELEASE=0.15');
        for (const m of text.matchAll(/sample=(\S+)/g)) {
          const name = m[1].replace('$EXT', ext);
          if (!files.some(f => f.file === prefix + name)) files.push({ file: prefix + name, path: `${dir}/Samples/${name}` });
        }
        sfz[id] = header(title, `${title} by Greg Sullivan, mapping by kinwie`, GSEP, [
          "The original mapping, with its sample folder renamed to the kit's flat files and a",
          'global_volume that levels it with the other instruments.',
        ]) + text;
      }
      return { files, sfz };
    },
  },
  {
    id: 'upright-piano',
    name: 'Upright Piano',
    description: 'VSCO 2 upright piano for Synkopa Instruments: C and G of every octave, 3 dynamics, 2 round robins',
    attribution: 'Upright Nr1 from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VSCO,
    files: () => {
      const dir = 'Keys/Upright Nr1';
      const names = `UR1_C1_f_RR1 UR1_C1_f_RR2 UR1_C1_mf_RR2 UR1_C1_pp_RR1 UR1_C1_pp_RR2 UR1_C2_f_RR1 UR1_C2_f_RR2 UR1_C2_mf_RR1 UR1_C2_mf_RR2 UR1_C2_pp_RR1 UR1_C3_f_RR1 UR1_C3_f_RR2 UR1_C3_mf_RR1 UR1_C3_mf_RR2 UR1_C3_pp_RR1 UR1_C3_pp_RR2 UR1_C4_f_RR1 UR1_C4_f_RR2 UR1_C4_mf_RR1 UR1_C4_mf_RR2 UR1_C4_pp_RR1 UR1_C4_pp_RR2 UR1_C5_f_RR1 UR1_C5_f_RR2 UR1_C5_mf_RR1 UR1_C5_mf_RR2 UR1_C5_pp_RR1 UR1_C5_pp_RR2 UR1_C6_f_RR1 UR1_C6_f_RR2 UR1_C6_mf_RR1 UR1_C6_mf_RR2 UR1_C6_pp_RR1 UR1_C6_pp_RR2 UR1_C7_f_RR1 UR1_C7_f_RR2 UR1_C7_mf_RR1 UR1_C7_mf_RR2 UR1_C7_pp_RR1 UR1_C7_pp_RR2 UR1_G1_f_RR2 UR1_G1_mf_RR1 UR1_G1_mf_RR2 UR1_G1_pp_RR1 UR1_G2_f_RR1 UR1_G2_f_RR2 UR1_G2_mf_RR1 UR1_G2_mf_RR2 UR1_G2_pp_RR1 UR1_G3_f_RR1 UR1_G3_f_RR2 UR1_G3_mf_RR1 UR1_G3_mf_RR2 UR1_G3_pp_RR1 UR1_G3_pp_RR2 UR1_G4_f_RR1 UR1_G4_f_RR2 UR1_G4_mf_RR1 UR1_G4_mf_RR2 UR1_G4_pp_RR1 UR1_G4_pp_RR2 UR1_G5_f_RR1 UR1_G5_f_RR2 UR1_G5_mf_RR1 UR1_G5_mf_RR2 UR1_G5_pp_RR1 UR1_G5_pp_RR2 UR1_G6_f_RR1 UR1_G6_f_RR2 UR1_G6_mf_RR1 UR1_G6_mf_RR2 UR1_G6_pp_RR1 UR1_G6_pp_RR2 UR1_G7_f_RR1 UR1_G7_f_RR2 UR1_G7_mf_RR1 UR1_G7_mf_RR2 UR1_G7_pp_RR1 UR1_G7_pp_RR2`.split(' ');
      const parsed = names.map(n => {
        const [, note, dyn, rr] = /^UR1_([A-G]\d)_(pp|mf|f)_RR(\d)$/.exec(n);
        return { n, k: key(note), dyn, rr: Number(rr) };
      });
      const files = names.map(n => ({ file: `${n}.wav`, path: `${dir}/${n}.wav` }));
      const sp = spans(parsed.map(p => p.k), 21, 108);
      const layers = [['pp', 1, 50], ['mf', 51, 95], ['f', 96, 127]];
      let o = header('Upright Piano', 'Upright Nr1 from VSCO 2 Community Edition by Versilian Studios', VSCO, [
        'Mapping by Synkopa: three dynamics, two round robins where both were recorded.',
      ]);
      o += '\n<global> ampeg_release=0.35 amp_veltrack=70\n';
      for (const [dyn, lo, hi] of layers) {
        o += `\n<group> lovel=${lo} hivel=${hi}\n`;
        for (const s of sp) {
          const takes = parsed.filter(p => p.k === s.root && p.dyn === dyn).sort((a, b) => a.rr - b.rr);
          // a dynamic missing at this note borrows the nearest recorded one
          const use = takes.length ? takes : parsed.filter(p => p.k === s.root && p.dyn === (dyn === 'mf' ? 'f' : 'mf'));
          use.forEach((t, i) => {
            const rr = use.length > 1 ? ` seq_length=${use.length} seq_position=${i + 1}` : '';
            o += `<region> sample=${t.n}.wav lokey=${s.lo} hikey=${s.hi} pitch_keycenter=${s.root}${rr}\n`;
          });
        }
      }
      return { files, sfz: { 'upright-piano': o } };
    },
  },
  {
    id: 'string-section',
    name: 'String Section',
    description: 'VSCO 2 violin, viola and cello sections for Synkopa Instruments: sustain, tremolo, pizzicato, spiccato',
    attribution: 'Violin, viola and cello sections from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VSCO,
    files: async () => {
      const tree = await vscoTree();
      // VSCO names its notes with C3 = middle C (C4 is key 72 in their names)
      const sections = [
        { name: 'cello', root: 'Strings/Cello Section', dirs: { sustain: 'susvib', tremolo: 'trem', pizzicato: 'pizzT', spiccato: 'spic' }, keys: [33, 50], volume: 0 },
        { name: 'viola', root: 'Strings/Viola Section', dirs: { sustain: 'susvib', tremolo: 'trem', pizzicato: 'pizz', spiccato: 'spic' }, keys: [51, 59], volume: -1 },
        { name: 'violin', root: 'Strings/Violin Section', dirs: { sustain: 'susVib', tremolo: 'Trem', pizzicato: 'Pizz', spiccato: 'Spic' }, keys: [60, 93], volume: -1 },
      ];
      // keyswitch, label, envelope: bowed articulations swell in and ring out, plucked and
      // bounced ones play their recording
      const arts = [
        ['sustain', 24, 'Sustain', 'ampeg_attack=0.04 ampeg_release=1.4 global_volume=2.5'],
        ['tremolo', 25, 'Tremolo', 'ampeg_attack=0.03 ampeg_release=1.2'],
        ['pizzicato', 26, 'Pizzicato', 'ampeg_release=0.5 global_volume=7'],
        ['spiccato', 27, 'Spiccato', 'ampeg_release=0.2 global_volume=8'],
      ];
      const files = [];
      let o = header('String Section', 'Violin, viola and cello sections from VSCO 2 Community Edition by Versilian Studios', VSCO, [
        'Mapping by Synkopa: four articulations on keyswitches C0..D#0 (keys 24..27), each with the',
        'cellos low, the violas in the middle and the violins on top (split, not layered: two',
        'sections on one note comb-filter), two dynamics split at velocity 80, round robins where',
        'they were recorded.',
      ]);
      o += '\n<global> sw_lokey=24 sw_hikey=27 sw_default=24 amp_veltrack=40 global_volume=1.5\n';
      for (const [art, sw, label, env] of arts) {
        o += `\n<master> sw_last=${sw} sw_label=${label} ${env}\n`;
        for (const s of sections) {
          const dir = `${s.root}/${s.dirs[art]}`;
          const parsed = tree
            .filter(p => p.startsWith(dir + '/') && p.endsWith('.wav'))
            .map(p => {
              const n = p.slice(dir.length + 1, -4);
              const m = /_([A-G]#?\d)_v(\d)(?:_(?:rr|RR)?(\d+))?$/.exec(n);
              if (!m) throw new Error(`${dir}: ${n}`);
              return { n, path: p, k: key(m[1], 72), v: Number(m[2]), rr: Number(m[3] ?? 1) };
            });
          const prefix = `${s.name}-${art}-`;
          const dyns = [...new Set(parsed.map(p => p.v))].sort();
          const sp = spans(parsed.map(p => p.k), s.keys[0], s.keys[1]).filter(r => r.lo <= s.keys[1] && r.hi >= s.keys[0]);
          [dyns[0], dyns[dyns.length - 1]].forEach((d, i) => {
            if (i === 1 && dyns.length === 1) return;
            const vel = dyns.length === 1 ? '' : i === 0 ? ' lovel=1 hivel=79' : ' lovel=80 hivel=127';
            o += `<group>${vel} volume=${s.volume}\n`;
            for (const r of sp) {
              const lo = Math.max(r.lo, s.keys[0]);
              const hi = Math.min(r.hi, s.keys[1]);
              let takes = parsed.filter(p => p.k === r.root && p.v === d);
              if (!takes.length) takes = parsed.filter(p => p.k === r.root);
              takes.sort((a, b) => a.rr - b.rr);
              takes.forEach((t, j) => {
                const rr = takes.length > 1 ? ` seq_length=${takes.length} seq_position=${j + 1}` : '';
                // only the recordings a region plays go into the kit
                if (!files.some(f => f.path === t.path)) files.push({ file: `${prefix}${t.n}.wav`, path: t.path });
                o += `<region> sample=${prefix}${t.n}.wav lokey=${lo} hikey=${hi} pitch_keycenter=${r.root}${rr}\n`;
              });
            }
          });
        }
      }
      return { files, sfz: { strings: o } };
    },
  },
  {
    id: 'harp',
    name: 'Concert Harp',
    description: 'VSCO 2 concert harp for Synkopa Instruments: 23 notes across seven octaves',
    attribution: 'Harp from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VSCO,
    files: () => {
      const names = 'KSHarp_A2_mf KSHarp_A4_mf KSHarp_A6_mf KSHarp_B1_mf KSHarp_B3_mf KSHarp_B5_mf KSHarp_B6_mf KSHarp_C3_mf KSHarp_C5_mf KSHarp_D2_mf KSHarp_D4_mf KSHarp_D6_mf KSHarp_D7_f KSHarp_E1_f KSHarp_E3_mf KSHarp_E5_mf KSHarp_F2_mf KSHarp_F4_mf KSHarp_F6_mf KSHarp_F7_f KSHarp_G1_mp KSHarp_G3_mf KSHarp_G5_mf'.split(' ');
      const parsed = names.map(n => ({ n, k: key(/^KSHarp_([A-G]\d)_/.exec(n)[1]) }));
      const files = names.map(n => ({ file: `${n}.wav`, path: `Strings/Harp/${n}.wav` }));
      let o = header('Concert Harp', 'Harp from VSCO 2 Community Edition by Versilian Studios', VSCO, ['Mapping by Synkopa.']);
      o += '\n<global> loop_mode=one_shot amp_veltrack=85 global_volume=18\n<group>\n';
      for (const r of spans(parsed.map(p => p.k), 21, 105)) {
        o += `<region> sample=${parsed.find(p => p.k === r.root).n}.wav lokey=${r.lo} hikey=${r.hi} pitch_keycenter=${r.root}\n`;
      }
      return { files, sfz: { harp: o } };
    },
  },
  {
    id: 'solo-violin',
    name: 'Solo Violin',
    description: 'VSCO 2 solo violin for Synkopa Instruments: arco with vibrato, tremolo, pizzicato, spiccato',
    attribution: 'Solo violin from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VSCO,
    files: async () => {
      const tree = await vscoTree();
      // the arco and pizzicato files name C4 as middle C, tremolo and spiccato C3 (checked by pitch)
      const arts = [
        ['Arco Vib', 24, 'Arco', 60, 'ampeg_attack=0.02 ampeg_release=0.6 global_volume=6'],
        ['Trem', 25, 'Tremolo', 72, 'ampeg_attack=0.02 ampeg_release=0.6 global_volume=5'],
        ['Pizz', 26, 'Pizzicato', 60, 'ampeg_release=0.4 global_volume=11.5'],
        ['spic', 27, 'Spiccato', 72, 'ampeg_release=0.15 global_volume=13'],
      ];
      const files = [];
      let o = header('Solo Violin', 'Solo violin from VSCO 2 Community Edition by Versilian Studios', VSCO, [
        'Mapping by Synkopa: four articulations on keyswitches C0..D#0 (keys 24..27), two',
        'dynamics split at velocity 80, round robins where they were recorded.',
      ]);
      o += '\n<global> sw_lokey=24 sw_hikey=27 sw_default=24 amp_veltrack=60\n';
      for (const [dir, sw, label, c4, env] of arts) {
        const path = `Strings/Solo Violin/${dir}`;
        const parsed = tree
          .filter(p => p.startsWith(path + '/') && p.endsWith('.wav'))
          .map(p => {
            const n = p.slice(path.length + 1, -4);
            const m = /_([A-G]#?\d)_(p|f|v1|v2)(?:_(?:rr|RR)(\d+))?$/.exec(n);
            if (!m) throw new Error(`${path}: ${n}`);
            return { n, path: p, k: key(m[1], c4), loud: m[2] === 'f' || m[2] === 'v2', rr: Number(m[3] ?? 1) };
          });
        const prefix = `${label.toLowerCase()}-`;
        o += `\n<master> sw_last=${sw} sw_label=${label} ${env}\n`;
        const sp = spans(parsed.map(p => p.k), 55, 103);
        for (const loud of [false, true]) {
          o += `<group> ${loud ? 'lovel=80 hivel=127' : 'lovel=1 hivel=79'}\n`;
          for (const r of sp) {
            let takes = parsed.filter(p => p.k === r.root && p.loud === loud);
            if (!takes.length) takes = parsed.filter(p => p.k === r.root);
            takes.sort((a, b) => a.rr - b.rr);
            takes.forEach((t, j) => {
              if (!files.some(f => f.path === t.path)) files.push({ file: `${prefix}${t.n}.wav`, path: t.path });
              const rr = takes.length > 1 ? ` seq_length=${takes.length} seq_position=${j + 1}` : '';
              o += `<region> sample=${prefix}${t.n}.wav lokey=${r.lo} hikey=${r.hi} pitch_keycenter=${r.root}${rr}\n`;
            });
          }
        }
      }
      return { files, sfz: { 'solo-violin': o } };
    },
  },
  {
    id: 'vibraphone',
    name: 'Vibraphone',
    description: 'VCSL soft-mallet vibraphone for Synkopa Instruments: 11 notes x 2 dynamics',
    attribution: 'Vibraphone from the Versilian Community Sample Library (VCSL) by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VCSL,
    files: () => {
      const dir = 'Idiophones/Struck Idiophones/Vibraphone/Soft Mallets';
      const names = 'Vibes_soft_A2_v1_rr1_Main Vibes_soft_A2_v2_rr1_Main Vibes_soft_A4_v1_rr1_Main Vibes_soft_A4_v2_rr1_Main Vibes_soft_B3_v1_rr1_Main Vibes_soft_B3_v2_rr1_Main Vibes_soft_C3_v1_rr2_Main Vibes_soft_C3_v2_rr1_Main Vibes_soft_C5_v1_rr1_Main Vibes_soft_C5_v2_rr1_Main Vibes_soft_D4_v1_rr1_Main Vibes_soft_D4_v2_rr1_Main Vibes_soft_E3_v1_rr2_Main Vibes_soft_E3_v2_rr1_Main Vibes_soft_E5_v1_rr1_Main Vibes_soft_E5_v2_rr1_Main Vibes_soft_F2_v1_rr1_Main Vibes_soft_F2_v2_rr1_Main Vibes_soft_F4_v1_rr1_Main Vibes_soft_F4_v2_rr1_Main Vibes_soft_G3_v1_rr1_Main Vibes_soft_G3_v2_rr1_Main'.split(' ');
      // VCSL names its notes with C3 = middle C (C4 is key 72 in their names)
      const parsed = names.map(n => {
        const [, note, v] = /^Vibes_soft_([A-G]\d)_v(\d)_/.exec(n);
        return { n, k: key(note, 72), v: Number(v) };
      });
      const files = names.map(n => ({ file: `${n}.wav`, path: `${dir}/${n}.wav` }));
      let o = header('Vibraphone', 'Vibraphone from the Versilian Community Sample Library by Versilian Studios', VCSL, ['Mapping by Synkopa.']);
      o += '\n<global> ampeg_release=1.8 amp_veltrack=60 global_volume=9.5\n';
      const sp = spans(parsed.map(p => p.k), 48, 91);
      for (const [v, vel] of [[1, 'lovel=1 hivel=80'], [2, 'lovel=81 hivel=127']]) {
        o += `\n<group> ${vel}\n`;
        for (const r of sp) o += `<region> sample=${parsed.find(p => p.k === r.root && p.v === v).n}.wav lokey=${r.lo} hikey=${r.hi} pitch_keycenter=${r.root}\n`;
      }
      return { files, sfz: { vibraphone: o } };
    },
  },

  {
    id: 'flute',
    name: 'Flute',
    description: 'VSCO 2 concert flute for Synkopa Instruments: sustain, sustain with vibrato, staccato',
    attribution: 'Flute from VSCO 2 Community Edition by Versilian Studios LLC, released to the public domain under CC0-1.0.',
    source: VSCO,
    files: async () => {
      const tree = await vscoTree();
      // VSCO names its notes with C3 = middle C
      const parse = re => n => { const m = re.exec(n); return m && { k: key(m[1], 72), v: Number(m[2]), rr: Number(m[3]) }; };
      // keyswitch, label, envelope and level, seconds of each note's start that set its level
      const arts = [
        ['susNV', 24, 'Sustain', /^LDFlute_susNV_([A-G]#?\d)_v(\d)_(\d)$/, 'ampeg_attack=0.015 ampeg_release=0.35 global_volume=5.5', 1.5],
        ['susvib', 25, 'Vibrato', /^LDFlute_susvib_([A-G]#?\d)_v(\d)_(\d)$/, 'ampeg_attack=0.015 ampeg_release=0.35 global_volume=7', 1.5],
        ['stac', 26, 'Staccato', /^LDFlute_stac_([A-G]#?\d)_v(\d)_rr(\d)$/, 'ampeg_release=0.2 global_volume=13', 0.25],
      ].map(([dir, sw, label, re, env, level]) => ({ sw, label, env, level, r: folderRegions({ tree, dir: `Woodwinds/Flute/${dir}`, parse: parse(re), lo: 59, hi: 98, prefix: `${dir}-` }) }));
      const after = async cache => {
        let o = header('Flute', 'Flute from VSCO 2 Community Edition by Versilian Studios', VSCO, [
          'Mapping by Synkopa: three articulations on keyswitches C0..D0 (keys 24..26), round robins',
          'where they were recorded; each note levelled against its neighbours (scripts/keys-kits.mjs',
          'measures the recordings).',
        ]);
        o += '\n<global> sw_lokey=24 sw_hikey=26 sw_default=24 amp_veltrack=55\n';
        for (const a of arts) o += `\n<master> sw_last=${a.sw} sw_label=${a.label} ${a.env}\n` + a.r.text(await evened(cache, a.r.files, { level: a.level }));
        return { flute: o };
      };
      return { files: arts.flatMap(a => a.r.files), after };
    },
  },
  // `glockenspiel` and `marimba` are the Library's one-dynamic kits: these are their own
  vcslKit({
    kit: 'glockenspiel-keys', id: 'glockenspiel', name: 'Glockenspiel (Synkopa Instruments)', title: 'Glockenspiel', what: 'Glockenspiel',
    description: 'VCSL glockenspiel for Synkopa Instruments: 7 notes x 3 dynamics',
    dir: 'Idiophones/Struck Idiophones/Glockenspiel', lo: 77, hi: 108,
    parse: n => { const m = /^glock_(soft|medium|loud)_([A-G]#?\d)_\d+$/.exec(n); return m && { k: key(m[2], GLOCK_C4), v: { soft: 0, medium: 1, loud: 2 }[m[1]] }; },
    global: 'loop_mode=one_shot amp_veltrack=70 global_volume=21', even: { level: 0.4, tune: 5 },
  }),
  vcslKit({
    kit: 'tubular-bells', id: 'tubular-bells', name: 'Tubular Bells', title: 'Tubular Bells', what: 'Tubular Bells',
    description: 'VCSL tubular bells for Synkopa Instruments: 11 notes x 2 dynamics',
    dir: 'Idiophones/Struck Idiophones/Tubular Bells 2', lo: 55, hi: 82,
    parse: n => { const m = /^TB_hit_([A-G]#?\d)_v(\d)_\d$/.exec(n); return m && { k: key(m[1], TB_C4), v: Number(m[2]) }; },
    // a struck tube rings for half a minute: a released key damps it like the pedal
    global: 'ampeg_release=1.6 amp_veltrack=70 global_volume=5.5', even: { level: 0.5 },
  }),
  vcslKit({
    kit: 'kalimba', id: 'kalimba', name: 'Kalimba', title: 'Kalimba', what: 'Kalimba (Tanzania)',
    description: 'VCSL Tanzanian kalimba for Synkopa Instruments: its 27 tines',
    dir: 'Idiophones/Plucked Idiophones/Kalimba, Tanzania', lo: 43, hi: 100,
    // two notes (D#4, F4) are on two tines each: the first of each plays
    parse: n => { const m = /^MBira3_pluck_Main_([A-G]#?\d)_k(\d+)(alt)?_/.exec(n); return m && !['20', '21'].includes(m[2]) && { k: key(m[1], KAL_C4) }; },
    global: 'loop_mode=one_shot amp_veltrack=80 global_volume=5.5', even: { level: 0.3, tune: 5 },
    notes: ['The instrument is tuned by ear: every tine is brought onto its key.'],
  }),
  vcslKit({
    kit: 'marimba-keys', id: 'marimba', name: 'Marimba (Synkopa Instruments)', title: 'Marimba', what: 'Marimba',
    description: 'VCSL marimba for Synkopa Instruments: 10 notes x 3 dynamics',
    dir: 'Idiophones/Struck Idiophones/Marimba', lo: 36, hi: 96,
    parse: n => { const m = /^Marimba_hit_Outrigger_([A-G]#?\d)_(soft|med|loud)_\d+$/.exec(n); return m && { k: key(m[1], MAR_C4), v: { soft: 0, med: 1, loud: 2 }[m[2]] }; },
    global: 'loop_mode=one_shot amp_veltrack=70 global_volume=21', even: { level: 0.3, tune: 5 },
  }),
  vcslKit({
    kit: 'fm-piano', id: 'fm-piano', name: 'FM Electric Piano', title: 'FM Electric Piano', what: 'TX81Z FM Piano',
    description: 'Yamaha TX81Z FM electric piano for Synkopa Instruments: 19 notes x 3 dynamics',
    dir: 'Electrophones/TX81Z/FM Piano', lo: 24, hi: 108,
    parse: n => { const m = /^FMPiano_([A-G]#?\d)_vl(\d)$/.exec(n); return m && { k: key(m[1], FM_C4), v: Number(m[2]) }; },
    global: 'ampeg_release=0.3 amp_veltrack=65 global_volume=11.5',
  }),
  electricBass,
  cello,
  clarinet,
  celesta,
  bgGuitar({
    id: 'hollow-body-guitar', name: 'Hollow Body Guitar', folder: 'green', gain: 12.5,
    description: 'Karoryfer Black And Green Guitars, the green Gretsch Anniversary: every semitone, 3 dynamics x 4 round robins, staccato, release noises',
    attribution: 'Gretsch Anniversary from Black And Green Guitars by Karoryfer Samples (recorded by Brian Wood), released to the public domain under CC0-1.0. Source: https://github.com/sfzinstruments/karoryfer.black-and-green-guitars',
  }),
  bgGuitar({
    id: 'jazz-guitar', name: 'Jazz Club Guitar', folder: 'black', gain: 7,
    description: 'Karoryfer Black And Green Guitars, the black Hofner Club: every semitone, 3 dynamics x 4 round robins, staccato, release noises',
    attribution: 'Hofner Club from Black And Green Guitars by Karoryfer Samples (recorded by Brian Wood), released to the public domain under CC0-1.0. Source: https://github.com/sfzinstruments/karoryfer.black-and-green-guitars',
  }),
];

// ------------------------------------------------------------------ download and record

const sha = b => createHash('sha256').update(b).digest('hex');
async function fetchCached(url, dst) {
  try {
    await stat(dst);
    return await readFile(dst);
  } catch { /* not cached */ }
  for (let attempt = 1; ; attempt++) {
    try {
      const res = await fetch(url);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const buf = Buffer.from(await res.arrayBuffer());
      await writeFile(dst + '.part', buf);
      await rename(dst + '.part', dst);
      return buf;
    } catch (e) {
      if (attempt === 4) throw new Error(`${url}: ${e.message}`);
      await new Promise(r => setTimeout(r, 2000 * attempt));
    }
  }
}

const only = process.argv.slice(2);
const manifestPath = join(root, 'assets-manifest.json');
const manifest = JSON.parse(await readFile(manifestPath, 'utf8'));
for (const kit of KITS.filter(k => !only.length || only.includes(k.id))) {
  const { files, sfz: written = {}, after } = await kit.files();
  let sfz = written;
  const cache = join(root, 'target', 'keys-kits', kit.id);
  await mkdir(cache, { recursive: true });
  const samples = [];
  const queue = [...files];
  await Promise.all(Array.from({ length: 6 }, async () => {
    for (let f; (f = queue.shift()); ) {
      const url = kit.source.release
        ? `https://github.com/${kit.source.repo}/releases/download/${kit.source.release}/${encodeURIComponent(f.file)}`
        : raw(kit.source.repo, kit.source.commit, f.path);
      const buf = await fetchCached(url, join(cache, f.file));
      samples.push({ file: f.file, url, sha256: sha(buf), bytes: buf.length });
    }
  }));
  samples.sort((a, b) => files.findIndex(f => f.file === a.file) - files.findIndex(f => f.file === b.file));
  if (after) sfz = await after(cache);
  if (ATTACK_FROM.has(kit.id)) for (const id of Object.keys(sfz)) sfz[id] = await fromAttack(sfz[id], cache, ATTACK_FROM.get(kit.id));
  const entry = {
    id: kit.id,
    name: kit.name,
    description: kit.description,
    attribution: kit.attribution,
    source: {
      repo: `https://github.com/${kit.source.repo}`,
      ...(kit.source.release ? { release: kit.source.release } : { commit: kit.source.commit }),
      license: kit.source.license,
      license_url: kit.source.license_url,
      author: kit.source.author,
    },
    samples,
  };
  const i = manifest.instruments.findIndex(k => k.id === kit.id);
  if (i >= 0) manifest.instruments[i] = entry;
  else manifest.instruments.push(entry);
  for (const [id, text] of Object.entries(sfz)) await writeFile(join(instDir, `${id}.sfz`), text);
  const mb = samples.reduce((s, x) => s + x.bytes, 0) / 1e6;
  console.log(`${kit.id}: ${samples.length} files, ${mb.toFixed(1)} MB${Object.keys(sfz).length ? `, wrote ${Object.keys(sfz).join(', ')}.sfz` : ''}`);
}
await writeFile(manifestPath, JSON.stringify(manifest, null, 2) + '\n');
