// The Score and Tab views of the Piano roll window: the channel's notes as a printed page, wrapped
// to the window and scrolled down. The engine writes the notation (`staff_view`), engrave.ts sets
// it, paint.ts draws it; the page is read again after an edit, never during one.
import { createMemo, Show, untrack } from 'solid-js';
import { createSignal, effect, onCleanup, onMount, watch } from '../../lib/reactive';
import { be } from '../../api/backend';
import type { Clip, Id, Note, NotationScore, StaffLayout, StaffViewResult } from '../../api/types';
import { clamp, mod } from '../../lib/format';
import { t } from '../../lib/i18n';
import { keyOf, snapStep } from '../../lib/pattern';
import type { Accidental } from '../../lib/spell';
import type { BeatRange } from '../../lib/patLoop';
import { enqueue, gestureDepth } from '../../state/edit';
import { prefs } from '../../state/prefs';
import { arrVersion, patternDataVersion, S } from '../../state/store';
import { U } from '../../state/ui';
import { dblCheck, dragCursor, edgeScroller, panDrag, track, trackFrame } from '../../ui/drag';
import { addFrameTask, fitCanvas, fonts, releaseCanvases } from '../../ui/frameLoop';
import { dprOf, winOf } from '../../ui/surfaces';
import { SANS } from '../../ui/font';
import { rgba, T, themeVersion } from '../../ui/theme';
import { ZoomScrollbar } from '../../ui/ZoomScrollbar';
import { useSize } from '../patternShared';
import type { Box, RollCtx } from '../roll/types';
import { armed, disarm, litNow, pressAccidental, setLit } from './accidental';
import { endGesture, eventsOf, hitHead, hover, key, press, spans, spotOn, storedOf, wheel, writeStep, type Moving, type Reading, type Surface } from './edit';
import { BAND, engraveParts, NAME_SIZE, overflow } from './engrave';
import { caret, entryClicked, entryKey, enterAt, keepOnStaff, stopEntry, toggleEntry } from './entry';
import { partAt, partOf, stepOfX, systemAt, systemOfStep, xOfStep, type Head, type System } from './model';
import { drawOverlay, type Over } from './overlay';
import { paintPage } from './paint';
import { songScoreReader } from './read';
import { fingerScore, TUNINGS } from './tab';

/** Room around the page (px). */
const PAD = 18;
/** Staff size: px between two staff lines. A short part grows from the least to the most the
 *  window has room for; past that only the user's own zoom goes. */
const AUTO = [8, 9, 10, 11.5, 13, 15], GAP_MIN = 4, GAP_MAX = 24;
/** The size the user zoomed to; null = fitted. Kept while the app runs, like the roll's tools. */
const [zoom, setZoom] = createSignal<number | null>(null);
export { zoom as scoreZoom, setZoom as setScoreZoom };

/** Longest name before the staves of a full score (staff spaces). */
const NAME_MAX = 10;
let ruler: CanvasRenderingContext2D | null = null;
/** A name cut to its room, and its width in staff spaces. */
function fitName(name: string, max: number): { s: string; w: number } {
  ruler ??= document.createElement('canvas').getContext('2d');
  if (!ruler) return { s: name, w: Math.min(max, name.length * NAME_SIZE * 0.55) };
  ruler.font = `600 100px ${SANS}`;
  const wide = (s: string) => ruler!.measureText(s).width * NAME_SIZE / 100;
  let s = name.trim();
  if (wide(s) > max) { while (s && wide(s + '…') > max) s = s.slice(0, -1); s = s.trimEnd() + '…'; }
  return { s, w: wide(s) };
}
/** A bass line lies under its staff as it sounds: it is written an octave up, under an 8. */
const deep = (score: NotationScore) => { const ms = score.events.flatMap(e => (e.rest ? [] : [e.midi!])); return ms.length > 0 && ms.reduce((a, b) => a + b, 0) / ms.length < 41; };

/** Where the Song score was last looked at (steps): it opens there again. */
let songSpot = 0;

