import { describe, expect, it } from 'vitest';
import type { LibFile } from '../api/types';
import { FACTORY_LISTED_FILES } from './factory';
import { flatten, groupFiles, groupKeys, groupOpen, GHEAD_H, matches, OPEN_UP_TO, ROW_H, searchTerms, stepIndex, windowRange, type LibGroup } from './libraryView';
import { libFileGlyph, libGlyph, libGroupGlyph } from '../ui/menuIcons';
import { INST_ICONS } from '../ui/instIcons';

const f = (name: string, group = ''): LibFile => ({ name, path: `/lib/${group}/${name}`, group });
const std: LibFile[] = FACTORY_LISTED_FILES.map(x => ({ name: x.name, path: x.file, group: x.group, root: x.root, pitched: x.pitched }));

describe('library search', () => {
  it('splits a query into lower-case words without accents', () => {
    expect(searchTerms('  808   Kick ')).toEqual(['808', 'kick']);
    expect(searchTerms('Pętla')).toEqual(['petla']);
    expect(searchTerms('   ')).toEqual([]);
  });
  it('needs every word, in the name or the group', () => {
    const kick = f('808 Kick Long', 'Kicks');
    expect(matches(kick, searchTerms('kick 808'))).toBe(true);
    expect(matches(kick, searchTerms('kicks long'))).toBe(true);
    expect(matches(kick, searchTerms('kick snare'))).toBe(false);
    expect(matches(kick, [])).toBe(true);
  });
  it('finds a group by the name it is shown under', () => {
    const snare = f('Rope Snare', 'Snares');
    expect(matches(snare, searchTerms('werble'), () => 'Werble')).toBe(true);
    expect(matches(snare, searchTerms('werble'))).toBe(false);
  });
  it('finds the orchestra hits and the 808 basses in the standard library', () => {
    const hits = groupFiles(std, searchTerms('orchestra hit'));
    expect(hits.map(g => g.name)).toEqual(['Orchestra']);
    expect(hits[0].files.map(x => x.name)).toEqual(['Orchestra Hit', 'Orchestra Hit Minor', 'Orchestra Hit Major', 'Orchestra Hit Impact C']);
    expect(groupFiles(std, searchTerms('brass stab'))[0].files.map(x => x.name)).toEqual([
      'Brass Stab', 'Fanfare Brass Stab C', 'Tension Brass Stab C',
    ]);
    expect(groupFiles(std, searchTerms('808 bass'))[0].files.map(f => f.name)).toEqual(['808 Bass', '808 Bass Short']);
    expect(groupFiles(std, searchTerms('808 zay')).map(g => g.name)).toEqual(['808']);
    expect(groupFiles(std, searchTerms('zzz'))).toEqual([]);
  });
});

describe('library groups', () => {
  it('keeps the order of the list and counts every file', () => {
    const groups = groupFiles(std);
    expect(groups.map(g => g.name)).toEqual(['Kicks', 'Snares', 'Claps', 'Hats', 'Cymbals', 'Toms', 'Percussion', '808', 'Tonal', 'Orchestra', 'FX', 'Perc Loops', 'Loops']);
    expect(groups.reduce((n, g) => n + g.total, 0)).toBe(std.length);
  });
  it('keeps every file of a huge folder: the list is virtualized, not cut', () => {
    const many = Array.from({ length: 5000 }, (_, i) => f(`hit ${i}`, 'One shots'));
    const [g] = groupFiles(many);
    expect(g.files.length).toBe(5000);
    expect(g.total).toBe(5000);
    const spread = groupFiles(Array.from({ length: 5000 }, (_, i) => f(`hit ${i}`, `Folder ${i % 10}`)));
    expect(spread.reduce((n, x) => n + x.files.length, 0)).toBe(5000);
    expect(groupFiles(many, searchTerms('hit 4999'))[0].files.map(x => x.name)).toEqual(['hit 4999']);
  });
  it('starts a short list open and a long one closed; a search opens what it found', () => {
    expect(groupOpen(undefined, false, OPEN_UP_TO)).toBe(true);
    expect(groupOpen(undefined, false, std.length)).toBe(false);
    expect(groupOpen(true, false, std.length)).toBe(true);
    expect(groupOpen(false, false, 3)).toBe(false);
    expect(groupOpen(undefined, true, std.length)).toBe(true);
    expect(groupOpen(false, true, std.length)).toBe(false);
  });
  it('steps through rows and stops at the ends', () => {
    expect(stepIndex(3, -1, 1)).toBe(0);
    expect(stepIndex(3, -1, -1)).toBe(2);
    expect(stepIndex(3, 0, 1)).toBe(1);
    expect(stepIndex(3, 2, 1)).toBe(2);
    expect(stepIndex(3, 0, -1)).toBe(0);
    expect(stepIndex(0, -1, 1)).toBe(-1);
  });
});

