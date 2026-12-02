// "MIDI mappings" (Ctrl+Alt+M, File menu): every hardware link of the project in one list —
// Live's Mapping Browser. A row per binding: the CC number, what it drives, the controller
// range it covers (editable, invertible — min > max makes the knob work backwards), on/off
// and remove. Every edit is one `setCcMaps` step; the engine re-arms the edited binding from
// the hardware's current position, so a new range never jumps the mix. Locate rings the
// bound control on the screen, so a label in this list answers "where does that live?".
import { For, Show } from 'solid-js';
import { createSignal, effect } from '../lib/reactive';
import { t } from '../lib/i18n';
import { targetLabel } from '../lib/automation';
import type { AutoTarget, Id, MidiMap } from '../api/types';
import { armBinding } from '../state/ccArm';
import { commit, projectRevision, replacedAtOf } from '../state/edit';
import { clearLocate, pulseLocate } from '../state/locate';
import { openLocateSurface } from '../state/locateSurface';
import { S } from '../state/store';
import { U, setU } from '../state/ui';
import { NumField } from '../ui/Knob';
import { DialogBoundary, savesOrUndoes } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

const close = () => setU('midiMaps', false);

/** Save and undo stay the app's; Ctrl+Alt+M reaches the app's chain too — ONE owner for the
 *  toggle, so a keystroke can never both close the dialog and reopen it (the dialog does not
 *  handle the combo itself, whatever holds the focus). */
const mmPassKeys = (e: KeyboardEvent) =>
  savesOrUndoes(e) || ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && e.code === 'KeyM');

/** The plain-object maps of the current project (store proxies do not survive being cloned
 *  into an op on their way to the engine). */
const plainMaps = (): MidiMap[] => (S.project.ccMaps ?? []).map(m => ({ ...m, target: { ...m.target } }));

/** The list's edits run one at a time: every op is a WHOLESALE map list, so an edit built
 *  from the list before an earlier edit landed would drop that earlier edit when its guard
 *  refused it (the revision had moved). Awaiting the chain here means each edit reads the
 *  list its predecessor left. */
let chain: Promise<unknown> = Promise.resolve();

/** Replaces one map wholesale: one `setCcMaps` op, one undo step, dropped if the project was
 *  replaced while the op sat in the queue. Both checks matter: the revision refuses an edit
 *  that raced another edit of the SAME project, and the replacedAt watermark — captured when
 *  the edit was requested, not when the queued task runs — refuses one whose project was
 *  switched, which would otherwise land on the new project's binding of the same id. The
 *  engine resets an edited binding's pickup (the timeline rebuilds), so the re-arm follows
 *  the commit: the anchor is the parameter's current position, like the learn flow sends. */
function replace(id: Id, f: (m: MidiMap) => MidiMap, label: string) {
  const proj = replacedAtOf();
  chain = chain.then(async () => {
    if (replacedAtOf() !== proj) return; // the edit was asked for the project before this one
    const maps = plainMaps();
    const at = maps.findIndex(m => m.id === id);
    if (at < 0) return;
    const next = f(maps[at]);
    if (next.min === maps[at].min && next.max === maps[at].max && next.enabled === maps[at].enabled) return;
    maps[at] = next;
    const rev = S.revision;
    const accepted = await commit([{ op: 'setCcMaps', maps }], label, {
      guard: () => S.revision === rev,
      ifRevision: projectRevision(),
    });
    if (accepted && next.enabled) armBinding(next, rev); // off parks it — nothing to arm
  });
}

/** Removes the binding (the list's delete button — the parameter menu's own remove item is
 *  `removeCcMap`, which names the target instead of the row). Same project guard as `replace`. */
function remove(m: MidiMap, label: string) {
  const proj = replacedAtOf();
  chain = chain.then(async () => {
    if (replacedAtOf() !== proj) return; // the removal was asked for the project before this one
    const maps = plainMaps().filter(x => x.id !== m.id);
    const rev = S.revision;
    await commit([{ op: 'setCcMaps', maps }], t('a.au.ccRemoved', { label }), {
      guard: () => S.revision === rev,
      ifRevision: projectRevision(),
    });
  });
}

const setRange = (m: MidiMap, which: 'min' | 'max', v: number) => {
  const cc = Math.max(0, Math.min(127, Math.round(v)));
  if (Math.round(m[which] * 127) === cc) return;
  replace(m.id, x => ({ ...x, [which]: cc / 127 }), t('a.au.ccRange', { label: labelOf(m) }));
};

/** The wheel's step, queued as a DELTA against whatever the value is when the edit's turn
 *  comes: while an earlier commit is still in flight, each further event must add on top of
 *  it (three notches = three steps), not propose the same absolute twice. */
const wheelRange = (m: MidiMap, which: 'min' | 'max', v: number) => {
  const delta = Math.max(0, Math.min(127, Math.round(v))) - Math.round(m[which] * 127);
  if (!delta) return;
  replace(m.id, x => {
    const cc = Math.max(0, Math.min(127, Math.round(x[which] * 127) + delta));
    return { ...x, [which]: cc / 127 };
  }, t('a.au.ccRange', { label: labelOf(m) }));
};

