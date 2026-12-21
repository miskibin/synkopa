// The browser demo keeps the visitor's last project in this browser (api/webBackend.ts): a
// reload or a later visit opens it again instead of the demo song. Each engine on the server
// lives only as long as its page, so without this every reload lost the work.
import { be } from '../api/backend';
import { createDetachedRoot, watch } from '../lib/reactive';
import { acceptReply } from './edit';
import { afterProjectLoad } from './actions';
import { S } from './store';

/** A copy waits this long after the last edit, so a run of edits writes it once. */
export const KEEP_AFTER_MS = 2500;

/** At startup, before the first render: the kept project, if this browser has one. True when it opened. */
export async function restoreKept(): Promise<boolean> {
  if (!be().browserRestore) return false;
  try {
    const r = await be().browserRestore!();
    if (!r || r.cancelled) return false;
    acceptReply(r.state);
    afterProjectLoad();
    return true;
  } catch (e) {
    console.warn('[wave] the project kept in this browser did not open:', e);
    return false;
  }
}

/** From now on, every change to the project (an edit, undo, a project opened or made new)
 *  is kept: after a quiet moment, and at once when the page is hidden (a closed tab, a
 *  phone that locks), which is the last chance a mobile browser gives. */
export function keepChanges(delay = KEEP_AFTER_MS): () => void {
  if (!be().browserKeep) return () => {};
  let timer: ReturnType<typeof setTimeout> | null = null;
  let running = false, again = false;
  const run = async () => {
    timer = null;
    if (running) { again = true; return; }
    running = true;
    try { await be().browserKeep!(); } catch (e) { console.warn('[wave] keeping the project in this browser:', e); }
    finally { running = false; if (again) { again = false; void run(); } }
  };
  const later = () => { if (timer) clearTimeout(timer); timer = setTimeout(() => void run(), delay); };
  const now = () => { if (timer) { clearTimeout(timer); void run(); } };
  const hidden = () => { if (document.visibilityState === 'hidden') now(); };
  document.addEventListener('visibilitychange', hidden);
  addEventListener('pagehide', now);
  const dispose = createDetachedRoot(d => { watch([() => S.revision, () => S.path], later, { defer: true }); return d; });
  return () => {
    dispose();
    if (timer) clearTimeout(timer);
    document.removeEventListener('visibilitychange', hidden);
    removeEventListener('pagehide', now);
  };
}