describe('the drawn row model (virtualized list)', () => {
  const g = (name: string, n: number): LibGroup => ({ name, files: Array.from({ length: n }, (_, i) => f(`${name} ${i}`, name)), total: n });
  // Kicks open, Snares closed, Hats open (empty): headers 26px, files 22px
  const rows = () => flatten([g('Kicks', 3), g('Snares', 2), g('Hats', 0)], name => name !== 'Snares');
  it('lays out headers and the open groups\' files at fixed offsets', () => {
    const r = rows();
    expect(r.map(x => x.kind)).toEqual(['ghead', 'frow', 'frow', 'frow', 'ghead', 'ghead']);
    expect(r.map(x => x.y)).toEqual([0, GHEAD_H, GHEAD_H + ROW_H, GHEAD_H + 2 * ROW_H, GHEAD_H + 3 * ROW_H, GHEAD_H + 3 * ROW_H + GHEAD_H]);
    // the block is as tall as its last row, whatever is drawn on screen
    expect(r[r.length - 1].y + GHEAD_H).toBe(GHEAD_H + 3 * ROW_H + 2 * GHEAD_H);
  });
  it('marks grouped rows as indented and keeps the open state', () => {
    const r = rows();
    expect(r.filter(x => x.kind === 'frow').every(x => x.depth === 1)).toBe(true);
    const heads = r.filter(x => x.kind === 'ghead');
    expect(heads.map(x => x.g!.name)).toEqual(['Kicks', 'Snares', 'Hats']);
    expect(heads.map(x => x.open)).toEqual([true, false, true]);
    expect(r.find(x => x.kind === 'frow')!.f!.name).toBe('Kicks 0');
  });
  it('draws the rows the viewport shows (overscan included) and nothing past the end', () => {
    const r = rows();
    // no overscan: a viewport over the Kicks files, then one spanning into the next header
    expect(windowRange(r, 30, 80, 0)).toEqual([1, 3]);
    expect(windowRange(r, 60, 100, 0)).toEqual([2, 4]);
    // past the end → an empty run
    expect(windowRange(r, 500, 600, 0)).toEqual([0, -1]);
    // the whole list below the viewport → an empty run
    expect(windowRange(r, -500, -400, 0)).toEqual([0, -1]);
    // the default overscan reaches beyond the viewport on both sides
    const tall = flatten([g('Long', 200)], () => true);
    const [i0, i1] = windowRange(tall, 3000, 3100);
    expect(tall[i0].kind).toBe('frow');
    expect(i1 - i0 + 1).toBeGreaterThan(Math.ceil(100 / ROW_H));
  });
  it('an empty group draws just its header', () => {
    const r = flatten([g('Empty', 0)], () => true);
    expect(r).toHaveLength(1);
    expect(r[0].kind).toBe('ghead');
  });
  it('an unnamed group draws its files flat, without a header, always open', () => {
    const r = flatten([{ name: '', files: [f('take 1'), f('take 2')], total: 2 }], () => false);
    expect(r.map(x => x.kind)).toEqual(['frow', 'frow']);
    expect(r[0].depth).toBe(0);
    expect(r[0].y).toBe(0);
  });
});

