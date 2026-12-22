// What both import dialogs (MIDI, MusicXML) offer for the channels they make: a mixer insert for
// each, and the unused starter channels out of the way.
import { Show } from 'solid-js';
import { createSignal } from '../lib/reactive';
import { t } from '../lib/i18n';
import { prefs, setPref } from '../state/prefs';
import { S } from '../state/store';

/** The choices of one dialog: `reset` when a file was read, `args` go with the import. */
export function importOptions() {
  const [starter, setStarter] = createSignal<readonly string[]>([]);
  const [drop, setDrop] = createSignal(false);
  return {
    starter, drop, setDrop,
    reset(names: readonly string[] | undefined) {
      setStarter(names ?? []);
      // on for a project nothing was made in yet; in a song the kit goes only when asked
      setDrop(!S.project.clips.length && !S.project.patterns.some(p => p.notes.length));
    },
    args: () => ({ routeFree: prefs().importRoute, replaceStarter: drop() && starter().length > 0 }),
  };
}

export function ImportOptions(props: { of: ReturnType<typeof importOptions>; busy: boolean }) {
  return (
    <>
      <label class="row midiopt" title={t('d.imp.routeTip')}>
        <input type="checkbox" checked={prefs().importRoute} disabled={props.busy} onChange={e => setPref('importRoute', e.currentTarget.checked)} />{t('d.imp.route')}
      </label>
      <Show when={props.of.starter().length}>
        <label class="row midiopt" title={t('d.imp.starterTip')}>
          <input type="checkbox" checked={props.of.drop()} disabled={props.busy} onChange={e => props.of.setDrop(e.currentTarget.checked)} />{t('d.imp.starter', { list: props.of.starter().join(', ') })}
        </label>
      </Show>
    </>
  );
}
