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
    for (let i = 0; i < a.length; i++) {
      const ai = a[i], bi = b[i];
      if (ai !== bi && (!isObj(ai) || !isObj(bi) || !projectEq(ai, bi))) return false;
    }
    return true;
  }
  if (Array.isArray(b)) return false;
  // Fast path: JSON objects without undefined values and matching key counts need one key pass.
  const ka = Object.keys(a), kb = Object.keys(b);
  if (ka.length === kb.length) {
    let undef = false;
    for (let i = 0; i < ka.length; i++) {
      const k = ka[i], av = a[k];
      if (av === undefined) { undef = true; break; }
      const bv = b[k];
      if (bv === undefined) return false;
      if (av !== bv && (!isObj(av) || !isObj(bv) || !projectEq(av, bv))) return false;
    }
    if (!undef) return true;
  }
  // Optional fields set to undefined are absent on the wire.
  let na = 0, nb = 0;
  for (let i = 0; i < ka.length; i++) {
    const k = ka[i], av = a[k];
    if (av === undefined) continue;
    na++;
    const bv = b[k];
    if (av !== bv && (!isObj(av) || !isObj(bv) || !projectEq(av, bv))) return false;
  }
  for (let i = 0; i < kb.length; i++) if (b[kb[i]] !== undefined) nb++;
  return na === nb;
}
