// The MP3 cover image the export dialog last used, per project: a cover belongs to one song, so
// it must never ride silently onto another song's export. Saved projects keep theirs by file path
// (newest first, at most MAX); an unsaved project keeps its pick for this session only.
const KEY = 'wave.export.cover';
const MAX = 50;

type Entry = [project: string, cover: string];
let unsaved = '';

function load(): Entry[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((e): e is Entry => Array.isArray(e) && typeof e[0] === 'string' && typeof e[1] === 'string') : [];
  } catch { return []; }
}

/** The cover last used when exporting the project at `path` (`null` = unsaved), or ''. */
export function coverFor(path: string | null): string {
  if (!path) return unsaved;
  return load().find(e => e[0] === path)?.[1] ?? '';
}

/** Keeps `cover` ('' = none) as the project's cover. */
export function rememberCover(path: string | null, cover: string) {
  if (!path) { unsaved = cover; return; }
  const rest = load().filter(e => e[0] !== path);
  const next = cover ? [[path, cover] as Entry, ...rest].slice(0, MAX) : rest;
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* private window */ }
}

/** Tests: forget the session's unsaved pick. */
export function resetUnsavedCover() { unsaved = ''; }
