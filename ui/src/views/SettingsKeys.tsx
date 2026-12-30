// Settings → Keyboard (#723): the core shortcuts as a table. Click a key, press the new one; Esc
// cancels, Backspace leaves the command without a key. A key another command had moves (that one
// is left without a key, and the line under the table says so); a key Synkopa keeps for itself
// (Esc, the arrows, the tool letters, …) is refused with the reason. Kept with the other
// preferences on this computer (state/prefs.ts `keys`).
import { For, Show } from 'solid-js';
import { createSignal, onCleanup } from '../lib/reactive';
import { t } from '../lib/i18n';
import { bind, bindingOf, canBind, comboOf, heldMods, KEY_COMMANDS, reset, showCombo, type KeyGroup } from '../lib/keymap';
import { prefs, setPref } from '../state/prefs';
import { say } from '../state/ui';

const GROUPS: { id: KeyGroup; label: 'd.set.keys.group.transport' | 'd.set.keys.group.edit' | 'd.set.keys.group.view' }[] = [
  { id: 'transport', label: 'd.set.keys.group.transport' },
  { id: 'edit', label: 'd.set.keys.group.edit' },
  { id: 'view', label: 'd.set.keys.group.view' },
];

export function KeyboardSection() {
  const [capturing, setCapturing] = createSignal<string | null>(null);
  /** The modifiers held while a row listens: the button shows them, so a combination of three keys is seen building up. */
  const [held, setHeld] = createSignal('');
  const [note, setNote] = createSignal('');
  const tell = (s: string) => { setNote(s); say(s); };
  const name = (id: string) => t(KEY_COMMANDS.find(c => c.id === id)!.label);

  const assign = (id: string, combo: string | null) => {
    const { next, taken } = bind(prefs().keys, id, combo);
    setPref('keys', next);
    if (taken) tell(t('d.set.keys.taken', { key: showCombo(combo), from: t(taken.label), to: name(id) }));
    else tell(combo ? t('d.set.keys.set', { name: name(id), key: showCombo(combo) }) : t('d.set.keys.cleared', { name: name(id) }));
  };
  // while a row listens, the next key press is its new key: taken before the dialog (Esc would
  // close it) and before the app (the key must not also do what it does now)
  const onKey = (e: KeyboardEvent) => {
    const id = capturing(); if (!id) return;
    e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
    if (e.repeat) return;
    setHeld(heldMods(e));
    if (e.key === 'Escape') { setCapturing(null); return; }
    if (e.key === 'Backspace' && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey) { setCapturing(null); assign(id, null); return; }
    const combo = comboOf(e);
    if (!combo) return; // a modifier alone: wait for the key
    setCapturing(null);
    if (!canBind(id, combo)) { tell(t('d.set.keys.reserved', { key: showCombo(combo) })); return; }
    assign(id, combo);
  };
  const onKeyUp = (e: KeyboardEvent) => { if (capturing()) setHeld(heldMods(e)); };
  const onBlur = () => setHeld('');
  window.addEventListener('keydown', onKey, true);
  window.addEventListener('keyup', onKeyUp, true);
  window.addEventListener('blur', onBlur);
  onCleanup(() => {
    window.removeEventListener('keydown', onKey, true);
    window.removeEventListener('keyup', onKeyUp, true);
    window.removeEventListener('blur', onBlur);
  });

  const changed = () => Object.keys(prefs().keys).length > 0;
  return (
    <div class="setkeys">
      <p class="setkeyshint">{t('d.set.keys.hint')}</p>
      <For each={GROUPS}>{g => (
        <section class="setkeysgrp" aria-label={t(g.label)}>
          <h3>{t(g.label)}</h3>
          <For each={KEY_COMMANDS.filter(c => c.group === g.id)}>{c => {
            const cur = () => bindingOf(c.id, prefs().keys);
            const moved = () => c.id in prefs().keys;
            return (
              <div class={['setkeyrow', { moved: moved() }]} data-keycmd={c.id}>
                <span class="setkeyname">{t(c.label)}<Show when={moved()}><small>{t('d.set.keys.changed')}</small></Show></span>
                {/* the key it has now (or the prompt while it listens), for a screen reader: the
                    button's label names the command and the action only */}
                <span id={'setkeycur-' + c.id} class="sronly">{capturing() === c.id ? t('d.set.keys.press') : cur() ? showCombo(cur()) : t('d.set.keys.none')}</span>
                <button type="button" class={['setkeybtn', { listen: capturing() === c.id, none: !cur() }]} aria-label={t('d.set.keys.change', { name: t(c.label) })}
                  aria-describedby={'setkeycur-' + c.id} aria-pressed={capturing() === c.id ? 'true' : 'false'}
                  onClick={() => { const on = capturing() !== c.id; setHeld(''); setNote(on ? t('d.set.keys.press') : ''); setCapturing(on ? c.id : null); }}>
                  {capturing() === c.id ? (held() ? held() + '…' : t('d.set.keys.press')) : cur() ? showCombo(cur()) : t('d.set.keys.none')}
                </button>
                <button type="button" class="smallbtn setkeyreset" disabled={!moved()} title={t('d.set.keys.resetTip', { key: showCombo(c.def) })}
                  onClick={() => { const { next, taken } = reset(prefs().keys, c.id); setPref('keys', next); tell(taken ? t('d.set.keys.taken', { key: showCombo(c.def), from: t(taken.label), to: t(c.label) }) : t('d.set.keys.set', { name: t(c.label), key: showCombo(c.def) })); }}>
                  {t('d.set.keys.reset')}
                </button>
              </div>
            );
          }}</For>
        </section>
      )}</For>
      <div class="setkeysfoot">
        <span class="setkeysnote" role="status" aria-live="polite">{note()}</span>
        <button type="button" class="smallbtn" disabled={!changed()} onClick={() => { setPref('keys', {}); tell(t('d.set.keys.resetAllDone')); }}>{t('d.set.keys.resetAll')}</button>
      </div>
    </div>
  );
}
