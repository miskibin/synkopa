// MIDI sources: what a hardware control sends, how a learn tells a knob from a button or an
// encoder, and how the UI names them. The classifier mirrors crates/midi-in `controls`
// (the mock backend runs it, so the browser preview learns like the app).
import type {
  ButtonMode, CcControl, EncoderMode, MidiLearnControl, MidiMap, MidiMonitorEntry, MidiPress, MidiSource,
} from '../api/types';
import { t } from './i18n';

/** Decodes one raw message into its source and value (`null`: not a control message — clock,
 *  SysEx, a note-off, which no binding listens to). A note-on with velocity 0 is a note-off. */
export function parseMidi(bytes: readonly number[]): { source: MidiSource; value: number } | null {
  const [st, a = 0, b = 0] = bytes;
  if (st == null || st < 0x80 || st >= 0xf0) return null;
  const channel = st & 0x0f, kind = st & 0xf0;
  switch (kind) {
    case 0x90: return b > 0 ? { source: { kind: 'note', channel, number: a & 0x7f }, value: b & 0x7f } : null;
    case 0xb0: return { source: { kind: 'cc', channel, number: a & 0x7f }, value: b & 0x7f };
    case 0xc0: return { source: { kind: 'program', channel, number: a & 0x7f }, value: a & 0x7f };
    case 0xd0: return { source: { kind: 'pressure', channel, number: 0 }, value: a & 0x7f };
    case 0xe0: return { source: { kind: 'pitchBend', channel, number: 0 }, value: (a & 0x7f) | ((b & 0x7f) << 7) };
    default: return null;
  }
}

export const sameSource = (a: MidiSource, b: MidiSource) => a.kind === b.kind && a.channel === b.channel && a.number === b.number;

/** A CC gesture ends after this long without a message (the contract's 250 ms). */
export const LEARN_QUIET_MS = 250;
/** A gesture of only 127s waits this long: it may be a momentary button still held. */
export const LEARN_HELD_MS = 1500;
/** How long the learn waits after the values so far (mirrors `finish_quiet`). */
export const learnWait = (values: readonly number[]) =>
  values.length < 3 && values.every(v => v === 127) ? LEARN_HELD_MS : LEARN_QUIET_MS;

/** What a finished CC gesture was, from the values it sent in order:
 *  - only 0 and 127 → a button (momentary when a press and its release were both seen);
 *  - small steps around an encoder's rest values, repeating → an endless encoder;
 *  - anything else → an absolute knob or fader. */
export function classifyCc(values: readonly number[]): MidiLearnControl {
  if (!values.length) return { kind: 'knob' };
  // 127 again and again with no 0 between: a two's-complement encoder turned slowly left
  if (values.length >= 3 && values.every(v => v === 127)) return { kind: 'encoder', mode: 'twosComplement' };
  if (values.every(v => v === 0 || v === 127)) {
    const released = values.some((v, i) => v === 0 && values.slice(0, i).includes(127));
    return { kind: 'button', press: released ? 'momentary' : 'latched' };
  }
  const repeats = values.slice(1).filter((v, i) => v === values[i]).length;
  const repeating = values.length >= 3 && repeats * 2 >= values.length - 1;
  const inBand = (lo: number, hi: number) => (v: number) => v >= lo && v <= hi;
  if (repeating || values.length <= 2) {
    // two's complement: 1..15 up, 113..127 down
    if (values.every(v => inBand(1, 15)(v) || inBand(113, 127)(v)) && repeating) return { kind: 'encoder', mode: 'twosComplement' };
    // binary offset: around 64
    if (values.every(inBand(49, 79)) && values.some(v => v !== 64) && repeating) return { kind: 'encoder', mode: 'binaryOffset' };
    // signed bit: 1..15 up, 65..79 down
    if (values.every(v => inBand(1, 15)(v) || inBand(65, 79)(v)) && repeating) return { kind: 'encoder', mode: 'signedBit' };
  }
  return { kind: 'knob' };
}

/** A whole gesture of `source`: notes and program changes are buttons; pitch bend and
 *  pressure are continuous (they cannot be linked, but the learn reports them). */
