import { For, Show } from 'solid-js';
import { be } from '../api/backend';
import type { McuSurfaceConfig, McuSurfaceState, MidiDevice, MidiOutputs } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal, onCleanup } from '../lib/reactive';
import { refreshMidiOutputs } from '../state/midi';

/** The browser demo's server refuses MCU commands with this message; any other load
 *  failure is a transient error, not "setup is unavailable here". */
const BROWSER_REFUSAL = 'is not available in the browser demo';

/**
 * Settings ▸ MIDI mappings ▸ Mackie Control (MCU): enable the surface and pick its in/out
 * port pair. The claimed ports are the surface's alone — they disappear from the keyboard,
 * transport and MIDI-learn pickers while enabled, and come back when it is turned off.
 */
export function McuSurfaceSection() {
  const [state, setState] = createSignal<McuSurfaceState | null>(null);
  const [ports, setPorts] = createSignal<MidiDevice[]>([]);
  const [outs, setOuts] = createSignal<MidiOutputs | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  /** The backend has no MCU commands (the browser preview's server): the section says so
   *  instead of offering an Enable click that can never complete setup. */
  const [unsupported, setUnsupported] = createSignal(false);
  /** Field edits staged but not confirmed by a save response yet: every patch merges onto
   *  the latest staged configuration, so an output chosen while an input's save is still in
   *  flight cannot send that input's pre-edit snapshot. */
  let staged: McuSurfaceConfig | null = null;
  /** Bumped on every save submission: a load that started before a save is stale when it
   *  lands after that save — its response must not replace the saved state. */
  let saveSeq = 0;
  /** Saves run one after another, in edit order; an older response never lands after a newer one. */
  let saving: Promise<unknown> = Promise.resolve();
  /** The connection status is read at a slow rate while the section is open: the input
   *  connects asynchronously after a save, and a device can be unplugged any time. */
  let poll: ReturnType<typeof setInterval> | undefined;

  const config = () => state()?.config ?? { enabled: false, input: null, output: null };
  const status = () => state()?.status;
  // a response replaces the shown state only while nothing is staged — an older load (or
  // an older save) must not wipe an edit the user just made
  const showState = (st: McuSurfaceState) => {
    if (!staged) setState(st);
  };
  const refresh = () => {
    const stamp = saveSeq;
    void be()
      .mcuGetConfig()
      .then(
        st => {
          if (stamp !== saveSeq) return; // a save was submitted since this load started: its response wins, this one predates it
          setUnsupported(false);
          showState(st);
        },
        e => {
          if (stamp !== saveSeq) return;
          if (String(e).includes(BROWSER_REFUSAL)) setUnsupported(true);
          else setError(String(e)); // a load error, not an unavailable setup: the controls stay
        },
      );
    void be().midiListDevices().then(setPorts).catch(() => {});
    void be().midiListOutputs().then(setOuts).catch(() => {});
  };
  const save = (patch: Partial<McuSurfaceConfig>) => {
    if (unsupported()) return;
    setError(null);
    staged = { ...(staged ?? config()), ...patch };
    const next = staged;
    saveSeq += 1; // invalidates loads started before this save
    saving = saving
      .then(() => be().mcuSetConfig(next))
      .then(st => {
        // the claim changed the surface port: refresh shared output pickers on EVERY
        // successful save, even if a newer edit is staged (a later save might fail)
        void refreshMidiOutputs().catch(() => {});
        // apply only while this save is still the newest: a newer staged edit owns the
        // display until its own response lands (in order, since saves serialize)
        if (staged === next) {
          staged = null;
          setState(st);
        }
      })
      .catch(e => {
        // the failed edit is discarded (only while it is still the latest one); newer
        // staged edits survive, and the poll keeps the status display current
        if (staged === next) staged = null;
        setError(String(e));
      });
  };
  const setOpen = (open: boolean) => {
    if (open) {
      refresh();
      poll = setInterval(refresh, 1000);
    } else if (poll) {
      clearInterval(poll);
      poll = undefined;
    }
  };
  onCleanup(() => poll && clearInterval(poll));
  // The claimed input is filtered out of `midiListDevices`, so keep an option for the
  // configured port in the select; append "(Not connected)" only when it is actually offline.
  const inputFor = (id: string | null) => ports().find(d => d.id === id) ?? null;
  const displayedInput = () => config().input?.id ?? '';
  const inputNeedsOption = () => !!config().input && !inputFor(displayedInput());
  const inputOptionLabel = () => {
    const name = config().input?.name ?? '';
    return status()?.enabled && !status()?.inputConnected ? `${name} (${t('d.mcu.disconnected')})` : name;
  };
  const outputOptionLabel = () => {
    const name = config().output ?? '';
    return status()?.enabled && !status()?.outputConnected ? `${name} (${t('d.mcu.disconnected')})` : name;
  };
  const statusText = () => {
    const st = status();
    if (!st?.enabled) return t('d.mcu.disconnected');
    const parts = [
      st.inputConnected ? t('d.mcu.input') : null,
      st.outputConnected ? t('d.mcu.output') : null,
    ].filter(Boolean);
    return parts.length ? `${t('d.mcu.connected')}: ${parts.join(', ')}` : t('d.mcu.disconnected');
  };
  const disabled = () => unsupported() || !config().enabled;

  return <details class="mt-section" onToggle={e => setOpen(e.currentTarget.open)}>
    <summary>{t('d.mcu.title')} <span>· {t('d.mcu.global')}</span></summary>
    <div class="mt-controls">
      <label class="mt-row">
        <span>{t('d.mcu.enable')}</span>
        <input
          type="checkbox"
          checked={config().enabled}
          disabled={unsupported()}
          onChange={e => save({ enabled: e.currentTarget.checked })}
        />
      </label>
      <div class="mt-row">
        <label>{t('d.mcu.input')}
          <select
            class="sel mt-port"
            value={displayedInput()}
            disabled={disabled()}
            onFocus={refresh}
            onChange={e => {
              const id = e.currentTarget.value || null;
              save({ input: id ? ports().find(d => d.id === id) ?? config().input : null });
            }}
          >
            <option value="">{t('d.mcu.pick')}</option>
            <Show when={inputNeedsOption()}><option value={displayedInput()}>{inputOptionLabel()}</option></Show>
            <For each={ports()}>{d => <option value={d.id}>{d.name}</option>}</For>
          </select>
        </label>
        <label>{t('d.mcu.output')}
          <select
            class="sel mt-port"
            value={config().output ?? ''}
            disabled={disabled()}
            onFocus={refresh}
            onChange={e => save({ output: e.currentTarget.value || null })}
          >
            <option value="">{t('d.mcu.pick')}</option>
            <Show when={config().output && !outs()?.devices.some(d => d.name === config().output)}>
              <option value={config().output!}>{outputOptionLabel()}</option>
            </Show>
            <For each={outs()?.devices ?? []}>{d => <option value={d.name}>{d.name}</option>}</For>
          </select>
        </label>
      </div>
      <Show when={unsupported()}>
        <div class="mt-status" role="status">{t('d.mcu.unsupported')}</div>
      </Show>
      <Show when={error()}>
        <div class="mt-error" role="alert">{error()}</div>
      </Show>
      <div class="mt-status" role="status">{statusText()}</div>
      <div class="mt-hint">{t('d.mcu.hint')}</div>
    </div>
  </details>;
}
