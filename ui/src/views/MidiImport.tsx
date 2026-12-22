// "Import MIDI": a .mid file's parts (track × channel) with what each becomes in Synkopa. The
// file's musical time is one choice: its tempo and its meters arrive together. The window itself
// is ImportDialog.tsx.
import { be } from '../api/backend';
import { KEYS_DEFAULT_INSTRUMENT, type MidiImportResult, type MidiInfo, type MidiPart } from '../api/types';
import { t, tName } from '../lib/i18n';
import { keysInstrument } from '../lib/keysCatalog';
import { barsText } from '../lib/pattern';
import { openRoll, setCurPattern } from '../state/pattern';
import { S } from '../state/store';
import { say, setU, U } from '../state/ui';
import { guessIcon } from '../ui/instIcons';
import { type ImportFile, type ImportSource, ImportDialog } from './ImportDialog';

export const bpmText = (bpm: number) => bpm.toFixed(2).replace(/\.?0+$/, '');
/** The meters the file uses, each once (a long piece may change hundreds of times). */
const meters = (f: MidiInfo) => {
  const all = [...new Set((f.sigPoints ?? []).map(s => `${s.num}/${s.den}`))];
  return all.slice(0, 4).join(', ') + (all.length > 4 ? ', …' : '');
};

/** The file's time is worth offering when it would change something: tempo changes or meters
 *  always, a single tempo only when it differs from the project's. */
function time(f: MidiInfo): ImportFile['time'] {
  const sigs = meters(f);
  if (!f.tempoPoints.length && !sigs && (f.bpm == null || Math.abs(f.bpm - f.projectBpm) <= 0.005)) return null;
  // changes without a tempo at the start: MIDI's own 120 plays until the first one
  const bpm = f.bpm ?? (f.tempoPoints.length ? 120 : null);
  return {
    label: t('d.imp.time'),
    more: [f.tempoPoints.length ? t('d.midi.tempoChanges', { n: f.tempoPoints.length }) : '', bpm != null ? sigs : ''].filter(Boolean).join(' · '),
    project: bpmText(f.projectBpm) + ' BPM',
    file: bpm != null ? bpmText(bpm) + ' BPM' : sigs,
  };
}

function part(p: MidiPart) {
  const b = p.becomes;
  const plays = b.kind === 'drums' ? '' : b.kind === 'keys' ? keysInstrument(KEYS_DEFAULT_INSTRUMENT)?.name ?? 'Grand Piano' : tName(b.preset);
  return {
    index: p.index, name: p.name, notes: p.notes, drums: p.drums, preview: p.preview,
    about: b.kind === 'drums' ? b.drums.map(d => d.name).join(', ') : U.midiWin?.into || p.gmName === plays ? p.gmName : [p.gmName, plays].filter(Boolean).join(' → '),
    tip: t('d.midi.chTip', { n: p.channel }),
    icon: p.drums ? 'drums' : guessIcon(p.gmName) ?? guessIcon(p.name) ?? (b.kind === 'keys' ? 'piano' : 'synth'),
    color: b.kind === 'drums' ? 'var(--blue)' : b.kind === 'keys' ? '#e0a44a' : '#9b7cf8',
  };
}

let last: MidiInfo | null = null;
const source: ImportSource<MidiImportResult> = {
  kind: 'midi',
  get panel() { return t('d.ui.pn.midi'); },
  win: () => U.midiWin, clear: () => setU('midiWin', null),
  read: async path => {
    const f = last = await be().midiInspect(path);
    return {
      facts: [f.bpm != null ? bpmText(f.bpm) + ' BPM' : f.tempoPoints.length ? '' : t('d.midi.noTempo'), meters(f), barsText(Math.ceil(f.end / 4))].filter(Boolean),
      warnings: f.warnings, parts: f.parts.map(part), time: time(f), starter: f.starter ?? [],
      // a channel per drum the chosen drum parts share, and one per other part
      channels: picked => {
        const on = f.parts.filter(p => picked.has(p.index));
        return new Set(on.flatMap(p => (p.becomes.kind === 'drums' ? p.becomes.drums.map(d => d.key) : []))).size + on.filter(p => p.becomes.kind !== 'drums').length;
      },
    };
  },
  run: (w, c) => be().midiImport(w.into
    ? { path: w.path, parts: c.parts, into: { ...w.into, replace: c.replace } }
    : { path: w.path, parts: c.parts, setTempo: c.setTempo, beat: w.beat, track: w.track, routeFree: c.routeFree, replaceStarter: c.replaceStarter }),
  landed: (r, w) => {
    setCurPattern(r.patternId, true);
    // the backend's import warnings (a clamped tempo point, …) surface where the success
    // line does — the dialog is already closed here
    const warns = r.warnings ?? [], name = w.path.split(/[\\/]/).pop() ?? '';
    const took = !r.tempoSet || !last ? '' : ' · ' + (last.bpm != null ? t('d.midi.saidTempo', { bpm: bpmText(last.bpm) }) : t('d.midi.saidMeter', { list: meters(last) }));
    say(t('d.midi.said', { name, n: r.channelIds.length, bars: barsText((r.len ?? 4) / (r.bar ?? 4)) }) + took
      + (warns.length ? ' · ' + warns[0] + (warns.length > 1 ? t('d.midi.warnMore', { n: warns.length - 1 }) : '') : ''));
    openRoll(r.channelIds.find(id => S.project.channels?.find(c => c.id === id)?.kind !== 'sample') ?? r.channelIds[0]);
  },
};

export const MidiImport = () => <ImportDialog of={source} />;
