// The one MIDI learn. A parameter's menu ("Link to controller") or an action row in the
// mappings dialog arms it; the backend classifies the next gesture on the keyboard or control
// port (knob, encoder, button) and answers with a `midi-learn` event; this module turns the
// result into a parameter link or an action binding — or explains why that control cannot do
// the job and keeps listening.
import { be } from '../api/backend';
import { RESERVED_CCS, type AutoTarget, type MidiAction, type MidiLearnResult, type MidiMap } from '../api/types';
import { normalize, readTarget, resolveSelTarget, targetKey } from '../lib/automation';
import { t } from '../lib/i18n';
import { controlOf, learnedLabel, msgLabel, sameKey, sourceLabel } from '../lib/midiSource';
import { createSignal } from '../lib/reactive';
import { bindAction } from './midiActions';
import { allocGlobalId, armBinding, editGlobal, editProject, shadowed, type MapScope } from './midiMaps';
import { watchMidiMonitor } from './midiMonitor';
import { onProjectLanded, replacedAtOf } from './edit';
import { allocId, S } from './store';
import { say, U } from './ui';

export type LearnPurpose =
  | { kind: 'param'; target: AutoTarget; label: string; anchor?: number; scope: MapScope }
  | { kind: 'action'; action: MidiAction };
export type ArmedLearn = LearnPurpose & { token: number; project: ReturnType<typeof replacedAtOf> };

const [learning, setLearning] = createSignal<ArmedLearn | null>(null);
/** Why the last gesture did not bind (shown under the learn prompt until the next one). */
const [learnHint, setLearnHint] = createSignal('');
export { learning, learnHint };

let serial = 0;
/** Arm/cancel calls reach the backend in order: a cancel must not overtake the arm before it. */
let sendQueue: Promise<unknown> = Promise.resolve();
const send = (token: number | null) => {
  const b = be();
  sendQueue = sendQueue.catch(() => {}).then(() => b.midiLearn(token));
  return sendQueue;
};
let stopMonitor: (() => void) | null = null;

function arm(purpose: LearnPurpose, keepHint = false) {
  const token = ++serial;
  if (!keepHint) setLearnHint('');
  setLearning({ ...purpose, token, project: replacedAtOf() });
  stopMonitor ??= watchMidiMonitor();
  void send(token).catch(e => { if (learning()?.token === token) { cancelLearn(); say(String(e)); } });
}

/** Arms a parameter learn. A hosted plugin parameter keeps its value out of the project, so its
 *  menu passes the live normalized value as `anchor`. `scope` 'global' binds app-wide (the
 *  target must be one `globalLearnTarget` allows). */
export function armCcLearn(target: AutoTarget, label: string, anchor?: number, scope: MapScope = 'project') {
  arm({ kind: 'param', target, label, anchor, scope });
}
/** Arms an action learn (the mappings dialog's Learn button). */
export function armActionLearn(action: MidiAction) {
  arm({ kind: 'action', action });
}
/** Cancels an armed learn; false when none was armed (Esc then falls through). */
export function cancelLearn(): boolean {
  if (!learning()) return false;
  setLearning(null);
  setLearnHint('');
  stopMonitor?.();
  stopMonitor = null;
  void send(null).catch(() => {});
  return true;
}

const cancelOnLanding = () => { cancelLearn(); };

/** The parameter learn that is armed, if any (the banner, the Esc chain). */
export const paramLearning = () => { const l = learning(); return l?.kind === 'param' ? l : null; };

/** The control cannot do this job: say why and keep listening for another one. */
function refuse(a: ArmedLearn, hint: string) {
  setLearnHint(hint);
  say(hint);
  const { token: _t, project: _p, ...purpose } = a;
  arm(purpose, true);
}

/** The anchor a parameter learn arms: the parameter's normalized position right now. */
function anchorOf(a: Extract<ArmedLearn, { kind: 'param' }>): number | undefined {
  if (a.anchor != null) return a.anchor;
  const concrete = resolveSelTarget(S.project, a.target, U.selCh);
  if (!concrete) return undefined;
  const cur = readTarget(S.project, concrete);
  return cur == null ? undefined : normalize(S.project, S.catalog, concrete, cur);
}

