// Hardware buttons that run app actions (Play, Record, Undo…): the app-wide bindings, the
// optional separate control port, and the dispatcher for `midi-action` events. Bindings are
// learned through state/midiLearn.ts like every other control.
import { be } from '../api/backend';
import type { MidiAction, MidiActionBinding, MidiActionConfig, MidiDevice } from '../api/types';
import { t } from '../lib/i18n';
import { applyTransportProfile, type TransportProfile } from '../lib/midiTransportProfiles';
import { createSignal } from '../lib/reactive';
import { sameSource } from '../lib/midiSource';
import { modalOpen } from '../ui/modal';
import * as A from './actions';
import { commit, projectRevision, replacedAtOf } from './edit';
import { midiStatus } from './midi';
import { channels, patMode, selectChannel, stepPattern } from './pattern';
import { S } from './store';
import { say, U } from './ui';

const [config, setConfig] = createSignal<MidiActionConfig | null>(null);
const [busy, setBusy] = createSignal(false);
const [error, setError] = createSignal('');
export { config as actionConfig, busy as actionsBusy, error as actionsError, setError as setActionsError };

export const bindingOf = (action: MidiAction) => config()?.bindings.find(b => b.action === action);

/** Replaces the whole config on the backend (it validates: one button per action, one action per button). */
export async function saveActions(next: MidiActionConfig): Promise<boolean> {
  if (busy()) return false;
  setBusy(true);
  setError('');
  try { setConfig(await be().midiSetActions(next)); return true; }
  catch (e) { setError(String(e).replace(/^Error:\s*/, '')); return false; }
  finally { setBusy(false); }
}

/** Binds `binding`. A source the device already uses for another action moves to this one
 *  (FL's "remove conflicts"): the other action is unbound, and the reply says so. */
export async function bindAction(binding: MidiActionBinding) {
  const c = config();
  if (!c) return;
  const taken = c.bindings.find(b => b.action !== binding.action && b.device.id === binding.device.id && sameSource(b.source, binding.source));
  const ok = await saveActions({
    ...c,
    bindings: [...c.bindings.filter(b => b.action !== binding.action && b !== taken), binding],
  });
  if (ok && taken) say(t('d.mm.act.moved', { from: t(`d.mm.act.${taken.action}`), to: t(`d.mm.act.${binding.action}`) }));
}

export function removeActionBinding(action: MidiAction) {
  const c = config();
  if (c) void saveActions({ ...c, bindings: c.bindings.filter(b => b.action !== action) });
}
export function selectControlInput(input: MidiDevice | null) {
  const c = config();
  if (c) void saveActions({ ...c, input });
}
export function installProfile(profile: TransportProfile, device: MidiDevice) {
  const c = config();
  if (c) void saveActions(applyTransportProfile(c, profile, device, midiStatus()?.connected ?? null));
}

let lastLoop: { project: ReturnType<typeof replacedAtOf>; range: { a: number; b: number } } | undefined;
async function toggleLoop(project: ReturnType<typeof replacedAtOf>) {
  if (!patMode() && S.transport.rec && U.playing) return say(t('d.mm.act.recordingLoop'));
  const current = S.project.loop;
  const restore = lastLoop && lastLoop.project === project ? lastLoop.range : null;
  if (!current && !restore) return say(t('d.mm.act.drawLoop'));
  const range = current ? { a: current.a, b: current.b } : null;
  const revision = projectRevision();
  if (await commit([{ op: 'setLoop', loop: current ? null : restore }], t('d.act.loop'), {
    guard: () => replacedAtOf() === project,
    ifRevision: revision,
  }) && range) lastLoop = { project, range };
}

/** The rack's previous / next channel (wraps), as the mixer follows the selection. */
function stepChannel(d: number) {
  const cs = channels();
  if (!cs.length) return;
  const i = cs.findIndex(c => c.id === U.selCh);
  const next = cs[i < 0 ? (d > 0 ? 0 : cs.length - 1) : (i + d + cs.length) % cs.length];
  selectChannel(next.id);
  say(t('d.mm.act.channelNow', { name: next.name }));
}

/** Runs one action as the app's own buttons do. */
export function runAction(action: MidiAction, project = replacedAtOf()): Promise<unknown> | void {
  switch (action) {
    case 'playPause': return A.togglePlay();
    case 'stop': return A.stop(!(U.playing || U.patPlaying));
    case 'record': return A.toggleRec();
    case 'loop': return toggleLoop(project);
    case 'undo': return A.undo();
    case 'redo': return A.redo();
    case 'togglePatternSong': return A.switchMode(!patMode());
    case 'metronome': return A.setTransportFlag('metro', !S.transport.metro);
    case 'prevChannel': return stepChannel(-1);
    case 'nextChannel': return stepChannel(1);
    case 'prevPattern': return stepPattern(-1);
    case 'nextPattern': return stepPattern(1);
  }
}

/** Call once at app start: loads the config and runs `midi-action` events. Actions wait while
 *  the mappings dialog or another modal is up (a press there is meant for the dialog), and an
 *  event from before the control port changed (another generation) is dropped. */
export function startMidiActions() {
  let alive = true;
  let queue: Promise<unknown> = Promise.resolve();
  const b = be();
  setConfig(null);
  setError('');
  lastLoop = undefined;
  void b.midiGetActions().then(c => { if (alive) setConfig(c); }, e => { if (alive) setError(String(e)); });
  const off = b.on('midi-action', ev => {
    const live = () => alive && !modalOpen() && !U.midiMaps && !busy() && midiStatus()?.control?.generation === ev.generation;
    if (!live()) return;
    const project = replacedAtOf();
    queue = queue.then(async () => {
      if (!live() || replacedAtOf() !== project) return;
      await runAction(ev.action, project);
    }).catch(e => say(String(e)));
  });
  return () => { alive = false; void off.then(dispose => dispose()); };
}