describe('a folder drawn as a tree', () => {
  const g = (name: string, n: number): LibGroup => ({ name, files: Array.from({ length: n }, (_, i) => f(`${name} ${i}`, name)), total: n });
  // the order the engine walks a folder: its own files, then its sub-folders in name order
  const groups = [g('', 1), g('Drums\\Kicks', 2), g('Drums\\Snares\\Rim', 1), g('Drums\\Snares', 3), g('Loops/Top', 1)];
  const label = (it: { kind: string; depth: number; g?: { name: string }; f?: { name: string } }) => '  '.repeat(it.depth) + (it.kind === 'ghead' ? it.g!.name + '/' : it.f!.name);
  it('draws a header per folder level, sub-folders before the folder files, loose files last', () => {
    expect(flatten(groups, () => true).map(label)).toEqual([
      'Drums/',
      '  Kicks/',
      '    Drums\\Kicks 0',
      '    Drums\\Kicks 1',
      '  Snares/',
      '    Rim/',
      '      Drums\\Snares\\Rim 0',
      '    Drums\\Snares 0',
      '    Drums\\Snares 1',
      '    Drums\\Snares 2',
      'Loops/',
      '  Top/',
      '    Loops/Top 0',
      ' 0',
    ]);
  });
  it('counts every file below a folder and keys it by its whole path', () => {
    const heads = flatten(groups, () => true).filter(x => x.kind === 'ghead').map(x => [x.g!.key, x.g!.total]);
    expect(heads).toEqual([['Drums', 6], ['Drums\\Kicks', 2], ['Drums\\Snares', 4], ['Drums\\Snares\\Rim', 1], ['Loops', 1], ['Loops\\Top', 1]]);
  });
  it('a closed folder hides everything below it; rows stay packed', () => {
    const r = flatten(groups, key => key !== 'Drums');
    expect(r.map(label)).toEqual(['Drums/', 'Loops/', '  Top/', '    Loops/Top 0', ' 0']);
    expect(r.map(x => x.y)).toEqual([0, GHEAD_H, 2 * GHEAD_H, 3 * GHEAD_H, 3 * GHEAD_H + ROW_H]);
  });
  it('names a group and every folder above it', () => {
    expect(groupKeys('A\\B/C')).toEqual(['A', 'A\\B', 'A\\B\\C']);
    expect(groupKeys('')).toEqual([]);
  });
});

describe('library icons', () => {
  it('has a mark for every standard-library group', () => {
    for (const g of new Set(FACTORY_LISTED_FILES.map(x => x.group))) expect(libGlyph(g), g).not.toBe(INST_ICONS.sample);
  });
  it('reads the mark of a user file from its name, then from its folder', () => {
    expect(libFileGlyph(f('Trap Kick 03.wav', 'My pack'))).toBe(libGlyph('Kicks'));
    expect(libFileGlyph(f('808 Kick.wav', 'My pack'))).toBe(libGlyph('Kicks'));
    expect(libFileGlyph(f('808 long.wav', 'My pack'))).toBe(INST_ICONS.bass);
    expect(libFileGlyph(f('take 3.wav', 'Snares'))).toBe(libGlyph('Snares'));
    expect(libFileGlyph(f('take 3.wav', 'misc'))).toBe(INST_ICONS.sample);
    expect(libGroupGlyph('Hi-Hats')).toBe(libGlyph('Hats'));
  });
  it('lists which standard-library files play a note', () => {
    const pitched = std.filter(x => x.pitched).map(x => x.group);
    expect(new Set(pitched)).toEqual(new Set(['808', 'Tonal', 'Orchestra']));
    expect(std.find(x => x.name === 'Gong')?.pitched).toBe(false);
    expect(std.find(x => x.name === 'Orchestra Hit')?.pitched).toBe(true);
  });
});