const invert = (m: MidiMap) => {
  if (Math.round(m.min * 127) === Math.round(m.max * 127)) return;
  replace(m.id, x => ({ ...x, min: x.max, max: x.min }), t('a.au.ccRange', { label: labelOf(m) }));
};

const setOn = (m: MidiMap, on: boolean) => {
  replace(m.id, x => ({ ...x, enabled: on }), t(on ? 'a.au.ccOn' : 'a.au.ccOff', { label: labelOf(m) }));
};

function labelOf(m: MidiMap): string {
  return targetLabel(S.project, S.catalog, m.target);
}

/** The row's Locate: put the control's window on the screen when one owns it, then pulse
 *  the control itself. A surface mounted after the pulse still sees it, so opening and
 *  ringing need no ordering between them. */
function locateRow(target: AutoTarget): void {
  openLocateSurface({ ...target });
  pulseLocate({ ...target });
}

export function MidiMapsDialog() {
  const maps = () => [...(S.project.ccMaps ?? [])].sort((a, b) => a.cc - b.cc);
  // the pulse dies with the dialog, by any close route (Esc, ×, the overlay, Ctrl+Alt+M from
  // the app's chain) — a pulse outliving it would keep ringing a control with no list behind it
  effect(() => { if (!U.midiMaps) clearLocate(); });
  const ccField = (m: MidiMap, which: 'min' | 'max') => {
    const [pending, setPending] = createSignal<number | null>(null);
    return (
    <NumField label={t(which === 'min' ? 'd.mm.min' : 'd.mm.max')} width={62} title={t('d.mm.rangeTip')}
      value={() => pending() ?? Math.round(m[which] * 127)}
      text={v => String(Math.round(v))}
      parse={s => { const t = s.trim(); return /^\d{1,3}$/.test(t) && Number(t) <= 127 ? Number(t) : null; }}
      drag={(v, d) => Math.max(0, Math.min(127, Math.round(v + d / 2)))}
      apply={(v, mode) => {
        const cc = Math.max(0, Math.min(127, Math.round(v)));
        if (mode === 'begin' || mode === 'move') { setPending(cc); return; }
        setPending(null);
        if (mode === 'wheel') { wheelRange(m, which, cc); return; }
        setRange(m, which, cc);
      }} />
    );
  };
  return (
    <Show when={U.midiMaps}>
      <DialogBoundary name={t('d.mm.title')} close={close}>
        <div class="overlay" onPointerDown={close}>
          <div class="dialog mmdlg" role="dialog" aria-labelledby="mm-title"
            ref={el => modal(el, { close, passKeys: mmPassKeys })} onPointerDown={e => e.stopPropagation()} data-mm-dialog>
            <div class="stems-hd">
              <div class="stems-hd-txt">
                <span id="mm-title" class="stems-title">{t('d.mm.title')}</span>
                <span class="stems-sub">{t('d.mm.sub')}</span>
              </div>
              <button class="stems-x" onClick={close} title={t('d.mm.close')} aria-label={t('d.mm.close')}>×</button>
            </div>
            <Show when={maps().length} fallback={
              <div class="mm-empty" data-mm-empty>{t('d.mm.empty')}</div>
            }>
              <div class="mm-list" data-mm-list>
                <div class="mm-row mm-headrow" aria-hidden="true">
                  <span class="mm-cc mono">{t('d.mm.cc')}</span>
                  <span class="mm-name">{t('d.mm.target')}</span>
                  <span class="mm-range" />
                  <span class="mm-btn" />
                  <span class="mm-btn" />
                  <span class="mm-btn" />
                  <span class="mm-btn" />
                </div>
                <For each={maps()}>{m => {
                  const label = () => labelOf(m);
                  return (
                    <div class="mm-row" data-mm-row data-mm-cc={m.cc}>
                      <span class="mm-cc mono" title={t('d.mm.ccTip')}>{m.cc}</span>
                      <span class="mm-name ell" title={label()}>{label()}</span>
                      <span class="mm-range">{ccField(m, 'min')}<span class="mm-dots">–</span>{ccField(m, 'max')}</span>
                      <button class="mm-btn" data-mm-locate title={t('d.mm.locateTip')} aria-label={t('d.mm.locateTip')}
                        onClick={() => locateRow(m.target)}>◎</button>
                      <button class="mm-btn" title={t('d.mm.invertTip')} aria-label={t('d.mm.invertTip')} onClick={() => invert(m)}>⇄</button>
                      <button class={['mm-btn', { off: !m.enabled }]} aria-pressed={m.enabled ? 'true' : 'false'} title={t('d.mm.onTip')}
                        onClick={() => setOn(m, !m.enabled)}>{m.enabled ? t('d.mm.on') : t('d.mm.off')}</button>
                      <button class="mm-btn mm-del" title={t('d.mm.removeTip')} aria-label={t('d.mm.removeTip')}
                        onClick={() => remove(m, label())}>×</button>
                    </div>
                  );
                }}</For>
              </div>
            </Show>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
