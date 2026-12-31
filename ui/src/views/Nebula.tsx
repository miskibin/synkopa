// View ▸ Find a sound… / Channel Rack + ▸ Find a sound… / Replace ▸ Find a sound…: Nebula (issue #569).
// Every factory sound on one map, placed by how it sounds (measured offline, ui/src/data/nebula.json),
// searchable by description and heard on the selected channel's own notes. State: state/nebula.ts.
import { createMemo, For, Show } from 'solid-js';
import { createSignal, effect, onCleanup, onMount } from '../lib/reactive';
import { t, tName } from '../lib/i18n';
import { ROLES, SOURCES, TRAITS, type NebSound, type Role, type Source, type Trait } from '../lib/nebulaSearch';
import { ROLE_PALETTES } from '../lib/color';
import {
  addSelected, cancelReplace, closeNebula, fallbackText, keysTaken, lostAutomation, NEB, nebOpener, replaceSelected, results, selectSound, setNebFavsOnly, setNebMode, setNebQuery,
  setNebRole, setNebSource, setNebView, soundById, soundName, stopAudition, toggleFav,
} from '../state/nebula';
import { midiStatus } from '../state/midi';
import { chanById, curPat } from '../state/pattern';
import { DeviceIcon } from '../ui/deviceIcons';
import { Glyph } from '../ui/Glyph';
import { APP_GLYPH, ROLE_GLYPH } from '../ui/menuIcons';
import { U } from '../state/ui';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';
import { themeVersion } from '../ui/theme';
import { useSize } from './patternShared';

/** A role's colour on the map and in the list: the app's own role families (Channel Rack colours). */
export const ROLE_COLOR: Record<Role, string> = {
  bass: ROLE_PALETTES.bass[0], keys: ROLE_PALETTES.piano[0], pad: ROLE_PALETTES.synth[0], pluck: ROLE_PALETTES.guitar[0], lead: ROLE_PALETTES.vocal[0],
  bell: ROLE_PALETTES.drums[3], orchestral: ROLE_PALETTES.drums[1], texture: ROLE_PALETTES.sample[0], fx: ROLE_PALETTES.bus[0],
};
const roleLabel = (r: Role) => t(`d.neb.r.${r}` as 'd.neb.r.bass');
const traitLabel = (x: string) => t(`d.neb.t.${x}` as 'd.neb.t.warm');
const srcLabel = (s: Source) => t(`d.neb.src.${s}` as 'd.neb.src.synth');
/** A sound's role as its coloured glyph. */
function RoleGlyph(p: { r: Role; size: number }) {
  return <span class="neb-role-ic" style={{ color: ROLE_COLOR[p.r] }}><Glyph g={ROLE_GLYPH[p.r]} size={p.size} /></span>;
}
/** Which instrument makes a sound: its own artwork, named on hover. */
function SrcIcon(p: { s: Source; size: number }) {
  return <span class="neb-src" role="img" title={srcLabel(p.s)} aria-label={srcLabel(p.s)}><DeviceIcon d={{ t: 'inst', kind: p.s }} size={p.size} /></span>;
}
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const trait = (s: NebSound, x: Trait) => (s.t ? s.t[TRAITS.indexOf(x)] : 0);
/** The traits a sound is most known for (score 70+), strongest first. */
const strongest = (s: NebSound, n = 4) => (s.t ? TRAITS.filter(x => trait(s, x) >= 70).sort((a, b) => trait(s, b) - trait(s, a)).slice(0, n) : []);

