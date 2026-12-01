// What the library's files are (loop or one-shot, tempo, key, fingerprint), as the engine's
// background analysis reports them. The browser asks for the files of every list it loads;
// answers arrive at once from the cache or later in `library-analysis` batches. Kept in a map
// read through one version signal, so a batch of a hundred answers is one update, not a
// hundred.
import { createSignal } from '../lib/reactive';
import { be } from '../api/backend';
import type { SampleAnalyzed, SampleInfo } from '../api/types';

const infos = new Map<string, SampleInfo | null>();
const [version, bump] = createSignal(0, { equals: false });
const [pending, setPending] = createSignal(0);
let listening: Promise<void> | null = null;

function take(items: SampleAnalyzed[]) {
  for (const it of items) infos.set(it.path, it.info ?? null);
  if (items.length) bump(0);
}

/** The analysis of a file: its info, `null` when it could not be analysed, `undefined` while it waits. Reactive. */
export function sampleInfo(path: string): SampleInfo | null | undefined {
  version();
  return infos.get(path);
}
/** Files still queued for analysis (0 when everything asked for has an answer). Reactive. */
export const analysisPending = pending;
/** Bumped whenever answers arrive (to recompute lists that filter on them). */
export const analysisVersion = version;

/** Asks for the files' analysis (the ones already answered are skipped). */
export async function requestInfo(paths: string[]): Promise<void> {
  const want = paths.filter(p => !infos.has(p));
  if (!want.length) return;
  listening ??= be().on('library-analysis', b => { take(b.items); setPending(b.pending); }).then(() => {});
  await listening;
  try {
    const now = await be().libraryAnalyze(want);
    take(now);
    // the rest is queued: until the first batch says otherwise, they are what is pending
    const answered = new Set(now.map(x => x.path));
    const queued = want.filter(p => !answered.has(p)).length;
    if (queued) setPending(Math.max(pending(), queued));
  } catch { /* a failed request leaves the files unanswered; the next one asks again */ }
}

/** For tests: forget everything. */
export function resetSampleInfo() { infos.clear(); setPending(0); bump(0); }
