// The Patcher's map (#679): its effects as boxes between two fixed ends, "From Synkopa" on the
// left and "To Synkopa" on the right, and the cables between them. Every edit is one `editPatch`
// batch and one undo step: a drag moves a box (committed on release), a drag from an outlet to an
// inlet lays a cable (refused cables — a loop, a second cable between the same two ports — are
// never drawn), a click selects a cable to set its level or mute it, a double-click opens an
// effect's own window. The keyboard does all of it too: Tab walks boxes and cables, arrows move a
// box, L lays a cable from the selected box (Tab picks the end, Enter lays it), Enter opens,
// M mutes, Delete removes.
import { createMemo, createSignal, For, Show } from 'solid-js';
import { watch } from '../../lib/reactive';
import type { Cable, Fx, Id, Patch, PatchChange, PatchEnd, PatchModule, Project } from '../../api/types';
import { clamp } from '../../lib/format';
import { t, tName } from '../../lib/i18n';
import { editPatch, PatchError } from '../../lib/patch';
import { validateFx } from '../../lib/applyOps';
import * as A from '../../state/actions';
import { commit } from '../../state/edit';
import { allocId, findFx, plain, S } from '../../state/store';
import { openMenu, openRename, say, type PickInto } from '../../state/ui';
import { track } from '../../ui/drag';
import { FXMETA } from '../../ui/icons';
import { openFxPicker } from '../FxPicker';

/** A box's size and the map's height, in map units (CSS pixels at 100 %). */
export const BOX_W = 132, BOX_H = 46, MAP_H = 340;
/** The fixed ends' width, and the room left beside them for boxes. */
const END_W = 92, GAP = 28;
/** Where a new box goes beside another, and how far it steps to find room. */
const STEP_X = BOX_W + 40, STEP_Y = BOX_H + 18;

type Sel = { kind: 'module'; id: Id } | { kind: 'cable'; id: Id } | { kind: 'input' } | null;
type Port = { end: PatchEnd; x: number; y: number };

const sameEnd = (a: PatchEnd, b: PatchEnd) => a.kind === b.kind && (a.kind !== 'module' || (b.kind === 'module' && a.id === b.id));
const db = (g: number) => (g <= 0 ? '−∞ dB' : (20 * Math.log10(g) >= 0 ? '+' : '') + (20 * Math.log10(g)).toFixed(1) + ' dB');

/** The project as the dry run of an edit needs it: the effects and channels (whose ids are taken). */
function dryRun(owner: Id, changes: PatchChange[]): string | null {
  const p = { inserts: plain(S.project.inserts), channels: plain(S.project.channels), automations: [], ccMaps: [], clips: [] } as unknown as Project;
  try { editPatch(structuredClone(p), owner, changes, validateFx); return null; } catch (e) { return e instanceof PatchError || e instanceof Error ? e.message : String(e); }
}

/** Where a new box lands: beside the selected box (or after the rightmost one), stepping down until it overlaps none. */
export function placeBox(modules: readonly PatchModule[], width: number, beside?: PatchModule): { x: number; y: number } {
  const lo = END_W + GAP, hi = Math.max(lo, width - END_W - GAP - BOX_W);
  const right = modules.reduce((m, b) => Math.max(m, b.x), lo - STEP_X);
  let x = clamp(beside ? beside.x + STEP_X : right + STEP_X, lo, hi);
  let y = beside ? beside.y : (MAP_H - BOX_H) / 2;
  const hits = (x: number, y: number) => modules.some(b => Math.abs(b.x - x) < BOX_W && Math.abs(b.y - y) < BOX_H + 6);
  for (let n = 0; n < 40 && hits(x, y); n++) {
    y += STEP_Y;
    if (y > MAP_H - BOX_H - 8) { y = 8; x = clamp(x + STEP_X / 2, lo, hi); }
  }
  return { x: Math.round(x), y: Math.round(clamp(y, 8, MAP_H - BOX_H - 8)) };
}

/** The box the map selects next: one the effect picker has just put in (its id). */
const [justPut, setJustPut] = createSignal<Id | null>(null);

/** Where a cable leaves a box (or From Synkopa) and where it enters one (or To Synkopa), on a
 *  map `width` wide. */