export function classify(source: MidiSource, values: readonly number[]): MidiLearnControl {
  if (source.kind === 'note') return { kind: 'button', press: 'momentary' };
  if (source.kind === 'program') return { kind: 'button', press: 'latched' };
  if (source.kind === 'cc') return classifyCc(values);
  return { kind: 'knob' };
}

/** The map control a learned CC becomes: a momentary button toggles, a latching one follows. */
export function controlOf(c: MidiLearnControl): CcControl {
  if (c.kind === 'encoder') return { kind: 'encoder', mode: c.mode };
  if (c.kind === 'button') return { kind: 'button', mode: c.press === 'momentary' ? 'toggle' : 'follow' };
  return { kind: 'knob' };
}

/** A map's key: one binding per (channel, CC); `null` channel = any. */
export const mapKey = (m: Pick<MidiMap, 'cc' | 'channel'>) => `${m.channel ?? '*'}:${m.cc}`;
export const sameKey = (a: Pick<MidiMap, 'cc' | 'channel'>, b: Pick<MidiMap, 'cc' | 'channel'>) => mapKey(a) === mapKey(b);
/** Whether a CC message on `channel` reaches map `m` (an any-channel map hears every channel). */
export const mapHears = (m: Pick<MidiMap, 'cc' | 'channel'>, channel: number, cc: number) =>
  m.cc === cc && (m.channel == null || m.channel === channel);

// ---------------------------------------------------------------- labels

const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
/** C4 = 60 (the keyboard monitor's naming). */
const keyName = (k: number) => NOTE_NAMES[k % 12] + (Math.floor(k / 12) - 1);

/** "Ch 1" (channels count from 1 for people), or "Any ch". */
export const chLabel = (ch: number | null | undefined) => (ch == null ? t('d.mm.anyCh') : t('d.mm.ch', { ch: ch + 1 }));

/** "CC 74", "Note C4", "Program 5", "Pitch bend", "Aftertouch". */
export function msgLabel(s: MidiSource): string {
  switch (s.kind) {
    case 'cc': return t('d.mm.src.cc', { n: s.number });
    case 'note': return t('d.mm.src.note', { n: keyName(s.number) });
    case 'program': return t('d.mm.src.program', { n: s.number + 1 });
    case 'pitchBend': return t('d.mm.src.pitchBend');
    case 'pressure': return t('d.mm.src.pressure');
  }
}

/** "Ch 1 · CC 74". */
export const sourceLabel = (s: MidiSource) => `${chLabel(s.channel)} · ${msgLabel(s)}`;
/** A map's source: "Ch 1 · CC 74" or "Any ch · CC 74". */
export const mapSourceLabel = (m: Pick<MidiMap, 'cc' | 'channel'>) => `${chLabel(m.channel)} · ${t('d.mm.src.cc', { n: m.cc })}`;
/** A monitor line: "Ch 1 · CC 74 · 63" (a note and a program change need no value). */
export function monitorLabel(e: MidiMonitorEntry): string {
  const base = sourceLabel(e.source);
  return e.source.kind === 'program' ? base : `${base} · ${e.value}`;
}

export const encoderLabel = (m: EncoderMode) => t(`d.mm.enc.${m}`);
export const buttonLabel = (m: ButtonMode) => t(`d.mm.btn.${m}`);
export const pressLabel = (p: MidiPress) => t(`d.mm.press.${p}`);
/** "Knob", "Encoder · Two's complement", "Button · Toggle". */
export function controlLabel(c: CcControl | undefined): string {
  if (!c || c.kind === 'knob') return t('d.mm.kind.knob');
  if (c.kind === 'encoder') return `${t('d.mm.kind.encoder')} · ${encoderLabel(c.mode)}`;
  return `${t('d.mm.kind.button')} · ${buttonLabel(c.mode)}`;
}
/** What the learn found: "Knob", "Encoder · …", "Button · Momentary". */
export function learnedLabel(c: MidiLearnControl): string {
  if (c.kind === 'knob') return t('d.mm.kind.knob');
  if (c.kind === 'encoder') return `${t('d.mm.kind.encoder')} · ${encoderLabel(c.mode)}`;
  return `${t('d.mm.kind.button')} · ${pressLabel(c.press)}`;
}
