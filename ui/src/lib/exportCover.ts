// The MP3 cover image the export dialog last used, per song: a cover belongs to one song, so it
// must never ride silently onto another song's export. A song is its `projectId()`: a saved one
// keeps its cover by file path across restarts (newest first, at most MAX); an unsaved one keeps
// it for this session under its own identity, so a new unsaved song starts without one. A save
// (Save, Save As, a new version) carries the cover to the new file.
const KEY = 'wave.export.cover';
const MAX = 50;

type Entry = [project: string, cover: string];
const unsaved = new Map<string, string>();
const isUnsaved = (id: string) => id.startsWith('unsaved:');

function load(): Entry[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((e): e is Entry => Array.isArray(e) && typeof e[0] === 'string' && typeof e[1] === 'string') : [];
  } catch { return []; }
}

/** The cover last used when exporting the song `id` (a file path or `unsaved:N`), or ''. */
export function coverFor(id: string): string {
  if (isUnsaved(id)) return unsaved.get(id) ?? '';
  return load().find(e => e[0] === id)?.[1] ?? '';
}

/** Keeps `cover` ('' = none) as the song's cover. */
export function rememberCover(id: string, cover: string) {
  if (isUnsaved(id)) { if (cover) unsaved.set(id, cover); else unsaved.delete(id); return; }
  const rest = load().filter(e => e[0] !== id);
  const next = cover ? [[id, cover] as Entry, ...rest].slice(0, MAX) : rest;
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* private window */ }
}

/** The song `from` was saved to the file `to`: its cover goes with it (the old file keeps its own). */
export function coverSavedTo(from: string, to: string) {
  if (from === to) return;
  const c = coverFor(from);
  if (c) rememberCover(to, c);
}

/** Tests: forget the session's unsaved picks. */
export function resetUnsavedCover() { unsaved.clear(); }
