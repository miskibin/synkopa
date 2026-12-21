import { For, Show } from 'solid-js';
import { be } from '../api/backend';
import type { McuSurfaceConfig, McuSurfaceState, MidiDevice, MidiOutputs } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal } from '../lib/reactive';

/**
 * Settings ▸ MIDI mappings ▸ Mackie Control (MCU): enable the surface and pick its in/out
 * port pair. The claimed ports are the surface's alone — they disappear from the keyboard,
 * transport and MIDI-learn pickers while enabled, and come back when it is turned off.
 */
export function McuSurfaceSection() {
  const [state, setState] = createSignal<McuSurfaceState | null>(null);
  const [ports, setPorts] = createSignal<MidiDevice[]>([]);
  const [outs, setOuts] = createSignal<MidiOutputs | null>(null);

  const refresh = () => {
    void be().mcuGetConfig().then(setState).catch(() => {});
    void be().midiListDevices().then(setPorts).catch(() => {});
    void be().midiListOutputs().then(setOuts).catch(() => {});
  };
  const save = (next: McuSurfaceConfig) => {
    void be().mcuSetConfig(next).then(setState).catch(() => {});
  };
  const config = () => state()?.config ?? { enabled: false, input: null, output: null };
  const status = () => state()?.status;
  // a chosen-but-absent port stays in its select (it reopens when the device returns)
  const inputFor = (id: string | null) => ports().find(d => d.id === id) ?? null;
  const displayedInput = () => config().input?.id ?? '';
  const inputAbsent = () => !!config().input && !inputFor(displayedInput());

  return <details class="mt-section" onToggle={e => e.currentTarget.open && refresh()}>
    <summary>{t('d.mcu.title')} <span>· {t('d.mcu.global')}</span></summary>
    <div class="mt-controls">
      <label class="mt-row">
        <span>{t('d.mcu.enable')}</span>
        <input
          type="checkbox"
          checked={config().enabled}
          onChange={e => save({ ...config(), enabled: e.currentTarget.checked })}
        />
      </label>
      <div class="mt-row">
        <label>{t('d.mcu.input')}
          <select
            class="sel mt-port"
            value={displayedInput()}
            disabled={!config().enabled}
            onFocus={refresh}
            onChange={e => {
              const id = e.currentTarget.value || null;
              save({ ...config(), input: id ? ports().find(d => d.id === id) ?? config().input : null });
            }}
          >
            <option value="">{t('d.mcu.pick')}</option>
            <Show when={inputAbsent()}><option value={displayedInput()}>{config().input?.name}</option></Show>
            <For each={ports()}>{d => <option value={d.id}>{d.name}</option>}</For>
          </select>
        </label>
        <label>{t('d.mcu.output')}
          <select
            class="sel mt-port"
            value={config().output ?? ''}
            disabled={!config().enabled}
            onFocus={refresh}
            onChange={e => save({ ...config(), output: e.currentTarget.value || null })}
          >
            <option value="">{t('d.mcu.pick')}</option>
            <Show when={config().output && !outs()?.devices.some(d => d.name === config().output)}>
              <option value={config().output!}>{config().output}</option>
            </Show>
            <For each={outs()?.devices ?? []}>{d => <option value={d.name}>{d.name}</option>}</For>
          </select>
        </label>
      </div>
      <div class="mt-status" role="status">
        {status()?.enabled
          ? `${t('d.mcu.connected')}: ${[
              status()?.inputConnected ? t('d.mcu.input') : null,
              status()?.outputConnected ? t('d.mcu.output') : null,
            ].filter(Boolean).join(', ') || t('d.mcu.disconnected')}`
          : t('d.mcu.disconnected')}
      </div>
      <div class="mt-hint">{t('d.mcu.hint')}</div>
    </div>
  </details>;
}