/** What was read: the selected channel, every instrument of the pattern (`full`), or of the whole
 *  song (`song`, which belongs to no pattern and channel). `base`: the page's number of a part's
 *  first event. */
interface Read {
  pattern: Id; ch: Id; full: boolean; song: boolean; parts: (Omit<StaffViewResult, 'pattern'> & { base: number; /** The clip a note comes from (song). */ clips?: Id[] })[]; drums: string[];
  was: readonly Note[]; pins: (number | undefined)[];
}

/** The ruler gestures the bar-number strip shares with the roll's time ruler (beats). */
export interface Transport {
  start(): number | null; loop(): BeatRange | null; at(): number;
  seek(beat: number): void; setLoop(r: BeatRange | null): void; looped(r: BeatRange): void; clear(): void;
}
export interface ScoreApi { key(e: KeyboardEvent): boolean; /** Turns writing with the keyboard on or off. */ entry(): void; /** A press on ♯, ♭ or ♮. */ accidental(a: Accidental): void; /** Scrolls to this step once the page has it (a bar was just added). */ show(step: number): void; /** The steps in view. */ range(): { pos: number; len: number }; /** Px a step takes, on average. */ pps(): number }

/** What a click on the Song score leads to: a channel's notes in a clip's pattern, and the note under the pointer. */
export interface Opened { clip: Clip; ch: Id; note: number | null }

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