/** Whether a CSS hex colour is a light one (the cloud adds light on dark themes, tints on light ones). */
const isLight = (hex: string) => {
  const h = hex.replace('#', ''), full = h.length === 3 ? [...h].map(c => c + c).join('') : h;
  const n = parseInt(full.slice(0, 6), 16);
  return Number.isFinite(n) && ((n >> 16) & 255) * 0.3 + ((n >> 8) & 255) * 0.59 + (n & 255) * 0.11 > 140;
};
const GLOW = 64;
const glows = new Map<string, HTMLCanvasElement>();
/** A colour's soft round glow, drawn once: the cloud stamps hundreds of them per redraw. */
function glow(color: string): HTMLCanvasElement {
  let c = glows.get(color);
  if (!c) {
    c = document.createElement('canvas');
    c.width = c.height = GLOW * 2;
    const g = c.getContext('2d');
    if (g) {
      const grad = g.createRadialGradient(GLOW, GLOW, 0, GLOW, GLOW, GLOW);
      // eased stops: a straight ramp shows its edge
      for (const [at, a] of [[0, 'ff'], [0.2, 'b0'], [0.45, '4a'], [0.7, '14'], [1, '00']] as const) grad.addColorStop(at, color + a);
      g.fillStyle = grad; g.fillRect(0, 0, GLOW * 2, GLOW * 2);
    }
    glows.set(color, c);
  }
  return c;
}

