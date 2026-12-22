// The Score and Tab views of the Piano roll window: the channel's notes as a printed page, wrapped
// to the window and scrolled down. The engine writes the notation (`staff_view`), engrave.ts sets
// it, paint.ts draws it; the page is read again after an edit, never during one.
import { createMemo, Show, untrack } from 'solid-js';
import { createSignal, effect, onCleanup, onMount, watch } from '../../lib/reactive';
import { be } from '../../api/backend';
import type { Note, StaffLayout, StaffViewResult } from '../../api/types';
import { clamp } from '../../lib/format';
import { t } from '../../lib/i18n';
import { keyOf, snapStep } from '../../lib/pattern';
import type { BeatRange } from '../../lib/patLoop';
import { gestureDepth } from '../../state/edit';
import { prefs } from '../../state/prefs';
import { patternDataVersion, S } from '../../state/store';
import { U } from '../../state/ui';
import { dblCheck, dragCursor, edgeScroller, panDrag, track, trackFrame } from '../../ui/drag';
import { addFrameTask, fitCanvas, fonts } from '../../ui/frameLoop';
import { dprOf, winOf } from '../../ui/surfaces';
import { rgba, T, themeVersion } from '../../ui/theme';
import { ZoomScrollbar } from '../../ui/ZoomScrollbar';
import { useSize } from '../patternShared';
import type { Box, RollCtx } from '../roll/types';
import { endGesture, eventsOf, hover, key, press, spans, spotOn, storedOf, wheel, type Moving, type Reading, type Surface } from './edit';
import { BAND, engrave, overflow } from './engrave';
import { caret, entryClicked, entryKey, keepOnStaff, stopEntry, toggleEntry } from './entry';
import { stepOfX, systemAt, systemOfStep, xOfStep, type System } from './model';
import { drawOverlay, type Over } from './overlay';
import { paintPage } from './paint';
import { fingerScore, TUNINGS } from './tab';

/** Room around the page (px). */
const PAD = 18;
/** Staff size: px between two staff lines. A short part grows from the least to the most the
 *  window has room for; past that only the user's own zoom goes. */
const AUTO = [8, 9, 10, 11.5, 13, 15], GAP_MIN = 4, GAP_MAX = 24;
/** The size the user zoomed to; null = fitted. Kept while the app runs, like the roll's tools. */
const [zoom, setZoom] = createSignal<number | null>(null);
export { zoom as scoreZoom, setZoom as setScoreZoom };

/** The ruler gestures the bar-number strip shares with the roll's time ruler (beats). */
export interface Transport {
  start(): number | null; loop(): BeatRange | null; at(): number;
  seek(beat: number): void; setLoop(r: BeatRange | null): void; looped(r: BeatRange): void; clear(): void;
}
export interface ScoreApi { key(e: KeyboardEvent): boolean; /** Turns writing with the keyboard on or off. */ entry(): void; /** The steps in view. */ range(): { pos: number; len: number }; /** Px a step takes, on average. */ pps(): number }

/** The Tab view's strings: the chosen tuning, or what the part's lowest note asks for. */
export const tuningOf = (ctx: Pick<RollCtx, 'notes' | 'ch'>): keyof typeof TUNINGS => {
  const want = prefs().tabTuning;
  if (want !== 'auto') return want;
  const ch = ctx.ch();
  let low = 127;
  for (const n of ctx.notes()) if (n.ch === ch.id && !n.muted && !n.slide) low = Math.min(low, keyOf(n, ch));
  return low < 38 ? 'bass' : 'guitar';
};
const isBass = (id: keyof typeof TUNINGS) => id === 'bass' || id === 'bass5';

