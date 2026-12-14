// Structural equality of project JSON, used where the engine compares `Project` structs
// (engine.rs apply: an unchanged batch is not an edit — no undo step, no revision, no
// state event; the mock needs the same call). Object key order does not matter, array
// order does, numbers compare exactly (both sides hold TS numbers here).

const isObj = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === 'object';

/** Deep equality of plain JSON data (an equal subtree is skipped without touching the draft). */
export function projectEq(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (!isObj(a) || !isObj(b)) return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!projectEq(a[i], b[i])) return false;
    return true;
  }
  if (Array.isArray(b)) return false;
  // Optional fields set to undefined are absent on the wire.
  let na = 0, nb = 0;
  for (const k in a) { if (a[k] === undefined) continue; na++; if (!projectEq(a[k], b[k])) return false; }
  for (const k in b) if (b[k] !== undefined) nb++;
  return na === nb;
}
