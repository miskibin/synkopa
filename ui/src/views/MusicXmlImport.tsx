// "Import MusicXML": a score's parts, each on a piano. The score's musical time is one choice: its
// key, its meters and its tempo marks arrive together. The window itself is ImportDialog.tsx.
import { be } from '../api/backend';
import { KEYS_DEFAULT_INSTRUMENT, type MusicXmlImportResult, type MusicXmlInfo } from '../api/types';
import { t } from '../lib/i18n';
import { keysInstrument } from '../lib/keysCatalog';
import { barsText } from '../lib/pattern';
import { openRoll, setCurPattern } from '../state/pattern';
import { say, setU, U } from '../state/ui';
import { guessIcon } from '../ui/instIcons';
import { type ImportFile, type ImportSource, ImportDialog } from './ImportDialog';
import { bpmText } from './MidiImport';

const MAJOR = ['C♭', 'G♭', 'D♭', 'A♭', 'E♭', 'B♭', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F♯', 'C♯'];
/** The key a signature spells: "E♭ major", or its relative "C minor". */
function keyText(f: MusicXmlInfo): string {
  if (!f.fifths && !f.mode) return '';
  const minor = f.mode === 'minor', name = minor ? ['A♭', 'E♭', 'B♭', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F♯', 'C♯', 'G♯', 'D♯', 'A♯'][f.fifths + 7] : MAJOR[f.fifths + 7];
  return name ? t(minor ? 'd.imp.minor' : 'd.imp.major', { key: name }) : '';
}

function time(f: MusicXmlInfo): ImportFile['time'] {
  const key = keyText(f), bpm = f.tempoPoints[0]?.bpm;
  if (bpm == null && !f.fifths && !f.mode) return null;
  const n = f.tempoPoints.length - 1;
  return {
    label: t('d.imp.timeKey'),
    more: [n > 0 ? t('d.xml.tempoChanges', { n }) : '', bpm != null ? key : ''].filter(Boolean).join(' · '),
    project: bpmText(f.projectBpm) + ' BPM',
    file: bpm != null ? bpmText(bpm) + ' BPM' : key || `${f.num}/${f.den}`,
  };
}

let last: MusicXmlInfo | null = null;
const source: ImportSource<MusicXmlImportResult> = {
  kind: 'xml',
  get panel() { return t('d.ui.pn.musicxml'); },
  win: () => U.musicxmlWin, clear: () => setU('musicxmlWin', null),
  read: async path => {
    const f = last = await be().musicxmlInspect(path);
    const piano = keysInstrument(KEYS_DEFAULT_INSTRUMENT)?.name ?? 'Grand Piano';
    return {
      facts: [f.tempoPoints.length ? bpmText(f.tempoPoints[0].bpm) + ' BPM' : t('d.xml.noTempo'), `${f.num}/${f.den}`, keyText(f), barsText(Math.max(0, ...f.parts.map(p => p.measures)))].filter(Boolean),
      warnings: [], time: time(f), starter: f.starter ?? [], channels: picked => picked.size,
      parts: f.parts.map(p => ({
        index: p.index, name: p.name, notes: p.notes, preview: p.preview, color: '#e0a44a', icon: guessIcon(p.name) ?? 'piano',
        about: [U.musicxmlWin?.into ? '' : piano, p.staves > 1 ? t('d.xml.staves', { n: p.staves }) : ''].filter(Boolean).join(' · '),
      })),
    };
  },
  run: (w, c) => be().musicxmlImport(w.into
    ? { path: w.path, parts: c.parts, into: { ...w.into, replace: c.replace } }
    : { path: w.path, parts: c.parts, setTempo: c.setTempo, beat: w.beat, track: w.track, routeFree: c.routeFree, replaceStarter: c.replaceStarter }),
  landed: (r, w) => {
    setCurPattern(r.patternId, true);
    const took = !r.tempoSet || !last ? '' : ' · ' + (last.tempoPoints.length ? t('d.xml.saidTempo', { bpm: bpmText(last.tempoPoints[0].bpm) }) : t('d.xml.saidKey'));
    say(t('d.xml.said', { name: w.path.split(/[\\/]/).pop() ?? '', n: r.channelIds.length, bars: barsText((r.len ?? 4) / (r.bar ?? 4)) }) + took);
    openRoll(r.channelIds[0]);
  },
};

export const MusicXmlImport = () => <ImportDialog of={source} />;