/** `matching`: the sounds that pass the search and filters; null when nothing filters (all lit). */
function NebMap(props: { matching: Set<string> | null }) {
  let wrap!: HTMLDivElement, cv!: HTMLCanvasElement;
  const size = useSize(() => wrap);
  const [hover, setHover] = createSignal<string | null>(null);
  const placed = () => (NEB.data?.sounds ?? []).filter(s => s.x != null && s.y != null);
  // each axis fills its side (the generator spreads both over 0..1)
  const sx = () => size().w * 0.94, sy = () => size().h * 0.9;
  const scale = () => Math.min(sx(), sy());
  const toScreen = (x: number, y: number) => {
    const v = NEB.view;
    return [(x - v.cx) * sx() * v.k + size().w / 2, (y - v.cy) * sy() * v.k + size().h / 2] as const;
  };
  const fromScreen = (px: number, py: number) => {
    const v = NEB.view;
    return [(px - size().w / 2) / (sx() * v.k) + v.cx, (py - size().h / 2) / (sy() * v.k) + v.cy] as const;
  };
  const nearest = (px: number, py: number) => {
    let best: string | null = null, d = 12 * 12;
    for (const s of placed()) {
      const [x, y] = toScreen(s.x!, s.y!);
      const e = (x - px) ** 2 + (y - py) ** 2;
      if (e < d) { d = e; best = s.id; }
    }
    return best;
  };
  const draw = () => {
    const { w, h } = size(); if (!w || !h || !cv) return;
    const dpr = window.devicePixelRatio || 1;
    // a notice above the map changes only its height: the backing store follows both sides
    if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) { cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr); }
    const g = cv.getContext('2d'); if (!g) return;
    const css = getComputedStyle(wrap);
    const fg = css.getPropertyValue('--fg-hi').trim() || '#fff', fg3 = css.getPropertyValue('--fg3').trim() || '#aaa', bg = css.getPropertyValue('--bg1').trim() || '#000';
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    const sans = css.getPropertyValue('--sans') || 'sans-serif', light = isLight(bg);
    const sel = soundById(NEB.sel), playing = NEB.status.kind === 'playing' ? NEB.status.id : null, over = hover();
    const near = new Set(sel?.nn?.map(n => n[0]) ?? []);
    const lit = (s: NebSound) => !props.matching || props.matching.has(s.id) || s.id === NEB.sel;
    const seen: { s: NebSound; x: number; y: number }[] = [];
    // the haze reaches past a sound's dot, so it is kept a little past the edges
    const haze = Math.min(110, Math.max(34, scale() * 0.1 * Math.sqrt(NEB.view.k)));
    for (const s of placed()) {
      const [x, y] = toScreen(s.x!, s.y!);
      if (x > -haze && y > -haze && x < w + haze && y < h + haze) seen.push({ s, x, y });
    }
    // the cloud: every sound adds its role's colour, so where alike sounds gather it is dense
    g.globalCompositeOperation = light ? 'source-over' : 'lighter';
    for (const { s, x, y } of seen) {
      g.globalAlpha = (light ? 0.13 : 0.19) * (lit(s) ? 1 : 0.12);
      g.drawImage(glow(ROLE_COLOR[s.role]), x - haze, y - haze, haze * 2, haze * 2);
    }
    g.globalAlpha = 1;
    g.globalCompositeOperation = 'source-over';
    if (sel?.x != null) {
      const [ax, ay] = toScreen(sel.x, sel.y!);
      g.lineWidth = 1.25;
      for (const id of near) {
        const o = soundById(id); if (o?.x == null) continue;
        const [x, y] = toScreen(o.x, o.y!);
        const line = g.createLinearGradient(ax, ay, x, y);
        line.addColorStop(0, ROLE_COLOR[sel.role]); line.addColorStop(1, ROLE_COLOR[o.role] + '55');
        g.strokeStyle = line;
        g.beginPath(); g.moveTo(ax, ay); g.lineTo(x, y); g.stroke();
      }
    }
    const grow = Math.min(1.7, Math.max(0.85, Math.sqrt(NEB.view.k)));
    for (const { s, x, y } of seen) {
      const on = lit(s), picked = s.id === NEB.sel, c = ROLE_COLOR[s.role];
      const r = (picked ? 5.5 : s.id === over ? 4.8 : near.has(s.id) ? 4.2 : 3.2) * grow;
      if (on) {
        g.globalAlpha = picked || s.id === over ? 0.9 : light ? 0.3 : 0.5;
        const halo = r * (picked ? 5 : 3);
        g.drawImage(glow(c), x - halo, y - halo, halo * 2, halo * 2);
      }
      g.globalAlpha = on ? 1 : 0.2;
      g.fillStyle = c; g.beginPath(); g.arc(x, y, r, 0, Math.PI * 2); g.fill();
      if (on && !light) { g.globalAlpha = 0.6; g.fillStyle = '#fff'; g.beginPath(); g.arc(x, y, r * 0.42, 0, Math.PI * 2); g.fill(); g.globalAlpha = 1; }
      if (NEB.favs.includes(s.id)) { g.strokeStyle = fg; g.lineWidth = 1; g.beginPath(); g.arc(x, y, r + 2.5, 0, Math.PI * 2); g.stroke(); }
      if (picked || s.id === playing) { g.strokeStyle = fg; g.lineWidth = 1.75; g.beginPath(); g.arc(x, y, r + 3.5, 0, Math.PI * 2); g.stroke(); }
    }
    g.globalAlpha = 1;
    g.textAlign = 'center'; g.textBaseline = 'middle'; g.lineJoin = 'round';
    // names last, the pointed and the picked sound's first: a region's label that would cover another is left out
    const taken: [number, number, number, number][] = [];
    const free = (x: number, y: number, hw: number, hh: number) => !taken.some(([a, b, c, d]) => Math.abs(a - x) < c + hw && Math.abs(b - y) < d + hh);
    g.font = `600 12px ${sans}`;
    for (const id of new Set([over, NEB.sel])) {
      const s = soundById(id); if (s?.x == null) continue;
      const name = soundName(s), hw = g.measureText(name).width / 2 + 9;
      const [px, py] = toScreen(s.x, s.y!);
      // kept inside the map: a sound at its edge still shows its whole name
      const x = Math.min(w - hw - 4, Math.max(hw + 4, px)), y = py < 40 ? py + 25 : py - 25;
      if (!free(x, y, hw, 11)) continue;
      taken.push([x, y, hw, 11]);
      g.globalAlpha = 0.9; g.fillStyle = bg; g.beginPath(); g.roundRect(x - hw, y - 11, hw * 2, 22, 11); g.fill();
      g.globalAlpha = 1; g.strokeStyle = ROLE_COLOR[s.role]; g.lineWidth = 1; g.stroke();
      g.fillStyle = fg; g.fillText(name, x, y + 0.5);
    }
    g.font = `600 11px ${sans}`;
    for (const r of NEB.data?.regions ?? []) {
      const label = cap(t('d.neb.region', { trait: traitLabel(r.trait), role: roleLabel(r.role).toLowerCase() }));
      const [x, cy] = toScreen(r.x, r.y), y = cy - r.r * scale() * NEB.view.k * 0.45, hw = g.measureText(label).width / 2 + 4;
      if (!free(x, y, hw, 9)) continue;
      taken.push([x, y, hw, 9]);
      g.lineWidth = 4; g.strokeStyle = bg; g.globalAlpha = 0.75; g.strokeText(label, x, y);
      g.globalAlpha = 1; g.fillStyle = fg3; g.fillText(label, x, y);
    }
  };
  let raf = 0;
  const redraw = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(draw); };
  effect(() => {
    // everything the picture depends on
    void [size(), themeVersion(), NEB.view.cx, NEB.view.cy, NEB.view.k, NEB.sel, NEB.favs.length, NEB.status.kind, hover(), props.matching, NEB.data];
    redraw();
  });
  onCleanup(() => cancelAnimationFrame(raf));
  let drag: { x: number; y: number; cx: number; cy: number; moved: boolean } | null = null;
  const local = (e: PointerEvent | WheelEvent | MouseEvent) => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top] as const; };
  const onDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    cv.setPointerCapture?.(e.pointerId);
    drag = { x: e.clientX, y: e.clientY, cx: NEB.view.cx, cy: NEB.view.cy, moved: false };
  };
  const onMove = (e: PointerEvent) => {
    if (drag) {
      const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
      if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
      if (drag.moved) setNebView({ ...NEB.view, cx: drag.cx - dx / (sx() * NEB.view.k), cy: drag.cy - dy / (sy() * NEB.view.k) });
      return;
    }
    const [x, y] = local(e);
    setHover(nearest(x, y));
  };
  const onUp = (e: PointerEvent) => {
    const d = drag; drag = null;
    if (!d || d.moved) return;
    const [x, y] = local(e);
    const id = nearest(x, y);
    if (id) selectSound(id);
  };
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    const [px, py] = local(e);
    const [mx, my] = fromScreen(px, py);
    const k = Math.min(12, Math.max(0.6, NEB.view.k * Math.exp(-e.deltaY * 0.0015)));
    // zoom around the pointer: the point under it stays put
    setNebView({ k, cx: mx - (px - size().w / 2) / (sx() * k), cy: my - (py - size().h / 2) / (sy() * k) });
  };
  onMount(() => cv.addEventListener('wheel', onWheel, { passive: false }));
  onCleanup(() => cv?.removeEventListener('wheel', onWheel));
  return (
    <div class="neb-map" ref={wrap} data-neb-map>
      <canvas ref={cv} role="img" aria-label={t('d.neb.mapLabel', { n: placed().length })} title={t('d.neb.mapLabel', { n: placed().length })}
        style={{ width: size().w + 'px', height: size().h + 'px', cursor: hover() ? 'pointer' : 'grab' }}
        onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp} onPointerLeave={() => setHover(null)}
        onDblClick={() => setNebView({ cx: 0.5, cy: 0.5, k: 1 })} />
      <div class="neb-map-tools">
        <button class="smallbtn" onClick={() => setNebView({ cx: 0.5, cy: 0.5, k: 1 })} data-neb-fit>{t('d.neb.fit')}</button>
        <Show when={NEB.sel}><button class="smallbtn" onClick={() => { stopAudition(); selectSound(null); }} data-neb-clear>{t('d.neb.clear')}</button></Show>
      </div>
    </div>
  );
}