function ports(g: Patch, width: number) {
  const at = (id: Id) => g.modules.find(m => m.fx.id === id);
  return {
    out: (e: PatchEnd) => e.kind === 'input' ? { x: END_W, y: MAP_H / 2 } : e.kind === 'module' && at(e.id) ? { x: at(e.id)!.x + BOX_W, y: at(e.id)!.y + BOX_H / 2 } : null,
    in: (e: PatchEnd) => e.kind === 'output' ? { x: width - END_W, y: MAP_H / 2 } : e.kind === 'module' && at(e.id) ? { x: at(e.id)!.x, y: at(e.id)!.y + BOX_H / 2 } : null,
  };
}

/** Puts `fx`, picked in the effect picker, inside the Patcher `into` names: beside a box, on a
 *  cable (its source → the effect → its end) or in place of a module. One checked `editPatch`,
 *  one undo step; a refusal is said and changes nothing. */
export function putIntoPatcher(into: PickInto, fx: Fx): boolean {
  const g = findFx(into.patcher)?.f.patch; if (!g) return false;
  let changes: PatchChange[], label: string;
  if (into.replace != null) {
    A.closePlug(into.replace);
    changes = [{ change: 'replace', id: into.replace, fx }];
    label = t('c.patch.undo.replace');
  } else {
    const beside = into.beside != null ? g.modules.find(m => m.fx.id === into.beside) : undefined;
    const at = placeBox(g.modules, into.width, beside);
    changes = [{ change: 'add', module: { fx, label: '', x: at.x, y: at.y } }];
    const c = into.cable != null ? g.cables.find(x => x.id === into.cable) : undefined;
    const pt = ports(g, into.width), a = c && pt.out(c.from), b = c && pt.in(c.to);
    if (c && a && b) {
      const mid = { x: Math.round((a.x + b.x) / 2 - BOX_W / 2), y: Math.round((a.y + b.y) / 2 - BOX_H / 2) };
      changes[0] = { change: 'add', module: { fx, label: '', x: clamp(mid.x, END_W + 8, into.width - END_W - 8 - BOX_W), y: clamp(mid.y, 4, MAP_H - BOX_H - 4) } };
      changes.push({ change: 'disconnect', id: c.id },
        { change: 'connect', cable: { id: allocId(), from: c.from, to: { kind: 'module', id: fx.id }, gain: 1, mute: false } },
        { change: 'connect', cable: { id: allocId(), from: { kind: 'module', id: fx.id }, to: c.to, gain: c.gain ?? 1, mute: !!c.mute } });
    }
    label = t('c.patch.undo.add');
  }
  const why = dryRun(into.patcher, changes);
  if (why) { say(t('c.patch.refused', { why })); return false; }
  void commit([{ op: 'editPatch', patcherId: into.patcher, changes }], label);
  setJustPut(fx.id);
  say(t('c.patch.added', { name: A.fxName(fx) }));
  return true;
}