async function finishParam(a: Extract<ArmedLearn, { kind: 'param' }>, r: MidiLearnResult) {
  const s = r.source;
  if (s.kind === 'note' || s.kind === 'program') return refuse(a, t('d.mm.learn.needsCc', { what: msgLabel(s) }));
  if (s.kind !== 'cc') return refuse(a, t('d.mm.learn.cantLink', { what: msgLabel(s) }));
  // the pedal and the wheels keep their fixed meanings: the user should move the control they meant
  if (RESERVED_CCS.includes(s.number)) return refuse(a, t('a.au.ccReserved', { cc: s.number }));
  cancelLearn();
  const map = (id: number): MidiMap => ({
    id, cc: s.number, channel: s.channel, ...(r.control.kind === 'knob' ? {} : { control: controlOf(r.control) }),
    target: { ...a.target }, min: 0, max: 1, enabled: true,
  });
  // a link moves: the target's old link and whatever held this key give way to the new one
  const keep = (m: MidiMap) => !sameKey(m, { cc: s.number, channel: s.channel }) && targetKey(m.target) !== targetKey(a.target);
  const anchor = anchorOf(a);
  const said = t('a.au.ccLearned', { label: a.label, src: sourceLabel(s), kind: learnedLabel(r.control) });
  const rev = S.revision;
  if (a.scope === 'global') {
    const box: { m?: MidiMap } = {};
    const out = await editGlobal(maps => { const rest = maps.filter(keep); box.m = map(allocGlobalId(rest)); return [...rest, box.m]; });
    const m = box.m;
    if (!out || !m) return;
    // a shadowed global twin drives nothing while the project link holds the key: arming its
    // anchor would hand the PROJECT binding this target's position
    if (!shadowed(m) && anchor != null && Number.isFinite(anchor)) void be().armMidiCc(m.cc, m.channel ?? null, Math.min(Math.max(anchor, 0), 1), rev);
    say(said);
    return;
  }
  const made = map(allocId());
  const accepted = await editProject(maps => [...maps.filter(keep), made], said, a.project);
  // the anchor follows the binding: no op (dropped or refused), no anchor
  if (!accepted) return;
  if (anchor != null && Number.isFinite(anchor)) void be().armMidiCc(made.cc, made.channel ?? null, Math.min(Math.max(anchor, 0), 1), rev);
  else armBinding(made, rev);
  say(said);
}

async function finishAction(a: Extract<ArmedLearn, { kind: 'action' }>, r: MidiLearnResult) {
  const s = r.source;
  if (s.kind === 'pitchBend' || s.kind === 'pressure') return refuse(a, t('d.mm.learn.cantRun', { what: msgLabel(s) }));
  if (s.kind === 'cc' && RESERVED_CCS.includes(s.number)) return refuse(a, t('a.au.ccReserved', { cc: s.number }));
  // a knob turned for a button: it would fire on every move — ask for a button
  if (s.kind === 'cc' && r.control.kind !== 'button') return refuse(a, t('d.mm.learn.needsButton', { kind: learnedLabel(r.control) }));
  cancelLearn();
  const press = r.control.kind === 'button' ? r.control.press : 'momentary';
  await bindAction({ action: a.action, device: r.device, source: s, press });
}

/** Call once at app start: answers `midi-learn` events for the armed learn. */
export async function startMidiLearn() {
  // another project landing ends the learn: what it would bind is gone
  onProjectLanded(cancelOnLanding);
  // the mock's `on` resolves async: an awaited subscription is part of the contract tests rely on
  await be().on('midi-learn', (r: MidiLearnResult) => {
    const a = learning();
    if (!a || a.token !== r.token) return; // a late answer for a learn cancelled or re-armed since
    if (a.project !== replacedAtOf()) { cancelLearn(); return; } // its project is gone
    if (a.kind === 'param') void finishParam(a, r);
    else void finishAction(a, r);
  });
}