export function ScoreView(props: { ctx: RollCtx; tab: boolean; transport: Transport; onPress: (e: PointerEvent) => void; onRead: (msg: string) => void; ref: (api: ScoreApi) => void }) {
  let box!: HTMLDivElement, cv!: HTMLCanvasElement, over!: HTMLCanvasElement;
  const ctx = untrack(() => props.ctx), size = useSize(() => box);
  const [top, setTop] = createSignal(0);
  const [data, setData] = createSignal<(StaffViewResult & { was: readonly Note[]; pins: (number | undefined)[] }) | null>(null);
  const [state, setState] = createSignal<'loading' | 'ready' | 'error'>('loading');
  const [failed, setFailed] = createSignal('');
  const [moving, setMoving] = createSignal<Moving | null>(null);
  const [box2, setBox] = createSignal<Box | null>(null);
  const [write, setWrite] = createSignal<Over['write']>(null);

  // ---- the notation: read again after the notes, the channel, the key or the staves changed
  const tuning = createMemo(() => (props.tab ? tuningOf(ctx) : null));
  const patId = createMemo(() => ctx.pt().id), chId = createMemo(() => ctx.ch().id);
  /** A guitar part stands on one treble staff, a bass part on one bass staff. */
  const asked = createMemo<StaffLayout | 'auto'>(() => { const id = tuning(); return id ? (isBass(id) ? 'bass' : 'treble') : prefs().scoreLayout; });
  let gen = 0;
  effect(() => {
    const pattern = patId(), ch = chId(), layout = asked();
    patternDataVersion();
    void S.revision; void S.project.key; void S.project.scale;
    const had = untrack(data);
    if (had && (had.pattern !== pattern || had.ch !== ch)) { ++gen; endGesture(); setData(null); setMoving(null); setTop(0); setState('loading'); }
    if (gestureDepth()) return; // a gesture's frames change the notes: one read when it is over
    const mine = ++gen;
    if (!untrack(data)) setState('loading');
    be().staffView({ pattern, ch, layout }).then(r => {
      // a gesture that began meanwhile holds this page; its end reads again
      if (mine !== gen || gestureDepth()) return;
      const notes = ctx.notes();
      setData({ ...r, was: notes, pins: r.notes.map(i => { const s = notes[i]?.string; return s == null ? undefined : s - 1; }) });
      setMoving(null); setState('ready');
      props.onRead([r.score.shortened ? t('b.pr.scoreShortened', { n: r.score.shortened }) : '', r.score.quantized ? t('b.pr.scoreQuantized', { n: r.score.quantized }) : ''].filter(Boolean).join(' · '));
    }).catch(e => {
      if (mine !== gen) return;
      setData(null); setMoving(null); setFailed(String(e)); setState('error'); props.onRead('');
    });
  });
  onCleanup(() => { ++gen; endGesture(); });

  // ---- the page
  const places = createMemo(() => { const d = data(), id = tuning(); return d && id ? fingerScore(d.score, TUNINGS[id], ix => d.pins[ix]) : new Map(); });
  /** On whole device pixels, so the lines of a staff are all alike. */
  const whole = (gap: number) => { const dpr = cv ? dprOf(cv) : 1; return Math.max(1, Math.round(gap * dpr)) / dpr; };
  /** A bass line lies under its staff as it sounds: it is written an octave up, under an 8. */
  const deep = createMemo(() => { const ms = (data()?.score.events ?? []).flatMap(e => (e.rest ? [] : [e.midi!])); return ms.length > 0 && ms.reduce((a, b) => a + b, 0) / ms.length < 41; });
  const sheet = createMemo(() => {
    const d = data(), { w, h } = size(), id = tuning(), staff = !id || prefs().tabStaff, chosen = zoom();
    if (!d || w < 60) return null;
    const at = (gap: number) => ({ gap, page: engrave(d.score, { width: (w - 2 * PAD) / gap, layout: d.layout, staves: staff, octaveUp: id ? id !== 'ukulele' : d.layout === 'bass' && deep(), ...(id ? { tab: { strings: TUNINGS[id].length, at: places() } } : {}) }) });
    // a bar too full for its line sets the size: nothing may run off the side of the page
    const set = (gap: number) => {
      let s = at(gap);
      for (let over = overflow(s.page); over > 1.001 && s.gap > 2; over = overflow(s.page)) s = at(Math.max(2, Math.min(s.gap / over, s.gap - 0.1)));
      return s;
    };
    if (chosen != null) return set(whole(chosen));
    // from the least up, so a part of hundreds of bars is set once
    let best: ReturnType<typeof set> | null = null;
    for (const g of AUTO) {
      const s = set(whole(g));
      if (best && s.page.h * s.gap + 2 * PAD > h) break;
      best = s;
      if (s.page.h * s.gap + 2 * PAD > h || s.gap < whole(g)) break;
    }
    return best;
  });
  const gap = () => sheet()?.gap ?? 8;
  const reading = createMemo<Reading | null>(() => { const d = data(), s = sheet(); return d && s ? { page: s.page, score: d.score, notes: d.notes, was: d.was, places: places() } : null; });
  const total = () => (sheet()?.page.h ?? 0) + (2 * PAD) / gap();
  const maxTop = () => Math.max(0, total() * gap() - size().h);
  const scroll = (to: number) => { const v = clamp(to, 0, maxTop()), moved = Math.abs(v - top()) > 0.01; if (moved) setTop(v); return moved; };
  watch(() => [sheet(), size().h] as const, () => scroll(top()));

  // follow the playhead down the page, until the user scrolls away
  let held = false;
  watch([() => U.playing, () => U.patPlaying, () => U.follow], () => { held = false; }, { defer: true });
  const byHand = () => { if (U.playing || U.patPlaying) held = true; setWrite(null); };
  const zoomBy = (by: number, y: number) => {
    const was = gap(), next = whole(clamp(was * by, GAP_MIN, GAP_MAX)), grown = next !== was ? next : whole(clamp(was + Math.sign(by - 1), GAP_MIN, GAP_MAX));
    // the music under the pointer stays there: found again by its step, since the lines break anew
    const r = reading(), s = r && systemAt(r.page, (y + top() - PAD) / was), step = s?.time[0].step, off = s ? s.y * was - top() : 0;
    setZoom(grown);
    const now = reading(), to = now && step != null ? systemOfStep(now.page, step) : undefined;
    if (to) scroll(to.y * grown - off);
  };

  // the caret belongs to this page, and stays in view as it moves on
  watch([() => props.tab, patId, chId], stopEntry, { defer: true });
  onCleanup(stopEntry);
  watch(reading, r => { if (r) keepOnStaff(r); }, { defer: true });
  // the page too: a line that a note has just begun is there only when it was read again
  watch([caret, reading], () => {
    const c = untrack(caret), s = c && untrack(reading) && systemOfStep(untrack(reading)!.page, c.step);
    if (s && (s.y * untrack(gap) + PAD < untrack(top) || (s.y + s.h) * untrack(gap) + PAD > untrack(top) + untrack(size).h)) untrack(() => scroll(s.y * gap() + PAD - 6));
  }, { defer: true });

  // ---- drawing
  let raf = 0;
  const [frame, setFrame] = createSignal(0);
  const paint = () => {
    const { w, h } = size(), r = reading();
    if (!w || !h) return;
    fitCanvas(cv, w, h);
    const g = cv.getContext('2d')!, dpr = dprOf(cv), look = lookNow();
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    if (r) {
      const sel = ctx.sel();
      g.setTransform(dpr, 0, 0, dpr, PAD * dpr, 0);
      paintPage(g, r.page, gap(), offTop(), h, look, sel.size ? { ev: eventsOf(r, ctx, i => sel.has(i)), colour: look.accent } : undefined, moving()?.gone);
    }
    setFrame(f => f + 1);
  };
  const offTop = () => { const dpr = dprOf(cv); return Math.round((top() - PAD) * dpr) / dpr; };
  const lookNow = () => ({ ink: T.fgHi, line: rgba(T.fg3, 0.62), dim: T.fg4, paper: T.bg1, bad: T.amber, font: '"Geist Variable", Geist, sans-serif', accent: T.blueHi, loop: T.green, lit: ctx.ch().color, head: T.fgHi });
  effect(() => {
    reading(); size(); top(); ctx.sel(); moving()?.gone; themeVersion(); void fonts.epoch; ctx.notes(); ctx.ch();
    if (!raf) raf = requestAnimationFrame(() => { raf = 0; untrack(paint); });
  });
  onCleanup(() => cancelAnimationFrame(raf));

  const bars = createMemo(() => { const r = reading(); ctx.notes(); return r ? spans(r, ctx, ctx.sel()) : []; });
  let drawn: unknown[] = [];
  const paintOver = (at: number) => {
    const { w, h } = size(), r = reading();
    if (!w || !h) return;
    const loop = props.transport.loop(), start = props.transport.start();
    const now = [frame(), at, bars(), moving(), box2(), write(), loop?.a, loop?.b, start, ctx.lastLen(), themeVersion(), top(), r, ctx.notes(), caret()];
    if (now.every((v, i) => v === drawn[i]) && drawn.length) return;
    drawn = now;
    fitCanvas(over, w, h);
    const g = over.getContext('2d')!, dpr = dprOf(over);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    if (!r) return;
    g.setTransform(dpr, 0, 0, dpr, PAD * dpr, 0);
    const id = tuning();
    drawOverlay(g, gap(), offTop(), h, {
      r, notes: ctx.notes(), ch: ctx.ch(), tuning: id && TUNINGS[id], bars: bars(), moving: moving(), box: box2(), write: moving() ? null : write(),
      start: start == null ? null : start * 4, loop: loop && { a: loop.a * 4, b: loop.b * 4 }, at, len: ctx.lastLen(), caret: caret(),
    }, lookNow());
  };
  onMount(() => onCleanup(addFrameTask(() => untrack(() => {
    if (U.mixView) return;
    const beat = props.transport.at(), at = beat < 0 ? -1 : beat * 4, r = reading();
    if (at >= 0 && r && U.follow && !held && !dragging) {
      const s = systemOfStep(r.page, at);
      if (s && ((s.y * gap() + PAD < top()) || ((s.y + s.h) * gap() + PAD > top() + size().h))) scroll(s.y * gap() + PAD - 6);
    }
    paintOver(at);
  }))));

  // ---- the pointer
  let dragging = false, clicked: (() => void) | null = null;
  const point = (e: { clientX: number; clientY: number }) => { const b = cv.getBoundingClientRect(); return { x: (e.clientX - b.left - PAD) / gap(), y: (e.clientY - b.top + offTop()) / gap() }; };
  const surface: Surface = {
    ctx, read: () => reading(),
    spot: e => { const r = reading(), p = point(e); return r && spotOn(r.page, p.x, p.y); },
    tuning: () => { const id = tuning(); return id && TUNINGS[id]; },
    show: setMoving, marquee: setBox,
    track: (e, move, up) => { dragging = true; const off = trackFrame(move, () => { dragging = false; up(); clicked?.(); clicked = null; }, undefined, e.button === 0 ? e.pointerId : undefined); return () => { dragging = false; off(); }; },
    autoScroll: replay => edgeScroller(() => box.getBoundingClientRect(), (_, dy) => scroll(top() + dy), replay, { y: true }),
  };
  /** The strip with the bar numbers: where playback starts, and its loop. */
  const strip = (e: { clientX: number; clientY: number }): System | null => {
    const r = reading(), p = point(e), s = r && systemAt(r.page, p.y);
    return s && p.y >= s.y && p.y < s.y + BAND ? s : null;
  };
  const beatAt = (e: PointerEvent, home?: System): number => {
    const r = reading()!, p = point(e), s = (home && Math.abs(p.y - home.y) < home.h ? home : systemAt(r.page, p.y))!;
    // a bar line near the pointer wins over the grid
    if (!e.altKey) for (const m of s.measures) for (const x of [m.x0, m.x1]) if (Math.abs(p.x - x) * gap() < 7) return (m.index + (x === m.x1 ? 1 : 0)) * r.page.barSteps / 4;
    return clamp(snapStep(stepOfX(s, p.x), e.altKey ? 0 : Math.max(1, ctx.snap())) / 4, 0, r.page.steps / 4);
  };
  const stripDown = (e: PointerEvent, s: System) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const tr = props.transport;
    if (dblCheck('scoreStrip')) return tr.clear();
    const loop = tr.loop(), near = (b: number) => { const q = systemOfStep(reading()!.page, b * 4); return q === s && Math.abs(xOfStep(s, b * 4) - point(e).x) * gap() < 6; };
    // an edge of the loop moves against the other one
    const from = loop && near(loop.a) ? loop.b : loop && near(loop.b) ? loop.a : beatAt(e, s);
    let made: BeatRange | null = null;
    dragging = true;
    track(ev => {
      if (!made && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < 4) return;
      const b = beatAt(ev), a = Math.min(from, b), z = Math.max(from, b);
      if (z - a > 1e-6) tr.setLoop(made = { a, b: z });
    }, () => { dragging = false; if (made) tr.looped(made); else tr.seek(beatAt(e, s)); }, 'ew-resize');
  };
  const down = (e: PointerEvent) => {
    if (panDrag(e, () => ({ x: 0, y: top() }), (_, y) => { byHand(); scroll(y); })) return;
    const s = strip(e);
    if (s) return stripDown(e, s);
    setWrite(null);
    if (e.button === 0 && e.isPrimary) { props.onPress(e); cv.setPointerCapture?.(e.pointerId); }
    const staff = caret() && e.button === 0 && !e.ctrlKey && !e.metaKey ? surface.spot(e)?.staff?.staff : undefined;
    clicked = staff == null ? null : () => { const r = reading(); if (r) entryClicked(ctx, r, staff); };
    press(surface, e);
  };
  const move = (e: PointerEvent) => {
    if (e.buttons || dragging) return;
    let cursor = 'pointer', next: Over['write'] = null;
    if (!strip(e)) { const h = hover(surface, e); cursor = h.cursor; next = h.write ?? null; }
    const was = write();
    if (next?.x !== was?.x || next?.y !== was?.y || next?.sys !== was?.sys || next?.staff !== was?.staff) setWrite(next);
    if (over.parentElement!.style.cursor !== cursor) over.parentElement!.style.cursor = cursor;
  };
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) { byHand(); return zoomBy(Math.pow(1.0015, -(e.deltaY || e.deltaX)), e.clientY - cv.getBoundingClientRect().top); }
    if (wheel(surface, e)) return;
    byHand(); scroll(top() + (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 30 : 0.9));
  };
  onMount(() => {
    // a release over another program never comes back: the window losing focus ends the drag
    const w = winOf(cv);
    w.addEventListener('blur', endGesture);
    onCleanup(() => { w.removeEventListener('blur', endGesture); dragCursor(null); });
  });
  props.ref({
    entry: () => toggleEntry(ctx, reading()),
    key: e => {
      if ((e.key === 'PageUp' || e.key === 'PageDown') && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        e.preventDefault(); e.stopPropagation(); byHand();
        scroll(top() + (e.key === 'PageUp' ? -0.85 : 0.85) * size().h);
        return true;
      }
      return entryKey(surface, e) || key(surface, e);
    },
    range: () => {
      const r = reading();
      if (!r) return { pos: 0, len: ctx.pt().len * 4 };
      const seen = r.page.systems.filter(s => (s.y + s.h) * gap() > top() && s.y * gap() < top() + size().h);
      if (!seen.length) return { pos: 0, len: r.page.steps };
      const pos = seen[0].time[0].step, t1 = seen[seen.length - 1].time;
      return { pos, len: t1[t1.length - 1].step - pos };
    },
    pps: () => { const s = reading()?.page.systems[0]; return s ? (s.x1 - s.x0) * gap() / (s.time[s.time.length - 1].step - s.time[0].step) : 16; },
  });
  // what the canvas shows, for the journeys (its pixels are not asserted) and for a screen reader
  const label = () => { const n = data()?.notes.length ?? 0; return t(props.tab ? 'b.pr.toTab' : 'b.pr.toScore') + ': ' + ctx.ch().name + ', ' + n; };
  const headsNow = (): { i: number; x: number; y: number; string?: number }[] => {
    const r = reading(), b = cv.getBoundingClientRect();
    return r ? r.page.systems.flatMap(s => s.heads.map(h => ({ i: storedOf(r, ctx, h.ev), x: b.left + PAD + h.x * gap(), y: b.top + (s.y + h.y) * gap() - offTop(), string: h.string }))) : [];
  };
  onMount(() => { (box as HTMLDivElement & { heads?: unknown }).heads = headsNow; });

  return (
    <div class="scoreview">
      <div ref={box} class="scorepage" role="img" aria-label={label()} data-score-state={state()}
        onPointerDown={down} onPointerMove={move} onPointerLeave={() => setWrite(null)} onWheel={onWheel} onContextMenu={e => e.preventDefault()}>
        <canvas ref={cv} /><canvas ref={over} />
        <Show when={state() !== 'ready' && !data()}><div class="scoremsg" role="status">{state() === 'error' ? failed() : t('d.set.loading')}</div></Show>
      </div>
      <ZoomScrollbar orient="v" title={t('b.pr.scoreBarTip')}
        range={() => ({ pos: top() / gap(), len: Math.max(1, size().h) / gap() })}
        limits={() => ({ total: total(), minLen: Math.max(1, size().h) / GAP_MAX, maxLen: Math.max(1, size().h) / GAP_MIN })}
        onChange={r => {
          byHand();
          const next = whole(clamp(Math.max(1, size().h) / r.len, GAP_MIN, GAP_MAX));
          if (Math.abs(Math.max(1, size().h) / r.len - gap()) > 0.5) setZoom(next);
          scroll(r.pos * gap());
        }} />
    </div>
  );
}
