// The search-first picker window that "Add effect" (FxPicker.tsx) and "Plugin picker"
// (InstrumentPicker.tsx) share: Suggested tiles, everything of Synkopa's own in category columns,
// the installed plugins (or both in one common list), one ranked list while you type and a preset column for the focused entry.
// It owns the layout, the keyboard and the pointer; a picker passes what it lists and what adding does.
import type { JSX } from '@solidjs/web';
import { createMemo, For, Show } from 'solid-js';
import { isWebDemo } from '../api/backend';
import type { CommunityDescriptor, Id, PluginInfo } from '../api/types';
import { t as tr } from '../lib/i18n';
import { createSignal, effect, onCleanup, onMount } from '../lib/reactive';
import { openPluginStore } from '../state/pluginStore';
import { ensurePluginScan, pluginScan, runPluginScan } from '../state/pluginScan';
import { pluginThumb } from '../state/pluginThumbs';
import { Icon } from '../ui/icons';
import { modal } from '../ui/modal';

/** A row or tile. `preset`: a search hit that is one preset of the entry. */
export interface PickEntry { key: string; name: string; desc: string; plugin?: PluginInfo; community?: CommunityDescriptor; preset?: number; presetName?: string }
export interface PickPreset { name: string; group?: string }

export interface PickerSource<E extends PickEntry> {
  /** The window's name, the search field's prompt and the heading over everything it lists: over the
   *  category columns, or over one common list when there are no groups. */
  label: string; search: string; all: string; noPlugins: string;
  /** What the choice goes to, beside the search field. */
  dest: JSX.Element;
  /** What Suggested is based on ("vocals"). */
  context?: () => string;
  suggested: () => { e: E; why: string; pinned: boolean }[];
  groups: () => { label: string; items: E[] }[];
  community?: () => E[];
  /** The long list: the scanned plugins, or in a common list everything. */
  plugins: () => E[];
  /** Everything that matches a (non-empty) search, best first. */
  results: (q: string) => E[];
  presets: (e: E) => readonly PickPreset[];
  /** Heads the preset column when it lists something else than presets. */
  choices?: (e: E) => string | undefined;
  icon: (e: E, size: number) => JSX.Element;
  /** The quiet text beside a search result, and beside a plugin in its list. */
  tag: (e: E) => string; pluginTag: (e: E) => string;
  tip: (e: E) => string;
  /** Said in the preset column of an entry without presets. */
  note: (e: E) => string;
  uses: (e: E) => number;
  pinned: (e: E) => boolean;
  pin: (e: E) => void;
  add: (e: E, preset?: number, target?: Id) => void;
  store: 'effect' | 'instrument';
  /** Where entries can be dragged to, for a picker that takes drops. */
  drop?: { at: (x: number, y: number) => Id | null; name: (id: Id) => string; can: (e: E) => boolean };
  /** The control that gets the focus back, when it is not the one that has it now. */
  opener?: () => HTMLElement | undefined;
  close: () => void;
}

const W = 880, H = 560;

