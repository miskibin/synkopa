// Typo-tolerant word matching for search boxes (the effect picker): "kompresr" still finds the
// Compressor. Exact matches always rank first; a typo is a fallback, never a reason to reorder them.

/** Lower case without diacritics ("Ł" → "l"), so "pogłos" and "poglos" are the same word. */
export function fold(s: string): string {
  return s.toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/ł/g, 'l');
}

/** Edits a typed word of `n` letters may hold: none up to 3 letters (too many short words are one edit apart), one up to 5, two from 6. */
export const typoBudget = (n: number) => (n <= 3 ? 0 : n <= 5 ? 1 : 2);

/**
 * Optimal string alignment distance (Damerau–Levenshtein with adjacent swaps) between `a` and `b`,
 * or `max + 1` as soon as it must exceed `max` (cheap for a search over a few hundred names).
 */
export function editDistance(a: string, b: string, max: number): number {
  if (Math.abs(a.length - b.length) > max) return max + 1;
  let prev2: number[] = [], prev = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const cur = [i];
    let low = i;
    for (let j = 1; j <= b.length; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      let v = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + cost);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) v = Math.min(v, prev2[j - 2] + 1);
      cur.push(v);
      if (v < low) low = v;
    }
    if (low > max) return max + 1;
    prev2 = prev; prev = cur;
  }
  return prev[b.length];
}

/**
 * Whether typed word `w` (folded) is a typo of a word of `text` (folded): within its budget of the
 * whole word, or of a start of the word (still typing: "komrp" of "kompresor"). A start may be
 * shorter or longer than `w` by up to the budget, so an extra or a missing letter in a half-typed
 * word ("coomp" of "compressor") still counts.
 */
export function typoOf(w: string, text: string): boolean {
  const max = typoBudget(w.length);
  if (!max) return false;
  for (const t of text.split(/[^a-z0-9]+/)) {
    if (!t) continue;
    if (editDistance(w, t, max) <= max) return true;
    for (let n = Math.max(1, w.length - max); n <= Math.min(t.length - 1, w.length + max); n++) {
      if (editDistance(w, t.slice(0, n), max) <= max) return true;
    }
  }
  return false;
}