function Detail(props: { s: NebSound; matched: string[] }) {
  const s = () => props.s;
  const fav = () => NEB.favs.includes(s().id);
  const chips = () => {
    const m = props.matched.filter(x => x.startsWith('trait:')).map(x => x.slice(6));
    return [...new Set([...m, ...strongest(s())])].slice(0, 6).map(x => ({ x, hit: m.includes(x) }));
  };
  return (
    <div class="neb-detail" data-neb-detail={s().id}>
      <div class="neb-dtitle">
        <SrcIcon s={s().src} size={30} />
        <span class="neb-dname sel-text">{soundName(s())}</span>
        <button class={['neb-fav', { on: fav() }]} aria-pressed={fav() ? 'true' : 'false'} title={fav() ? t('d.neb.favRemove') : t('d.neb.favAdd')} aria-label={fav() ? t('d.neb.favRemove') : t('d.neb.favAdd')} onClick={() => toggleFav(s().id)} data-neb-fav>★</button>
      </div>
      <div class="neb-dsub">{srcLabel(s().src)} · {tName(s().cat)} · {roleLabel(s().role)}<For each={s().roles ?? []}>{r => <span> · {roleLabel(r)}</span>}</For></div>
      <Show when={NEB.keys === s().id ? midiStatus()?.connected : null}>
        {d => <div class="neb-midi" data-neb-midi><Glyph g={APP_GLYPH.shortcuts} size={13} /><span class="ell" title={d().name}>{t('d.neb.midi', { device: d().name })}</span></div>}
      </Show>
      <Show when={props.matched.length}><div class="neb-dlabel">{t('d.neb.matched')}</div></Show>
      <div class="neb-chips">
        <For each={chips()}>{c => <span class={['neb-chip', { hit: c.hit }]} data-neb-trait={c.x}>{traitLabel(c.x)}</span>}</For>
        <For each={props.matched.filter(x => x.startsWith('role:'))}>{r => <span class="neb-chip hit" data-neb-role-hit={r.slice(5)}>{roleLabel(r.slice(5) as Role)}</span>}</For>
      </div>
      <Show when={s().f} fallback={<p class="neb-flag">{s().flag === 'unmeasured' ? t('d.neb.unmeasured') : t('d.neb.flagged', { why: s().flag ?? '?' })}</p>}>
        {f => <p class="neb-measured mono">{t('d.neb.measured', { a: Math.max(1, Math.round(f().attack * 1000)), r: f().ring.toFixed(1), c: Math.round(f().centroid) })}</p>}
      </Show>
      <Show when={s().nn?.length}>
        <div class="neb-dlabel">{t('d.neb.near')}</div>
        <div class="neb-near">
          <For each={(s().nn ?? []).map(n => n[0])}>
            {id => {
              const o = () => soundById(id);
              return (
                <Show when={o()}>
                  {n => (
                    <button class="neb-near-row" onClick={() => selectSound(id)} data-neb-near={id}>
                      <RoleGlyph r={n().role} size={12} />
                      <span class="ell">{soundName(n())}</span>
                      <SrcIcon s={n().src} size={18} />
                    </button>
                  )}
                </Show>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}

export function Nebula() {
  effect(() => { if (U.playing || U.patPlaying) keysTaken(); });
  const res = createMemo(() => (NEB.open ? results() : { hits: [], unknown: [] }));
  // a search with no result dims the whole map, as it empties the list
  const matching = createMemo(() => (NEB.q.trim() || NEB.role || NEB.src !== 'all' || NEB.favsOnly ? new Set(res().hits.map(h => h.s.id)) : null));
  const hitOf = (id: string | null) => res().hits.find(h => h.s.id === id);
  const sel = () => soundById(NEB.sel);
  const target = () => chanById(NEB.target ?? -1);
  const status = () => {
    const st = NEB.status;
    if (st.kind === 'idle') return t('d.neb.idle');
    const s = soundById(st.id), name = s ? soundName(s) : '';
    if (st.kind === 'rendering') return t('d.neb.rendering', { name });
    if (st.kind === 'error') return st.msg;
    if (st.r.silent) return t('d.neb.silent', { name });
    const what = st.r.fallback ? fallbackText(st.r.fallback) : st.r.mode === 'pattern' ? t('d.neb.on', { n: st.r.notes, channel: target()?.name ?? '', pattern: curPat()?.name ?? '' }) : t('d.neb.onNote');
    return `${st.r.cached ? t('d.neb.cached', { name }) : t('d.neb.ready', { name, ms: st.ms })} · ${what}`;
  };
  const move = (d: number) => {
    const l = res().hits; if (!l.length) return;
    const i = l.findIndex(h => h.s.id === NEB.sel);
    const next = l[Math.max(0, Math.min(l.length - 1, i < 0 ? 0 : i + d))].s.id;
    selectSound(next, true, true);
    document.querySelector(`[data-neb-row="${next.replace(/["\\]/g, '\\$&')}"]`)?.scrollIntoView({ block: 'nearest' });
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); move(1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1); }
    else if (e.key === 'Enter' && NEB.sel) { e.preventDefault(); selectSound(NEB.sel); }
  };
  const esc = () => (NEB.status.kind !== 'idle' ? stopAudition() : closeNebula());
  return (
    <Show when={NEB.open}>
      <DialogBoundary name={t('d.neb.title')} close={closeNebula}>
        <div class="overlay" onPointerDown={closeNebula}>
          <div class="dialog neb" aria-labelledby="neb-title" ref={el => modal(el, { close: esc }, nebOpener())} onPointerDown={e => e.stopPropagation()} data-nebula>
            <div class="neb-hd">
              <span id="neb-title" class="stems-title">{t('d.neb.title')}</span>
              <label class="neb-search">
                <Glyph g={APP_GLYPH.findSound} size={12} />
                <input class="pstore-q" type="search" placeholder={t('d.neb.search')} aria-label={t('d.neb.search')} title={t('d.neb.search')} value={NEB.q} data-autofocus data-neb-q
                  onInput={e => setNebQuery(e.currentTarget.value)} onKeyDown={keys} />
              </label>
              <div class="pstore-kinds" role="group" aria-label={t('d.neb.allSrc')}>
                <For each={SOURCES}>
                  {s => (
                    <button class={['pstore-kind neb-srcbtn', { on: NEB.src === s, off: NEB.src !== 'all' && NEB.src !== s }]} aria-pressed={NEB.src === s ? 'true' : 'false'}
                      title={srcLabel(s)} aria-label={srcLabel(s)} onClick={() => setNebSource(NEB.src === s ? 'all' : s)} data-neb-src={s}>
                      <DeviceIcon d={{ t: 'inst', kind: s }} size={20} />
                    </button>
                  )}
                </For>
              </div>
              <button class={['pstore-kind', 'neb-favs', { on: NEB.favsOnly }]} aria-pressed={NEB.favsOnly ? 'true' : 'false'} title={t('d.neb.favs')} aria-label={t('d.neb.favs')} onClick={() => setNebFavsOnly(!NEB.favsOnly)} data-neb-favs>★</button>
              <button class="stems-x" onClick={closeNebula} title={t('d.neb.close')} aria-label={t('d.neb.close')}>×</button>
            </div>
            <div class="neb-roles" role="tablist">
              <button role="tab" aria-selected={NEB.role == null ? 'true' : 'false'} class={['pstore-kind', { on: NEB.role == null }]} onClick={() => setNebRole(null)} data-neb-role="all">{t('d.neb.all')}</button>
              <For each={ROLES}>
                {r => (
                  <button role="tab" aria-selected={NEB.role === r ? 'true' : 'false'} class={['pstore-kind', { on: NEB.role === r }]} onClick={() => setNebRole(NEB.role === r ? null : r)} data-neb-role={r}>
                    <RoleGlyph r={r} size={12} />{roleLabel(r)}
                  </button>
                )}
              </For>
              <span class="neb-count mono" data-neb-count>{t('d.neb.count', { n: res().hits.length, total: NEB.sounds.length })}</span>
            </div>
            <Show when={res().unknown.length}><div class="neb-unknown" role="status" data-neb-unknown>{t('d.neb.unknown', { words: res().unknown.join(', ') })}</div></Show>
            <Show when={NEB.stale}><div class="pstore-offline" role="status" data-neb-stale title={NEB.stale!}>{t('d.neb.stale')}</div></Show>
            <div class={['neb-main', { stale: !!NEB.stale }]}>
              <Show when={!NEB.stale && NEB.data}><NebMap matching={matching()} /></Show>
              <div class="neb-side">
                <div class="neb-list" role="listbox" aria-label={t('d.neb.list')} tabindex={0} onKeyDown={keys} data-neb-list>
                  <For each={res().hits} fallback={<div class="pstore-none">{t('d.neb.noMatch')}</div>}>
                    {h => (
                      <div role="option" aria-selected={NEB.sel === h.s.id ? 'true' : 'false'} class={['neb-row', { on: NEB.sel === h.s.id }]} onClick={() => selectSound(h.s.id)} data-neb-row={h.s.id}>
                        <RoleGlyph r={h.s.role} size={13} />
                        <span class="neb-row-name ell">{soundName(h.s)}</span>
                        <Show when={NEB.favs.includes(h.s.id)}><span class="neb-star" aria-hidden="true">★</span></Show>
                        <SrcIcon s={h.s.src} size={20} />
                      </div>
                    )}
                  </For>
                </div>
                <Show when={sel()}>{s => <Detail s={s()} matched={hitOf(s().id)?.matched ?? []} />}</Show>
              </div>
            </div>
            <Show when={NEB.confirm}>
              <div class="neb-confirm" role="alert" data-neb-confirm>
                <span>{t('d.neb.autoWarn', { n: lostAutomation(), channel: target()?.name ?? '', name: sel() ? soundName(sel()!) : '' })}</span>
                <button class="smallbtn" onClick={cancelReplace}>{t('d.neb.cancel')}</button>
                <button class="smallbtn danger" onClick={() => replaceSelected(true)} data-neb-replace-anyway>{t('d.neb.replaceAnyway')}</button>
              </div>
            </Show>
            <div class="pstore-act neb-foot">
              <div class="pstore-kinds" role="radiogroup" title={t('d.neb.modeTip')}>
                <For each={['pattern', 'note'] as const}>
                  {m => <button role="radio" aria-checked={NEB.mode === m ? 'true' : 'false'} class={['pstore-kind', { on: NEB.mode === m }]} onClick={() => setNebMode(m)} data-neb-mode={m}>{t(`d.neb.mode.${m}`)}</button>}
                </For>
              </div>
              <span class={['neb-status', 'ell', { err: NEB.status.kind === 'error' }]} role="status" aria-live="polite" title={status()} data-neb-status={NEB.status.kind}>{status()}</span>
              <button class="smallbtn" disabled={NEB.status.kind === 'idle'} title={t('d.neb.stopTip')} onClick={stopAudition} data-neb-stop>{t('d.neb.stop')}</button>
              <button class="smallbtn" disabled={!sel()} title={sel() ? t('d.neb.addTip', { name: soundName(sel()!) }) : ''} onClick={addSelected} data-neb-add>{t('d.neb.add')}</button>
              <button class="smallbtn primary" disabled={!sel() || !target()} title={!target() ? t('d.neb.replaceNone') : sel() ? t('d.neb.replaceTip', { channel: target()!.name, name: soundName(sel()!) }) : ''}
                onClick={() => replaceSelected()} data-neb-replace>{target() ? t('d.neb.replace', { channel: target()!.name }) : t('d.neb.replaceAny')}</button>
            </div>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
