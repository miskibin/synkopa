// What the browser's Library tab shows of a list of files: its groups, the files a search
// keeps, and the flat row model the list is drawn from. The list is virtualized: every row
// has a place in the model (so scrolling and the keyboard walk work over any folder size),
// but only the rows on screen are built.
import type { LibFile } from '../api/types';

/** Groups of this many files or fewer start open; a longer list starts as closed group rows. */
export const OPEN_UP_TO = 40;
/** Row heights the list is laid out with (styles.css: `.fitem`, `.grow`). */
export const ROW_H = 22;
export const GHEAD_H = 26;
/** How far each folder level of the tree is indented, px. */
export const TREE_INDENT = 14;
/** Extra rows drawn above and below the viewport so fast scrolling never shows a gap. */
export const OVERSCAN = 12;

export interface LibGroup { name: string; files: LibFile[]; /** every file of the group (the badge) */ total: number }

const fold = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
/** The words of a search (lower case, accents dropped); empty = no search. */
export const searchTerms = (q: string): string[] => fold(q).split(/\s+/).filter(Boolean);

/**
 * Does the file match every word? A word matches the file's name, its group as stored or its
 * group as shown (`shown`, the translated name), so "werble" and "snares" both find snares.
 */
export function matches(f: LibFile, terms: string[], shown: (group: string) => string = g => g): boolean {
  if (!terms.length) return true;
  const hay = fold(`${f.name} ${f.group} ${shown(f.group)}`);
  return terms.every(w => hay.includes(w));
}

/** The files a search keeps, grouped in the order the list gives them; every file is kept. */
export function groupFiles(files: readonly LibFile[], terms: string[] = [], shown?: (group: string) => string): LibGroup[] {
  const m = new Map<string, LibFile[]>();
  for (const f of files) {
    if (!matches(f, terms, shown)) continue;
    const g = m.get(f.group);
    if (g) g.push(f); else m.set(f.group, [f]);
  }
  return [...m.entries()].map(([name, files]) => ({ name, files, total: files.length }));
}

/** Is a group open? The user's choice (made in this view: browsing or this search), else open in a search and by the list's size otherwise. */
export const groupOpen = (choice: boolean | undefined, searching: boolean, listSize: number): boolean =>
  choice ?? (searching || listSize <= OPEN_UP_TO);

/** A folder of the drawn tree: its own name (`name`), its whole path in the list (`key`, the
 *  group a file of it carries) and how many files it holds, sub-folders included. */
export interface TreeGroup { name: string; key: string; total: number }

/** One row of a drawn list: a folder header or a file, at its offset in the list's block. */
export interface FlatItem {
  kind: 'ghead' | 'frow';
  y: number;
  g?: TreeGroup;
  open?: boolean;
  f?: LibFile;
  /** how deep the row sits in the tree (0 = directly in the list; indent) */
  depth: number;
}

/** A group's path split into its folders (a user folder's files are grouped by `Sub\Folder`). */
export const groupPath = (group: string): string[] => group.split(/[\\/]/).filter(Boolean);
/** A group and every folder above it, as tree keys: `A\B\C` → `A`, `A\B`, `A\B\C`. */
export function groupKeys(group: string): string[] {
  const parts = groupPath(group);
  return parts.map((_, i) => parts.slice(0, i + 1).join('\\'));
}

interface Node { g: TreeGroup; kids: Map<string, Node>; files: LibFile[] }

/**
 * The rows of a whole list in draw order with each row's offset. Groups are folder paths
 * (`Drums\Kicks`), drawn as a tree as FL Studio's browser does: a header per folder level,
 * then, when it is open, its sub-folders and after them its own files. Files of an unnamed
 * group sit directly in the list after the folders, always shown. `open` gets a folder's key.
 * The block is as tall as the last row, whatever is drawn on screen.
 */
export function flatten(groups: readonly LibGroup[], open: (key: string) => boolean): FlatItem[] {
  const root: Node = { g: { name: '', key: '', total: 0 }, kids: new Map(), files: [] };
  for (const grp of groups) {
    let n = root;
    for (const part of groupPath(grp.name)) {
      let k = n.kids.get(part);
      if (!k) n.kids.set(part, k = { g: { name: part, key: n.g.key ? n.g.key + '\\' + part : part, total: 0 }, kids: new Map(), files: [] });
      k.g.total += grp.files.length;
      n = k;
    }
    for (const f of grp.files) n.files.push(f);
  }
  const out: FlatItem[] = [];
  let y = 0;
  const emit = (n: Node, depth: number) => {
    for (const k of n.kids.values()) {
      const isOpen = open(k.g.key);
      out.push({ kind: 'ghead', y, g: k.g, open: isOpen, depth });
      y += GHEAD_H;
      if (isOpen) emit(k, depth + 1);
    }
    for (const f of n.files) {
      out.push({ kind: 'frow', y, f, depth });
      y += ROW_H;
    }
  };
  emit(root, 0);
  return out;
}

/**
 * The run of rows `i0..i1` (inclusive) intersecting the viewport `[top, bottom)` of the
 * scroll container, with `overscan` rows of margin on both sides. Empty list → `[0, -1]`.
 */
export function windowRange(items: readonly FlatItem[], top: number, bottom: number, overscan = OVERSCAN): [number, number] {
  const from = top - overscan * ROW_H, to = bottom + overscan * ROW_H;
  const rowH = (it: FlatItem) => (it.kind === 'ghead' ? GHEAD_H : ROW_H);
  let i0 = 0;
  while (i0 < items.length && items[i0].y + rowH(items[i0]) <= from) i0++;
  if (i0 >= items.length || items[i0].y >= to) return [0, -1];
  let i1 = i0;
  while (i1 + 1 < items.length && items[i1 + 1].y < to) i1++;
  return [i0, i1];
}

/** The row `step` after (+1) or before (−1) the current one, staying on the ends; no current = the first (or last going up). */
export function stepIndex(count: number, current: number, step: 1 | -1): number {
  if (count <= 0) return -1;
  if (current < 0) return step > 0 ? 0 : count - 1;
  return Math.min(count - 1, Math.max(0, current + step));
}