export function PatcherMap(props: { fx: Fx; width: number }) {
  const g = () => props.fx.patch ?? { modules: [], cables: [] };
  const width = () => Math.max(420, props.width);
  const [sel, setSel] = createSignal<Sel>(null);
  /** A box being dragged (not committed yet): its id and where it is now. */
  const [moving, setMoving] = createSignal<{ id: Id; x: number; y: number } | null>(null);
  /** A cable being laid: from which outlet, and where the pointer is. */
  const [laying, setLaying] = createSignal<{ from: PatchEnd; x: number; y: number; over: PatchEnd | null } | null>(null);
  /** Keyboard connect: the outlet, and the inlet Tab has picked. */
  const [linking, setLinking] = createSignal<{ from: PatchEnd; to: number } | null>(null);
  /** A level being dragged: the cable and its level now. */
  const [level, setLevel] = createSignal<{ id: Id; gain: number } | null>(null);
  let svg!: SVGSVGElement;

  const edit = (changes: PatchChange[], label: string) => {
    const why = dryRun(props.fx.id, changes);
    if (why) { say(t('c.patch.refused', { why })); return false; }
    void commit([{ op: 'editPatch', patcherId: props.fx.id, changes }], label);
    return true;
  };

  const posOf = (m: PatchModule) => { const mv = moving(); return mv && mv.id === m.fx.id ? mv : { x: m.x, y: m.y }; };
  const byId = createMemo(() => new Map(g().modules.map(m => [m.fx.id, m] as const)));
  const inPort = (e: PatchEnd): Port | null => {
    if (e.kind === 'output') return { end: e, x: width() - END_W, y: MAP_H / 2 };
    if (e.kind !== 'module') return null;
    const m = byId().get(e.id); if (!m) return null;
    const p = posOf(m); return { end: e, x: p.x, y: p.y + BOX_H / 2 };
  };
  const outPort = (e: PatchEnd): Port | null => {
    if (e.kind === 'input') return { end: e, x: END_W, y: MAP_H / 2 };
    if (e.kind !== 'module') return null;
    const m = byId().get(e.id); if (!m) return null;
    const p = posOf(m); return { end: e, x: p.x + BOX_W, y: p.y + BOX_H / 2 };
  };
  const path = (a: { x: number; y: number }, b: { x: number; y: number }) => {
    const dx = Math.max(40, Math.abs(b.x - a.x) / 2);
    return `M${a.x},${a.y} C${a.x + dx},${a.y} ${b.x - dx},${b.y} ${b.x},${b.y}`;
  };
  /** Every inlet a cable can end at, in map order (To Synkopa last). */
  const inlets = createMemo<PatchEnd[]>(() => [...g().modules.map(m => ({ kind: 'module', id: m.fx.id }) as PatchEnd), { kind: 'output' }]);
  const nameOf = (e: PatchEnd) => e.kind === 'input' ? t('c.patch.from') : e.kind === 'output' ? t('c.patch.to') : (() => { const m = byId().get(e.id); return m ? (m.label || A.fxName(m.fx)) : '?'; })();

  const connect = (from: PatchEnd, to: PatchEnd) => {
    if (g().cables.some(c => sameEnd(c.from, from) && sameEnd(c.to, to))) { say(t('c.patch.already', { a: nameOf(from), b: nameOf(to) })); return; }
    const cable: Cable = { id: allocId(), from, to, gain: 1, mute: false };
    if (edit([{ change: 'connect', cable }], t('c.patch.undo.connect'))) { setSel({ kind: 'cable', id: cable.id }); say(t('c.patch.connected', { a: nameOf(from), b: nameOf(to) })); }
  };

  // ---- pointer: boxes move, outlets lay cables, cables select
  const local = (e: PointerEvent) => { const r = svg.getBoundingClientRect(); return { x: (e.clientX - r.left) * (width() / r.width), y: (e.clientY - r.top) * (MAP_H / r.height) }; };
  const inletAt = (x: number, y: number): PatchEnd | null => {
    for (const e of inlets()) {
      if (e.kind === 'output') { if (x >= width() - END_W - 14 && Math.abs(y - MAP_H / 2) < 40) return e; continue; }
      const m = byId().get((e as { id: Id }).id)!; const p = posOf(m);
      if (x >= p.x - 14 && x <= p.x + BOX_W * 0.6 && y >= p.y - 6 && y <= p.y + BOX_H + 6) return e;
    }
    return null;
  };
  const startLay = (e: PointerEvent, from: PatchEnd) => {
    e.stopPropagation(); e.preventDefault();
    const p = local(e);
    setLaying({ from, x: p.x, y: p.y, over: null });
    track(ev => { const q = local(ev); setLaying({ from, x: q.x, y: q.y, over: inletAt(q.x, q.y) }); }, () => {
      const l = laying(); setLaying(null);
      if (l?.over) connect(from, l.over);
    }, 'crosshair');
  };
  const startMove = (e: PointerEvent, m: PatchModule) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    setSel({ kind: 'module', id: m.fx.id });
    const p0 = local(e), x0 = m.x, y0 = m.y;
    let moved = false;
    track(ev => {
      const q = local(ev);
      const x = clamp(x0 + q.x - p0.x, END_W + 8, width() - END_W - 8 - BOX_W), y = clamp(y0 + q.y - p0.y, 4, MAP_H - BOX_H - 4);
      moved ||= Math.hypot(q.x - p0.x, q.y - p0.y) > 3;
      if (moved) setMoving({ id: m.fx.id, x, y });
    }, () => {
      const mv = moving(); setMoving(null);
      if (moved && mv) edit([{ change: 'move', id: m.fx.id, x: Math.round(mv.x), y: Math.round(mv.y) }], t('c.patch.undo.move'));
    }, 'grabbing');
  };

  // ---- module actions (menu, toolbar, keys)
  // adding and replacing go through the effect picker (built-ins, Community effects, plugins),
  // pointed at this Patcher: beside the selected box, on the selected cable, or in a module's place
  const pick = (into: Omit<PickInto, 'patcher' | 'width'>) => {
    const ins = findFx(props.fx.id)?.m; if (!ins) return;
    openFxPicker(ins.id, undefined, undefined, { patcher: props.fx.id, width: width(), ...into });
  };
  const add = () => { const s = sel(); pick(s?.kind === 'module' ? { beside: s.id } : s?.kind === 'cable' ? { cable: s.id } : {}); };
  // the box the picker just put in is selected, once it is on the map
  watch(() => { const id = justPut(); return id != null && byId().has(id) ? id : null; }, id => { if (id != null) { setSel({ kind: 'module', id }); setJustPut(null); } });
  const bypass = (id: Id) => A.toggleBypass(id);
  const duplicate = (id: Id) => {
    const nid = allocId();
    if (edit([{ change: 'duplicate', id, newId: nid }], t('c.patch.undo.duplicate'))) setSel({ kind: 'module', id: nid });
  };
  const remove = (id: Id) => { A.closePlug(id); if (edit([{ change: 'remove', id }], t('c.patch.undo.remove'))) setSel(null); };
  const rename = (id: Id, x: number, y: number) => {
    const m = byId().get(id); if (!m) return;
    openRename(x, y, m.label || A.fxName(m.fx), v => { edit([{ change: 'rename', id, label: v.trim() === A.fxName(m.fx) ? '' : v.trim() }], t('c.patch.undo.rename')); });
  };
  const moduleMenu = (e: MouseEvent, m: PatchModule) => {
    e.preventDefault(); e.stopPropagation();
    setSel({ kind: 'module', id: m.fx.id });
    openMenu(e.clientX, e.clientY, [
      { t: 'title', label: m.label || A.fxName(m.fx) },
      { t: 'item', label: t('c.patch.open'), kbd: 'Enter', act: () => A.openPlug(m.fx.id) },
      { t: 'item', label: t('c.patch.bypass'), checked: m.fx.bypass, act: () => bypass(m.fx.id) },
      { t: 'item', label: t('c.patch.replace'), act: () => pick({ replace: m.fx.id }) },
      { t: 'item', label: t('c.patch.rename'), act: () => rename(m.fx.id, e.clientX, e.clientY) },
      { t: 'item', label: t('c.patch.duplicate'), act: () => duplicate(m.fx.id) },
      { t: 'sep' },
      { t: 'item', label: t('c.patch.delete'), kbd: 'Del', danger: true, act: () => remove(m.fx.id) },
    ]);
  };
  // ---- cables
  const cableOf = (id: Id) => g().cables.find(c => c.id === id);
  const gainOf = (c: Cable) => { const l = level(); return l && l.id === c.id ? l.gain : c.gain ?? 1; };
  const setGain = (id: Id, gain: number) => edit([{ change: 'level', id, gain: Math.round(clamp(gain, 0, 2) * 1000) / 1000 }], t('c.patch.undo.level'));
  const mute = (c: Cable) => { edit([{ change: 'mute', id: c.id, mute: !c.mute }], t('c.patch.undo.mute')); say(t(c.mute ? 'c.patch.unmuted' : 'c.patch.muted', { a: nameOf(c.from), b: nameOf(c.to) })); };
  const unplug = (c: Cable) => { if (edit([{ change: 'disconnect', id: c.id }], t('c.patch.undo.disconnect'))) setSel(null); };
  const dragLevel = (e: PointerEvent, c: Cable) => {
    e.preventDefault();
    const bar = e.currentTarget as HTMLElement, r = bar.getBoundingClientRect();
    const at = (x: number) => clamp((x - r.left) / r.width, 0, 1) * 2;
    setLevel({ id: c.id, gain: at(e.clientX) });
    track(ev => { setLevel({ id: c.id, gain: at(ev.clientX) }); say(db(at(ev.clientX))); }, () => { const l = level(); setLevel(null); if (l) setGain(c.id, l.gain); }, 'ew-resize');
  };

  // ---- keyboard
  const walk = createMemo<Sel[]>(() => [{ kind: 'input' }, ...g().modules.map(m => ({ kind: 'module', id: m.fx.id }) as Sel), ...g().cables.map(c => ({ kind: 'cable', id: c.id }) as Sel)]);
  const selIndex = () => { const s = sel(); return s ? walk().findIndex(w => w!.kind === s.kind && (w!.kind === 'input' || (w as { id: Id }).id === (s as { id: Id }).id)) : -1; };
  const announce = (s: Sel) => {
    if (!s) return;
    if (s.kind === 'input') say(t('c.patch.from'));
    else if (s.kind === 'module') say(nameOf({ kind: 'module', id: s.id }));
    else { const c = cableOf(s.id); if (c) say(t('c.patch.cableSay', { a: nameOf(c.from), b: nameOf(c.to), level: db(c.gain ?? 1) }) + (c.mute ? ' · ' + t('c.patch.mutedTag') : '')); }
  };
  const key = (e: KeyboardEvent) => {
    const s = sel(), lk = linking();
    if (lk) {
      if (e.key === 'Tab') { e.preventDefault(); const n = inlets().length; const to = (lk.to + (e.shiftKey ? n - 1 : 1)) % n; setLinking({ ...lk, to }); say(t('c.patch.linkTo', { name: nameOf(inlets()[to]) })); }
      else if (e.key === 'Enter') { e.preventDefault(); setLinking(null); connect(lk.from, inlets()[lk.to]); }
      else if (e.key === 'Escape') { e.preventDefault(); setLinking(null); say(t('c.patch.linkOff')); }
      return;
    }
    if (e.key === 'Tab') {
      e.preventDefault();
      const n = walk().length, i = selIndex();
      const next = walk()[((i < 0 ? -1 : i) + (e.shiftKey ? n - 1 : 1) + n) % n];
      setSel(next); announce(next); return;
    }
    if (!s) return;
    if (s.kind === 'module') {
      const m = byId().get(s.id); if (!m) return;
      const d = e.shiftKey ? 40 : 10;
      const mv: Record<string, [number, number]> = { ArrowLeft: [-d, 0], ArrowRight: [d, 0], ArrowUp: [0, -d], ArrowDown: [0, d] };
      if (mv[e.key]) {
        e.preventDefault();
        const x = clamp(m.x + mv[e.key][0], END_W + 8, width() - END_W - 8 - BOX_W), y = clamp(m.y + mv[e.key][1], 4, MAP_H - BOX_H - 4);
        edit([{ change: 'move', id: m.fx.id, x, y }], t('c.patch.undo.move'));
      } else if (e.key === 'Enter') { e.preventDefault(); A.openPlug(m.fx.id); }
      else if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); remove(m.fx.id); }
      else if (e.key === 'b' || e.key === 'B') { e.preventDefault(); bypass(m.fx.id); }
      else if (e.key === 'l' || e.key === 'L') { e.preventDefault(); setLinking({ from: { kind: 'module', id: m.fx.id }, to: inlets().length - 1 }); say(t('c.patch.linkFrom', { name: nameOf({ kind: 'module', id: m.fx.id }), to: t('c.patch.to') })); }
    } else if (s.kind === 'input') {
      if (e.key === 'l' || e.key === 'L') { e.preventDefault(); setLinking({ from: { kind: 'input' }, to: 0 }); say(t('c.patch.linkFrom', { name: t('c.patch.from'), to: nameOf(inlets()[0]) })); }
    } else {
      const c = cableOf(s.id); if (!c) return;
      if (e.key === 'm' || e.key === 'M') { e.preventDefault(); mute(c); }
      else if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); unplug(c); }
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        e.preventDefault();
        const up = e.key === 'ArrowRight' || e.key === 'ArrowUp';
        const gain = clamp((c.gain ?? 1) + (up ? 1 : -1) * (e.shiftKey ? 0.1 : 0.02), 0, 2);
        setGain(c.id, gain); say(db(gain));
      }
    }
  };

  const selected = () => { const s = sel(); return s?.kind === 'cable' ? cableOf(s.id) : undefined; };
  const selModule = () => { const s = sel(); return s?.kind === 'module' ? byId().get(s.id) : undefined; };
  const linkTarget = () => { const lk = linking(); return lk ? inlets()[lk.to] : null; };
  const errOf = (id: Id) => S.fxErrors[id];

  return (
    <div class="patchmap" tabindex="0" role="application" aria-label={t('c.patch.aria')} onKeyDown={key} data-patchmap={props.fx.id}>
      <div class="patchbar">
        <button class="smallbtn" data-patch-add onClick={add} title={t('c.patch.addTip')}>+ {t('c.patch.add')}</button>
        <Show when={selModule()}>{m => <>
          <button class="smallbtn" onClick={() => A.openPlug(m().fx.id)}>{t('c.patch.open')}</button>
          <button class={['smallbtn', { on: m().fx.bypass }]} onClick={() => bypass(m().fx.id)}>{t('c.patch.bypass')}</button>
          <button class="smallbtn" onClick={e => moduleMenu(e, m())}>{t('c.patch.more')}</button>
        </>}</Show>
        <Show when={selected()}>{c => <>
          <span class="patchlvl-lab">{nameOf(c().from)} → {nameOf(c().to)}</span>
          <div class="patchlvl" role="slider" aria-label={t('c.patch.level')} aria-valuemin={0} aria-valuemax={2} aria-valuenow={gainOf(c())} aria-valuetext={db(gainOf(c()))}
            data-patch-level onPointerDown={e => dragLevel(e, c())} onDblClick={() => setGain(c().id, 1)}>
            <div class="fill" style={{ width: (gainOf(c()) / 2) * 100 + '%' }} /><div class="unity" />
          </div>
          <span class="patchlvl-v">{db(gainOf(c()))}</span>
          <button class={['smallbtn', { on: c().mute }]} data-patch-mute onClick={() => mute(c())}>{t('c.patch.mute')}</button>
          <button class="smallbtn" onClick={() => unplug(c())}>{t('c.patch.unplug')}</button>
        </>}</Show>
        <div style={{ flex: 1 }} />
        <span class="patchhint">{linking() ? t('c.patch.linkHint') : t('c.patch.hint')}</span>
      </div>
      <svg ref={svg} class="patchsvg" viewBox={`0 0 ${width()} ${MAP_H}`} width={width()} height={MAP_H} onPointerDown={() => setSel(null)}>
        <defs>
          <pattern id={'pgrid' + props.fx.id} width="20" height="20" patternUnits="userSpaceOnUse"><path d="M20 0H0V20" fill="none" class="pgrid" /></pattern>
        </defs>
        <rect x="0" y="0" width={width()} height={MAP_H} fill={`url(#pgrid${props.fx.id})`} />
        {/* cables under the boxes */}
        <For each={g().cables}>
          {c => {
            const a = () => outPort(c.from), b = () => inPort(c.to);
            return (
              <Show when={a() && b()}>
                <g class={['pcable', { sel: sel()?.kind === 'cable' && (sel() as { id: Id }).id === c.id, mute: c.mute }]} data-cable={c.id}
                  onPointerDown={e => { e.stopPropagation(); setSel({ kind: 'cable', id: c.id }); announce({ kind: 'cable', id: c.id }); }}>
                  <path class="hit" d={path(a()!, b()!)} />
                  <path class="wire" d={path(a()!, b()!)} style={{ 'stroke-width': 1.5 + 2.5 * Math.min(1, gainOf(c)) + 'px', opacity: c.mute ? 0.35 : 0.45 + 0.55 * Math.min(1, gainOf(c)) }} />
                  <Show when={gainOf(c) !== 1 || c.mute}>
                    <text class="plbl" x={(a()!.x + b()!.x) / 2} y={(a()!.y + b()!.y) / 2 - 6} text-anchor="middle">{c.mute ? t('c.patch.mutedTag') : db(gainOf(c))}</text>
                  </Show>
                </g>
              </Show>
            );
          }}
        </For>
        {/* the fixed ends, over the cables: a cable never hides their ports */}
        <g class={['pend', { sel: sel()?.kind === 'input' }]} onPointerDown={e => { e.stopPropagation(); setSel({ kind: 'input' }); }}>
          <rect x="6" y={MAP_H / 2 - 34} width={END_W - 6} height="68" rx="8" />
          <text x={6 + (END_W - 6) / 2} y={MAP_H / 2 - 4} text-anchor="middle">{t('c.patch.fromA')}</text>
          <text x={6 + (END_W - 6) / 2} y={MAP_H / 2 + 12} text-anchor="middle" class="sub">{t('c.patch.fromB')}</text>
          <circle class="port out" cx={END_W} cy={MAP_H / 2} r="7" data-port-out="input" onPointerDown={e => startLay(e, { kind: 'input' })} />
        </g>
        <g class={['pend', { over: sameEnd(laying()?.over ?? { kind: 'input' }, { kind: 'output' }) || (linkTarget()?.kind === 'output') }]}>
          <rect x={width() - END_W} y={MAP_H / 2 - 34} width={END_W - 6} height="68" rx="8" />
          <text x={width() - END_W + (END_W - 6) / 2} y={MAP_H / 2 - 4} text-anchor="middle">{t('c.patch.toA')}</text>
          <text x={width() - END_W + (END_W - 6) / 2} y={MAP_H / 2 + 12} text-anchor="middle" class="sub">{t('c.patch.toB')}</text>
          <circle class="port in" cx={width() - END_W} cy={MAP_H / 2} r="7" data-port-in="output" />
        </g>
        <Show when={laying()}>{l => { const a = () => outPort(l().from); return <Show when={a()}><path class="pcable laying" d={path(a()!, l().over ? (inPort(l().over!) ?? l()) : l())} /></Show>; }}</Show>
        <Show when={linking()}>{lk => { const a = () => outPort(lk().from), b = () => inPort(inlets()[lk().to]); return <Show when={a() && b()}><path class="pcable laying" d={path(a()!, b()!)} /></Show>; }}</Show>
        {/* the boxes */}
        <For each={g().modules}>
          {m => {
            const p = () => posOf(m);
            const color = () => FXMETA[m.fx.type]?.color ?? '#7fa8ff';
            const over = () => { const o = laying()?.over ?? linkTarget(); return !!o && o.kind === 'module' && o.id === m.fx.id; };
            return (
              <g class={['pbox', { sel: sel()?.kind === 'module' && (sel() as { id: Id }).id === m.fx.id, off: m.fx.bypass, over: over(), err: !!errOf(m.fx.id) }]}
                data-module={m.fx.id} style={{ '--pc': color() }}
                onPointerDown={e => startMove(e, m)} onDblClick={e => { e.stopPropagation(); A.openPlug(m.fx.id); }} onContextMenu={e => moduleMenu(e, m)}>
                <title>{(m.label || A.fxName(m.fx)) + (errOf(m.fx.id) ? '\n' + errOf(m.fx.id) : '')}</title>
                <rect x={p().x} y={p().y} width={BOX_W} height={BOX_H} rx="7" />
                <rect class="stripe" x={p().x} y={p().y} width="5" height={BOX_H} rx="2" />
                <text x={p().x + 14} y={p().y + 19} class="name">{(m.label || A.fxName(m.fx)).slice(0, 18)}</text>
                <text x={p().x + 14} y={p().y + 35} class="sub">{m.fx.bypass ? t('c.patch.bypassTag') : errOf(m.fx.id) ? t('c.patch.errTag') : m.label ? A.fxName(m.fx) : tName((S.catalog?.types as Record<string, { name: string } | undefined> | undefined)?.[m.fx.type]?.name ?? '')}</text>
                <circle class="port in" cx={p().x} cy={p().y + BOX_H / 2} r="6" data-port-in={m.fx.id} />
                <circle class="port out" cx={p().x + BOX_W} cy={p().y + BOX_H / 2} r="6" data-port-out={m.fx.id} onPointerDown={e => startLay(e, { kind: 'module', id: m.fx.id })} />
              </g>
            );
          }}
        </For>
      </svg>
      <Show when={!g().modules.length}><div class="patchempty">{t('c.patch.empty')}</div></Show>
    </div>
  );
}