export function ScoreView(props: { ctx: RollCtx; tab: boolean; /** Every instrument of the pattern, one under the other. */ full: boolean; /** What the Playlist plays, to read: a click opens the pattern under it. */ song: boolean; onOpen: (o: Opened) => void; /** Shows the selected channel alone. */ onAlone: () => void; transport: Transport; onPress: (e: PointerEvent) => void; onRead: (msg: string) => void; ref: (api: ScoreApi) => void }) {
  let box!: HTMLDivElement, cv!: HTMLCanvasElement, over!: HTMLCanvasElement;
  const ctx = untrack(() => props.ctx), size = useSize(() => box);
  const [top, setTop] = createSignal(0);
  const [data, setData] = createSignal<Read | null>(null);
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
  const readSong = songScoreReader(() => be().songScore(), () => enqueue(() => Promise.resolve()));
  /** The song as it was last read: an edit that changes nothing on the page (a channel's volume) sets nothing again. */
  let songWas = '';
  effect(() => {
    const song = props.song, pattern = song ? -1 : patId(), ch = song ? -1 : chId(), layout = asked(), full = props.full;
    // the song is a big read: only what it is written from asks for it again, never the mixer
    if (song) { arrVersion(); JSON.stringify(S.project.sigPoints); } else void S.revision;
    patternDataVersion();
    void S.project.key; void S.project.scale;
    const had = untrack(data);
    if (had && (had.pattern !== pattern || had.full !== full || had.song !== song || (!full && !song && had.ch !== ch))) { ++gen; endGesture(); setData(null); setMoving(null); setTop(0); setState('loading'); }
    if (gestureDepth()) return; // a gesture's frames change the notes: one read when it is over
    const mine = ++gen;
    if (!untrack(data)) setState('loading');
    const read: Promise<{ parts: (Omit<StaffViewResult, 'pattern'> & { clips?: Id[] })[]; drums: string[] } | undefined> = song ? readSong(() => mine === gen && !gestureDepth()) : full ? be().fullScore({ pattern, ch }) : be().staffView({ pattern, ch, layout }).then(r => ({ parts: [r], drums: [] as string[] }));
    read.then(r => {
      // a gesture that began meanwhile holds this page; its end reads again
      if (!r || mine !== gen || gestureDepth()) return;
      if (song) {
        const now = JSON.stringify(r), same = now === songWas && untrack(data)?.song;
        songWas = now;
        if (same) return;
      }
      const notes = ctx.notes();
      let base = 0;
      const parts = r.parts.map(p => { const at = base; base += p.score.events.length; return { ...p, base: at }; });
      setData({ pattern, ch, full, song, parts, drums: r.drums, was: notes, pins: full || song ? [] : r.parts[0].notes.map(i => { const s = notes[i]?.string; return s == null ? undefined : s - 1; }) });
      setMoving(null); setState('ready');
      const sum = (of: (s: NotationScore) => number) => parts.reduce((n, p) => n + of(p.score), 0), short = sum(s => s.shortened), moved = sum(s => s.quantized);
      props.onRead([r.drums.length ? t('b.pr.fullDrums', { x: r.drums.join(', ') }) : '', short ? t('b.pr.scoreShortened', { n: short }) : '', moved ? t('b.pr.scoreQuantized', { n: moved }) : ''].filter(Boolean).join(' · '));
    }).catch(e => {
      if (mine !== gen || gestureDepth()) return;
      setData(null); setMoving(null); setFailed(String(e)); setState('error'); props.onRead('');
    });
  });
  onCleanup(() => { ++gen; endGesture(); });

  // ---- the page
  /** Several instruments, one under the other. */
  const many = (d: Read) => d.full || d.song;
  const places = createMemo(() => { const d = data(), id = tuning(); return d && id && !many(d) ? fingerScore(d.parts[0].score, TUNINGS[id], ix => d.pins[ix]) : new Map(); });
  /** On whole device pixels, so the lines of a staff are all alike. */
  const whole = (gap: number) => { const dpr = cv ? dprOf(cv) : 1; return Math.max(1, Math.round(gap * dpr)) / dpr; };
  const names = createMemo(() => { const d = data(); return d && many(d) ? d.parts.map(p => S.project.channels?.find(c => c.id === p.ch)?.name ?? '') : []; }, { equals: (a, b) => a.join('\n') === b.join('\n') });
  const sheet = createMemo(() => {
    const d = data(), { w, h } = size(), id = tuning(), staff = !id || prefs().tabStaff, chosen = zoom();
    if (!d || w < 60 || !d.parts.length) return null;
    const all = many(d);
    if (all) { void fonts.epoch; themeVersion(); } // the names are measured in the interface font
    const list = d.parts.map(p => ({ score: p.score, layout: p.layout, octaveUp: id ? id !== 'ukulele' : p.layout === 'bass' && deep(p.score) }));
    const at = (gap: number) => {
      const width = (w - 2 * PAD) / gap, fit = names().map(n => fitName(n, Math.min(NAME_MAX, width * 0.16)));
      return { gap, page: engraveParts(all ? list.map((p, i) => ({ ...p, name: fit[i].s })) : list, { width, staves: staff, nameW: all ? Math.max(...fit.map(f => f.w)) : 0, ...(id ? { tab: { strings: TUNINGS[id].length, at: places() } } : {}) }) };
    };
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
  /** The selected channel's place among the parts; −1 for one the page leaves out (a drum). */
  const active = createMemo(() => { const d = data(); return !d ? -1 : many(d) ? d.parts.findIndex(p => p.ch === chId()) : 0; });
  /** What the gestures work on: the selected channel's staves, where they stand on the page. */
  const reading = createMemo<Reading | null>(() => {
    const d = data(), s = sheet(), k = active();
    if (!d || !s) return null;
    const p = d.parts[k];
    if (!p) return { page: partOf(s.page, -1, 0), score: { ...d.parts[0].score, events: [] }, notes: [], was: d.was, places: places() };
    return { page: many(d) ? partOf(s.page, k, p.base) : s.page, score: p.score, notes: p.notes, was: d.was, places: places() };
  });
  const base = () => data()?.parts[active()]?.base ?? 0;
  const total = () => (sheet()?.page.h ?? 0) + (2 * PAD) / gap();
  const maxTop = () => Math.max(0, total() * gap() - size().h);
  const scroll = (to: number) => { const v = clamp(to, 0, maxTop()), moved = Math.abs(v - top()) > 0.01; if (moved) setTop(v); return moved; };
  watch(() => [sheet(), size().h] as const, () => scroll(top()));

  // follow the playhead down the page, until the user scrolls away
  let held = false;
  // a press is being worked out: what is under the pointer stays there
  let still = false;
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
  const stopWriting = () => { stopEntry(); disarm(); };
  watch([() => props.tab, () => props.full, () => props.song, patId, chId], stopWriting, { defer: true });
  onCleanup(stopWriting);
  watch(() => (props.song || props.tab ? null : litNow(ctx, reading())), setLit);
  watch(reading, r => { if (r) keepOnStaff(r); }, { defer: true });
  // the page too: a line that a note has just begun is there only when it was read again
  watch([caret, reading], () => {
    untrack(() => {
      const c = caret(), r = reading(), s = c && r && systemOfStep(r.page, c.step);
      if (!s || still) return;
      if (s.h * gap() > size().h) return showStaff(s);
      if (s.y * gap() + PAD < top() || (s.y + s.h) * gap() + PAD > top() + size().h) scroll(s.y * gap() + PAD - 6);
    });
  }, { defer: true });
  /** Brings the selected channel's staves of a line into view, where the line is taller than the window. */
  const showStaff = (s: System) => {
    const a = s.staves[0], z = s.staves[s.staves.length - 1];
    if (!a) return;
    const from = (s.y + a.y - 3) * gap() + PAD, to = (s.y + z.y + 7) * gap() + PAD;
    if (from < top()) scroll(from); else if (to > top() + size().h) scroll(Math.min(from, to - size().h));
  };
  /** The line in the middle of the window. */
  const middle = () => { const r = reading(); return r && systemAt(r.page, (top() + size().h / 2 - PAD) / gap()); };
  // when another one is selected, and when the page is there at all (it was read, the window has a
  // size); not when it is read again after an edit
  const onStaff = createMemo(() => (sheet() ? data()?.parts[active()]?.ch ?? -1 : -2));
  watch(onStaff, () => untrack(() => { const s = (props.full || props.song) && !still ? middle() : null; if (s && s.h * gap() > size().h) showStaff(s); }));

  // where to go once the page is there: the place the Song score was left at, or the notes a click
  // on it opened
  let reveal: number | null = untrack(() => (props.song ? songSpot : null));
  watch(() => props.song, on => { if (on) reveal = songSpot; }, { defer: true });
  watch(() => [sheet(), size().h] as const, ([s]) => {
    if (!s || reveal == null) return;
    const to = systemOfStep(s.page, reveal), a = to && untrack(onStaff) >= 0 ? partOf(s.page, active(), 0).systems[s.page.systems.indexOf(to)] : undefined;
    reveal = null;
    if (!to || to.y * s.gap + PAD + to.h * s.gap <= size().h) return;
    scroll(to.y * s.gap + PAD - 6);
    if (a && to.h * s.gap > size().h) showStaff(a);
  });
  watch(top, () => untrack(() => {
    const s = props.song && data()?.song && sheet(), at = s && systemAt(s.page, (top() + 8) / s.gap);
    if (at && reveal == null) songSpot = at.time[0].step;
  }), { defer: true });

  // ---- drawing
  let raf = 0;
  const [frame, setFrame] = createSignal(0);
  const paint = () => {
    const { w, h } = size(), r = reading(), all = sheet()?.page;
    if (!w || !h) return;
    fitCanvas(cv, w, h);
    const g = cv.getContext('2d')!, dpr = dprOf(cv), look = lookNow();
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    if (r && all) {
      const sel: ReadonlySet<number> = props.song ? new Set() : ctx.sel(), of = base(), onPage = (evs: ReadonlySet<number>) => (of ? new Set([...evs].map(e => e + of)) : evs), gone = moving()?.gone;
      g.setTransform(dpr, 0, 0, dpr, PAD * dpr, 0);
      paintPage(g, all, gap(), offTop(), h, look, sel.size ? { ev: onPage(eventsOf(r, ctx, i => sel.has(i))), colour: look.accent } : undefined, gone && onPage(gone), { part: active(), colour: look.accent });
    }
    setFrame(f => f + 1);
  };
  const offTop = () => { const dpr = dprOf(cv); return Math.round((top() - PAD) * dpr) / dpr; };
  const lookNow = () => ({ ink: T.fgHi, line: rgba(T.fg3, 0.62), dim: T.fg4, paper: T.bg1, bad: T.amber, font: SANS, accent: T.blueHi, loop: T.green, head: T.fgHi });
  const colours = createMemo(() => (data()?.parts ?? []).map(p => S.project.channels?.find(c => c.id === p.ch)?.color ?? T.fgHi));
  effect(() => {
    reading(); size(); top(); ctx.sel(); moving()?.gone; themeVersion(); void fonts.epoch; ctx.notes(); ctx.ch();
    if (!raf) raf = requestAnimationFrame(() => { raf = 0; untrack(paint); });
  });
  onCleanup(() => { cancelAnimationFrame(raf); releaseCanvases(cv, over); });

  const bars = createMemo(() => { const r = reading(); ctx.notes(); return r && !props.song ? spans(r, ctx, ctx.sel()) : []; });
  let drawn: unknown[] = [];
  const paintOver = (at: number) => {
    const { w, h } = size(), r = reading(), page = sheet()?.page;
    if (!w || !h) return;
    const loop = props.transport.loop(), start = props.transport.start();
    const now = [frame(), at, bars(), moving(), box2(), write(), loop?.a, loop?.b, start, ctx.lastLen(), themeVersion(), top(), r, ctx.notes(), caret(), armed()];
    if (now.every((v, i) => v === drawn[i]) && drawn.length) return;
    drawn = now;
    fitCanvas(over, w, h);
    const g = over.getContext('2d')!, dpr = dprOf(over);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    if (!r || !page) return;
    g.setTransform(dpr, 0, 0, dpr, PAD * dpr, 0);
    const id = tuning();
    drawOverlay(g, gap(), offTop(), h, {
      page, r, base: base(), lit: k => colours()[k], notes: ctx.notes(), ch: ctx.ch(), tuning: id && TUNINGS[id], bars: bars(), moving: moving(), box: box2(), write: moving() ? null : write(),
      start: start == null ? null : start * 4, loop: loop && { a: loop.a * 4, b: loop.b * 4 }, at, len: ctx.lastLen(), acc: armed(), caret: caret(),
    }, lookNow());
  };
  onMount(() => onCleanup(addFrameTask(() => untrack(() => {
    if (U.mixView) return;
    const beat = props.transport.at(), at = beat < 0 ? -1 : beat * 4, r = reading();
    if (at >= 0 && r && U.follow && !held && !dragging) {
      const s = systemOfStep(r.page, at);
      if (s && s.h * gap() > size().h) {
        // a line taller than the window: the next one, with the same instruments in view
        const on = middle();
        if (on && on !== s) scroll(top() + (s.y - on.y) * gap());
      } else if (s && ((s.y * gap() + PAD < top()) || ((s.y + s.h) * gap() + PAD > top() + size().h))) scroll(s.y * gap() + PAD - 6);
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
    if (!e.altKey) for (const m of s.measures) for (const x of [m.x0, m.x1]) if (Math.abs(p.x - x) * gap() < 7) return (x === m.x1 ? m.to : m.from) / 4;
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
  const down = (e: PointerEvent) => { still = true; try { pressed(e); } finally { still = false; } };
  const pressed = (e: PointerEvent) => {
    if (panDrag(e, () => ({ x: 0, y: top() }), (_, y) => { byHand(); scroll(y); })) return;
    const s = strip(e);
    if (s) return stripDown(e, s);
    setWrite(null);
    if (props.song) return songDown(e);
    if (props.full && !take(e)) return;
    if (e.button === 0 && e.isPrimary) { props.onPress(e); cv.setPointerCapture?.(e.pointerId); }
    const staff = caret() && e.button === 0 && !e.ctrlKey && !e.metaKey ? surface.spot(e)?.staff?.staff : undefined;
    clicked = staff == null ? null : () => { const r = reading(); if (r) entryClicked(ctx, r, staff); };
    press(surface, e);
  };
  /** The pattern the Song score shows under a point: a note's own, else the one that plays that
   *  instrument there. */
  const songAt = (e: { clientX: number; clientY: number }): Opened | null => {
    const d = data(), page = sheet()?.page, at = under(e), part = at && d?.parts[at.part];
    if (!d?.song || !page || !part || at.name) return null;
    const p = point(e), s = systemAt(page, p.y)!, y = p.y - s.y, clips = S.project.clips;
    let head: Head | null = null, off = Infinity;
    for (const h of s.heads) {
      const dx = Math.max(0, Math.abs(p.x - h.x) - h.w / 2), dy = Math.max(0, Math.abs(y - h.y) - h.box), away = Math.hypot(dx, dy);
      if (dx <= 0.35 && dy <= 0.25 && away < off) { off = away; head = h; }
    }
    if (head) {
      const of = d.parts[head.on.part], clip = clips.find(c => c.id === of.clips![head.e.noteIx!]);
      return clip ? { clip, ch: of.ch, note: of.notes[head.e.noteIx!] } : null;
    }
    const beat = stepOfX(s, p.x) / 4;
    const clip = clips.find(c => c.kind === 'pat' && !c.muted && !S.project.tracks[c.track]?.muted && beat >= c.start && beat < c.start + c.len && S.project.patterns.find(x => x.id === c.ref)?.notes.some(n => n.ch === part.ch && !n.muted));
    return clip ? { clip, ch: part.ch, note: null } : null;
  };
  /** A click opens the pattern; a press on a name selects its channel. */
  const songDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    const at = under(e), part = at && data()?.parts[at.part];
    if (at?.name && part) return ctx.switchChannel(part.ch);
    const x = e.clientX, y = e.clientY, o = songAt(e);
    let gone = false;
    track(ev => { gone ||= Math.hypot(ev.clientX - x, ev.clientY - y) > 4; }, () => {
      if (gone) return;
      if (!o) return ctx.say(t('b.pr.songGap'));
      const pat = S.project.patterns.find(p => p.id === o.clip.ref);
      // where in the pattern the click was, to show that place
      const page = sheet()!.page, at = stepOfX(systemAt(page, point(e).y)!, point(e).x) / 4;
      props.onOpen(o);
      reveal = pat ? mod(at - o.clip.start + o.clip.offset, pat.len) * 4 : null;
    });
  };
  /** The instrument under the pointer of a full score, and whether it is before the staves, where the name is. */
  const under = (e: { clientX: number; clientY: number }): { part: number; name: boolean } | null => {
    const page = sheet()?.page, p = point(e), s = page && systemAt(page, p.y);
    return s ? { part: partAt(s, p.y - s.y), name: p.x < s.left } : null;
  };
  /** A press on another instrument selects its channel first, as a click on its button in the
   *  rack does. True = the press goes on: it is on this instrument, or on a note. On an empty
   *  place of another staff it only selects, so changing instruments never writes a note. */
  const take = (e: PointerEvent): boolean => {
    const at = under(e), part = at && data()?.parts[at.part];
    if (!at || !part) return true;
    const writing = caret(), other = at.part !== active();
    if (other) ctx.switchChannel(part.ch);
    if (at.name) { if (e.button === 0 && dblCheck('scoreName' + part.ch)) props.onAlone(); return false; }
    if (!other) return true;
    const r = reading(), p = surface.spot(e);
    // the caret comes along
    if (writing && r && p?.staff && e.button === 0) enterAt(ctx, r, writeStep(p, Math.max(1, ctx.snap()), r), p.staff.staff);
    return !!r && !!p && !!hitHead(r, ctx, p);
  };
  const move = (e: PointerEvent) => {
    if (e.buttons || dragging) return;
    let cursor = 'pointer', next: Over['write'] = null;
    const at = props.full || props.song ? under(e) : null, of = props.song && !strip(e) && !at?.name ? songAt(e) : null;
    const title = at?.name ? names()[at.part] ?? '' : of ? t('b.pr.songOpen', { name: S.project.patterns.find(p => p.id === of.clip.ref)?.name ?? '' }) : '';
    if (props.song && !strip(e) && !at?.name && !of) cursor = 'default';
    if (box.title !== title) box.title = title;
    if (!props.song && !strip(e) && (!at || (at.part === active() && !at.name))) { const h = hover(surface, e); cursor = h.cursor; next = h.write ?? null; }
    const was = write();
    if (next?.x !== was?.x || next?.y !== was?.y || next?.sys !== was?.sys || next?.staff !== was?.staff) setWrite(next);
    if (over.parentElement!.style.cursor !== cursor) over.parentElement!.style.cursor = cursor;
  };
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) { byHand(); return zoomBy(Math.pow(1.0015, -(e.deltaY || e.deltaX)), e.clientY - cv.getBoundingClientRect().top); }
    if (!props.song && wheel(surface, e)) return;
    byHand(); scroll(top() + (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 30 : 0.9));
  };
  onMount(() => {
    // a release over another program never comes back: the window losing focus ends the drag
    const w = winOf(cv);
    w.addEventListener('blur', endGesture);
    onCleanup(() => { w.removeEventListener('blur', endGesture); dragCursor(null); });
  });
  props.ref({
    entry: () => { if (!props.song) toggleEntry(ctx, reading()); },
    accidental: a => { if (!props.song && !props.tab) pressAccidental(ctx, reading(), a); },
    show: step => { byHand(); reveal = step; },
    key: e => {
      if ((e.key === 'PageUp' || e.key === 'PageDown') && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        e.preventDefault(); e.stopPropagation(); byHand();
        scroll(top() + (e.key === 'PageUp' ? -0.85 : 0.85) * size().h);
        return true;
      }
      return !props.song && (entryKey(surface, e) || key(surface, e));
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
  const label = () => { const d = data(); return d && many(d) ? t(d.song ? 'b.pr.toSong' : 'b.pr.toFull') + ': ' + names().join(', ') : t(props.tab ? 'b.pr.toTab' : 'b.pr.toScore') + ': ' + ctx.ch().name + ', ' + (d?.parts[0].notes.length ?? 0); };
  const headsNow = (): { i: number; x: number; y: number; string?: number; ch?: Id; step?: number }[] => {
    const r = reading(), b = cv.getBoundingClientRect(), d = data(), page = sheet()?.page;
    if (d?.song && page) return page.systems.flatMap(s => s.heads.map(h => { const p = d.parts[h.on.part]; return { i: p.notes[h.e.noteIx!], ch: p.ch, step: h.e.onset, x: b.left + PAD + h.x * gap(), y: b.top + (s.y + h.y) * gap() - offTop() }; }));
    return r ? r.page.systems.flatMap(s => s.heads.map(h => ({ i: storedOf(r, ctx, h.ev), x: b.left + PAD + h.x * gap(), y: b.top + (s.y + h.y) * gap() - offTop(), string: h.string }))) : [];
  };
  const stavesNow = (): { ch: Id; staff: number; x: number; y: number }[] => {
    const page = sheet()?.page, b = cv.getBoundingClientRect(), d = data();
    return page && d ? page.systems.flatMap(s => s.staves.map(k => ({ ch: d.parts[k.part].ch, staff: k.staff, x: b.left + PAD + s.left * gap(), y: b.top + (s.y + k.y + 2) * gap() - offTop() }))) : [];
  };
  onMount(() => { Object.assign(box, { heads: headsNow, staves: stavesNow }); });

  return (
    <div class="scoreview">
      <div ref={box} class="scorepage" role="img" aria-label={label()} data-score-state={state()}
        onPointerDown={down} onPointerMove={move} onPointerLeave={() => setWrite(null)} onWheel={onWheel} onContextMenu={e => e.preventDefault()}>
        <canvas ref={cv} /><canvas ref={over} />
        <Show when={state() !== 'ready' && !data()}><div class="scoremsg" role="status">{state() === 'error' ? failed() : t('d.set.loading')}</div></Show>
        <Show when={state() === 'ready' && data()?.parts.length === 0}><div class="scoremsg" role="status">{t(props.song ? 'b.pr.songEmpty' : 'b.pr.fullEmpty')}</div></Show>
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