export function PickerDialog<E extends PickEntry>(p: PickerSource<E>) {
  const [q, setQ] = createSignal('');
  const [focus, setFocus] = createSignal(0);
  const [presetFocus, setPresetFocus] = createSignal(-1); // -1: the list has the keyboard
  let input!: HTMLInputElement, list!: HTMLDivElement, side: HTMLElement | undefined;
  onMount(() => { ensurePluginScan(); setTimeout(() => input?.focus(), 0); });
  const community = () => p.community?.() ?? [];
  const results = createMemo<E[]>(() => { const s = q().trim(); return s ? p.results(s) : []; });
  /** Why a plugin format is missing on this machine (LV2 without liblilv), shown above the plugin list. */
  const unavailable = () => Object.values(pluginScan()?.unavailable ?? {}).filter((s): s is string => !!s);

  /** Every focusable position, in reading order. */
  const items = createMemo<{ e: E }[]>(() => q().trim() ? results().map(e => ({ e })) : [
    ...p.suggested(),
    ...p.groups().flatMap(g => g.items.map(e => ({ e }))),
    ...community().map(e => ({ e })),
    ...p.plugins().map(e => ({ e })),
  ]);
  const base = {
    groups: () => p.suggested().length,
    community: () => p.suggested().length + p.groups().reduce((n, g) => n + g.items.length, 0),
    plugins: () => p.suggested().length + p.groups().reduce((n, g) => n + g.items.length, 0) + community().length,
  };
  effect(() => { q(); setFocus(0); setPresetFocus(-1); });
  const cur = () => items()[Math.min(focus(), items().length - 1)]?.e;
  const curPresets = () => { const e = cur(); return e ? p.presets(e) : []; };

  const addItem = (i: number) => { const e = items()[i]?.e; if (e) p.add(e, e.preset); };

  // ---- keyboard: arrows move by what is on screen (tiles, columns, rows)
  const rect = (i: number) => list?.querySelector(`[data-i="${i}"]`)?.getBoundingClientRect();
  const step = (dx: number, dy: number) => {
    const r = rect(focus()); if (!r) return focus();
    const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    let best = focus(), bestD = Infinity;
    for (let i = 0; i < items().length; i++) {
      if (i === focus()) continue;
      const t = rect(i); if (!t) continue;
      const tx = t.left + t.width / 2, ty = t.top + t.height / 2;
      const along = dx ? (tx - cx) * dx : (ty - cy) * dy;
      if (along < 4) continue;
      const d = along + 3 * (dx ? Math.abs(ty - cy) : Math.abs(tx - cx));
      if (d < bestD) { bestD = d; best = i; }
    }
    return best;
  };
  const keep = (i: number) => { setFocus(i); queueMicrotask(() => list?.querySelector(`[data-i="${i}"]`)?.scrollIntoView({ block: 'nearest' })); };
  const keepPreset = (i: number) => { setPresetFocus(i); queueMicrotask(() => side?.querySelectorAll('.fxp-pi')[i]?.scrollIntoView({ block: 'nearest' })); };
  const onKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    const n = items().length;
    if (e.key === 'Escape') { e.preventDefault(); if (presetFocus() >= 0) return setPresetFocus(-1); if (q()) return setQ(''); return p.close(); }
    // Alt+1…6: add a suggestion without moving to it
    if (e.altKey && /^Digit[1-9]$/.test(e.code) && !q().trim()) {
      const i = Number(e.code.slice(5)) - 1;
      if (i < p.suggested().length) { e.preventDefault(); addItem(i); }
      return;
    }
    // Alt+P: pin or unpin the focused effect (right-click does the same)
    if (e.altKey && e.code === 'KeyP') { e.preventDefault(); return pin(cur()); }
    if (presetFocus() >= 0) {
      const np = curPresets().length;
      if (e.key === 'ArrowDown') { e.preventDefault(); keepPreset(Math.min(np - 1, presetFocus() + 1)); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); keepPreset(Math.max(0, presetFocus() - 1)); }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); setPresetFocus(-1); }
      else if (e.key === 'Enter') { e.preventDefault(); p.add(cur()!, presetFocus()); }
      return;
    }
    if (!n) return;
    if (e.key === 'ArrowRight') {
      if (q() && input.selectionStart !== input.value.length) return; // moving the caret in the search text
      e.preventDefault();
      const next = step(1, 0);
      // nothing further right: step into the preset column
      if (next === focus() && curPresets().length) return keepPreset(Math.max(0, cur()?.preset ?? 0));
      keep(next);
    } else if (e.key === 'ArrowLeft') {
      if (q() && input.selectionStart !== 0) return;
      e.preventDefault(); keep(step(-1, 0));
    } else if (e.key === 'ArrowDown') { e.preventDefault(); keep(step(0, 1)); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); keep(step(0, -1)); }
    else if (e.key === 'Enter') {
      e.preventDefault();
      if (e.shiftKey && curPresets().length) keepPreset(Math.max(0, cur()?.preset ?? 0)); else addItem(focus());
    } else if (e.key === 'Tab') e.preventDefault(); // focus stays in the search field
  };

  // ---- drag a row onto a mixer strip / the effect rack
  const [drag, setDrag] = createSignal<{ e: E; x: number; y: number; over: Id | null } | null>(null);
  const down = (ev: PointerEvent, i: number) => {
    if (ev.button !== 0) return;
    const e = items()[i].e;
    setFocus(i); setPresetFocus(-1);
    const x0 = ev.clientX, y0 = ev.clientY;
    let dragging = false, moved = false;
    const mv = (m: PointerEvent) => {
      if (!dragging && Math.hypot(m.clientX - x0, m.clientY - y0) < 6) return;
      moved = true;
      if (!p.drop?.can(e)) return;
      dragging = true;
      setDrag({ e, x: m.clientX, y: m.clientY, over: p.drop.at(m.clientX, m.clientY) });
    };
    const up = (u: PointerEvent) => {
      window.removeEventListener('pointermove', mv); window.removeEventListener('pointerup', up);
      // find the drop target while the picker is still click-through, then end the drag
      const target = dragging ? p.drop!.at(u.clientX, u.clientY) : null;
      setDrag(null);
      if (!dragging) {
        // pressed, then moved off the row: a change of mind, as on any button
        const on = !moved || (document.elementFromPoint(u.clientX, u.clientY)?.closest('[data-i]') as HTMLElement | null)?.dataset.i === String(i);
        if (on) p.add(e, e.preset);
        return;
      }
      if (target != null) p.add(e, e.preset, target);
    };
    window.addEventListener('pointermove', mv); window.addEventListener('pointerup', up);
  };
  onCleanup(() => setDrag(null));
  const pin = (e: E | undefined) => { if (e) p.pin(e); };

  // centred over the app, like the command palette: wherever it was opened from it is in the same
  // place and never cut by a window edge
  const pos = () => {
    const vw = window.innerWidth, vh = window.innerHeight, m = 12;
    const w = Math.min(W, vw - 2 * m), h = Math.min(H, vh - 2 * m);
    return { left: (vw - w) / 2, top: Math.max(m, (vh - h) / 2.4), w, h };
  };

  /** The row under the pointer gets the focus. While the pointer travels right, towards the preset
   *  column, the rows it only crosses do not: the presets it is going to stay there. */
  let aiming = 0;
  onCleanup(() => clearTimeout(aiming));
  const aim = (ev: PointerEvent, i: number) => {
    clearTimeout(aiming);
    const take = () => { if (presetFocus() < 0 && focus() !== i) setFocus(i); };
    if (ev.movementX > Math.abs(ev.movementY)) aiming = window.setTimeout(take, 120);
    else take();
  };

  /** The props every focusable row and tile shares. */
  const row = (i: number, e: E) => ({
    'data-i': i,
    title: p.tip(e),
    onPointerDown: (ev: PointerEvent) => down(ev, i),
    // a move, not an enter: a pointer that only rests where the window opens or a list scrolls picks nothing
    onPointerMove: (ev: PointerEvent) => aim(ev, i),
    onContextMenu: (ev: MouseEvent) => { ev.preventDefault(); pin(e); },
  });

  return (
    <div class="fxpick-veil" style={{ 'pointer-events': drag() ? 'none' : 'auto' }} onPointerDown={p.close}>
      <div class="fxpick" aria-label={p.label} ref={el => modal(el, { close: p.close }, p.opener?.())} style={{ left: pos().left + 'px', top: pos().top + 'px', width: pos().w + 'px', height: pos().h + 'px', 'pointer-events': drag() ? 'none' : 'auto', opacity: drag() ? 0.35 : 1 }}
        onPointerDown={e => e.stopPropagation()}>
        <div class="fxp-hd">
          <span class="fxp-search">
            <Icon d="M10.5 18a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15z M21 21l-5.2-5.2" size={14} />
            <input ref={input} data-autofocus placeholder={p.search} value={q()} onInput={e => setQ(e.currentTarget.value)} onKeyDown={onKey} spellcheck="false" aria-label={p.search} />
            <Show when={q()}><button class="fxp-clear" title={tr('c.picker.clear')} onClick={() => { setQ(''); input.focus(); }}>×</button></Show>
          </span>
          <span class="fxp-dest">{p.dest}</span>
          <button class="fxp-x" onClick={p.close} title={tr('c.fx.close')}>×</button>
        </div>
        <div class="fxp-body">
          <div class="fxp-main" ref={list}>
            <Show when={q().trim()} fallback={
              <>
                <Show when={p.suggested().length}>
                  <div class="fxp-h">{tr('c.picker.suggested')}<Show when={p.context?.()}><span> · {p.context!()}</span></Show></div>
                  <div class="fxp-sug">
                    <For each={p.suggested()}>
                      {(it, i) => (
                        <div class={['fxp-s', { focus: focus() === i() && presetFocus() < 0 }]} {...row(i(), it.e)}>
                          <Show when={i() < 9}><span class="fxp-k">{i() + 1}</span></Show>
                          {p.icon(it.e, 34)}
                          <span class="fxp-sn ell">{it.e.name}</span>
                          <span class={['fxp-why ell', { pin: it.pinned }]}>{it.why}</span>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
                <Show when={p.groups().length}>
                <div class="fxp-h">{p.all}</div>
                <div class="fxp-cols">
                  <For each={p.groups()}>
                    {(g, gi) => (
                      <div class="fxp-grp">
                        <div class="fxp-gn">{g.label}</div>
                        <For each={g.items}>
                          {(e, j) => {
                            const i = () => base.groups() + p.groups().slice(0, gi()).reduce((n, x) => n + x.items.length, 0) + j();
                            return (
                              <div class={['fxp-li', { focus: focus() === i() && presetFocus() < 0 }]} {...row(i(), e)}>
                                {p.icon(e, 18)}<span class="ell">{e.name}</span>
                                <Show when={p.pinned(e)}><PinMark /></Show>
                              </div>
                            );
                          }}
                        </For>
                      </div>
                    )}
                  </For>
                </div>
                </Show>
                <Show when={p.community?.().length}>
                  <div class="fxp-h">
                    {tr('d.store.community.heading')}<span> · {community().length}</span>
                  </div>
                  <div class="fxp-plugs">
                    <For each={community()}>
                      {(e, j) => (
                        <div class={['fxp-li', { focus: focus() === base.community() + j() && presetFocus() < 0 }]} {...row(base.community() + j(), e)} data-fxp-community={e.community!.manifest.id}>
                          {p.icon(e, 18)}<span class="ell">{e.name}</span>
                          <span class="fxp-ctx ell">{e.community!.manifest.author} · v{e.community!.manifest.version}</span>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
                <div class="fxp-h">
                  {p.groups().length ? tr('c.picker.cat.vst') : p.all}<Show when={pluginScan()}><span> · {p.plugins().length}</span></Show>
                  <span class="grow" />
                  <Show when={!isWebDemo()}>
                    <button class="fxp-link" title={tr('d.store.menuTip')} onClick={() => openPluginStore(p.store)} data-fxp-store>{tr('d.store.getFree')}</button>
                    <button class="fxp-link" disabled={!pluginScan()} title={tr('d.set.rescan.tip')} onClick={() => void runPluginScan(true)}>{tr('d.set.rescan')}</button>
                  </Show>
                </div>
                <For each={unavailable()}>{s => <div class="fxp-note" title={s}>{s}</div>}</For>
                <Show when={p.plugins().length}>
                  <div class="fxp-plugs">
                    <For each={p.plugins()}>
                      {(e, j) => (
                        <div class={['fxp-li', { focus: focus() === base.plugins() + j() && presetFocus() < 0, off: !!e.plugin?.unsupported }]} {...row(base.plugins() + j(), e)}>
                          {p.icon(e, 18)}<span class="ell">{e.name}</span>
                          <Show when={p.pinned(e)}><PinMark /></Show>
                          <span class="fxp-ctx ell">{p.pluginTag(e)}</span>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
                <Show when={pluginScan()} fallback={<div class="fxp-note">{tr('c.picker.scanning')}</div>}>
                  <Show when={!p.plugins().some(e => e.plugin)}><div class="fxp-note">{p.noPlugins}</div></Show>
                </Show>
              </>
            }>
              <For each={results()} fallback={<div class="fxp-empty">{tr('c.picker.noMatch')}</div>}>
                {(e, i) => (
                  <div class={['fxp-row', { focus: focus() === i() && presetFocus() < 0, off: !!e.plugin?.unsupported }]} {...row(i(), e)}>
                    {p.icon(e, 22)}
                    <Show when={e.presetName != null} fallback={<span class="fxp-rn ell">{e.name}</span>}>
                      <span class="fxp-rn ell"><span class="fxp-of">{e.name} ›</span> {e.presetName}</span>
                    </Show>
                    <span class="fxp-ctx ell">{e.presetName != null ? tr('c.picker.preset') : p.tag(e)}</span>
                    <Show when={p.pinned(e)}><PinMark /></Show>
                    <span class="grow" />
                    <Show when={e.presetName == null && p.uses(e) >= 2}>
                      <span class="fxp-ctx">{tr('c.picker.why.often', { n: p.uses(e) })}</span>
                    </Show>
                  </div>
                )}
              </For>
            </Show>
          </div>
          <aside class="fxp-presets" ref={side} onPointerEnter={() => clearTimeout(aiming)}>
            <Show when={cur()} fallback={<div class="fxp-empty">—</div>}>
              {e => (
                <>
                  <div class="fxp-ph">
                    {p.icon(e(), 22)}
                    <span class="ell">{e().name}</span>
                  </div>
                  <Show when={e().plugin}>{pl => <PluginThumb plugin={pl()} />}</Show>
                  <Show when={curPresets().length} fallback={<div class="fxp-note">{p.note(e())}</div>}>
                    <div class="fxp-plabel">{p.choices?.(e()) ?? tr('c.picker.addWithPreset')}</div>
                    <For each={curPresets()}>
                      {(it, pi) => (
                        <>
                          <Show when={it.group && it.group !== curPresets()[pi() - 1]?.group}><div class="fxp-gn">{it.group}</div></Show>
                          <button class={['fxp-pi', { focus: presetFocus() === pi(), hit: presetFocus() < 0 && e().preset === pi() }]} onClick={() => p.add(e(), pi())} onPointerEnter={() => setPresetFocus(pi())} onPointerLeave={() => setPresetFocus(-1)}>
                            <span class="ell">{it.name}</span>{pi() === 0 && <span class="fxp-def">{tr('c.picker.default')}</span>}
                          </button>
                        </>
                      )}
                    </For>
                  </Show>
                </>
              )}
            </Show>
          </aside>
        </div>
        <div class="fxp-ft">
          <Show when={!q().trim() && p.suggested().length}><span><kbd>Alt</kbd>+<kbd>1</kbd><Show when={p.suggested().length > 1}>…<kbd>{Math.min(9, p.suggested().length)}</kbd></Show> {tr('c.picker.kSuggest')}</span></Show>
          <span><kbd>↑↓←→</kbd> {tr('c.picker.kSelect')}</span><span><kbd>Enter</kbd> {tr('c.picker.kAdd')}</span><span><kbd>⇧ Enter</kbd> {tr('c.picker.kPresets')}</span>
          <span class="grow" /><span><kbd>Alt</kbd>+<kbd>P</kbd> / {tr('c.picker.kPin')}</span>
        </div>
      </div>
      <Show when={drag()}>
        {d => (
          <div class="fxp-ghost" style={{ left: d().x + 12 + 'px', top: d().y + 8 + 'px' }}>
            {p.icon(d().e, 20)}
            <span>{d().e.presetName != null ? d().e.name + ' › ' + d().e.presetName : d().e.name}</span>
            <span class="to">{d().over != null ? '→ ' + (p.drop?.name(d().over!) ?? '') : tr('c.picker.dropHere')}</span>
          </div>
        )}
      </Show>
    </div>
  );
}

/** Marks an effect pinned to Suggested. */
function PinMark() {
  return <span class="fxp-pin" title={tr('c.picker.why.pinned')}><Icon d="M9 4h6l-1 5 3 3v2H7v-2l3-3z M12 14v6" size={11} /></span>;
}

/** The plugin's own picture (VST3 only), big enough to recognize; nothing when it has none. */
function PluginThumb(p: { plugin: PluginInfo }) {
  const [src, setSrc] = createSignal<string | null>(null);
  effect(() => {
    const pl = p.plugin;
    setSrc(null);
    let live = true;
    void pluginThumb(pl).then(v => { if (live) setSrc(v); });
    onCleanup(() => { live = false; });
  });
  return <Show when={src()}>{u => <img class="fxp-thumb" src={u()} alt="" onError={() => setSrc(null)} />}</Show>;
}
