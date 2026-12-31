// What moves over the page: the playhead and the notes it sounds, the loop and the start marker
// over the bar numbers, the selection's lengths, and the notes a drag is moving. Redrawn on its
// own canvas, so the page below stays as it was painted.
import type { Channel, Note, NotationEvent } from '../../api/types';
import { keyOf } from '../../lib/pattern';
import { chosenName, naturalAt, type Accidental } from '../../lib/spell';
import type { Box } from '../roll/types';
import { signGlyph } from './accidental';
import { HEAD_W } from './bar';
import { HANDLE, type Moving, type Reading, type Span } from './edit';
import type { GlyphName } from './glyphs';
import { BAND, TAB_GAP } from './engrave';
import { keyAlter, midiToDia, systemOfStep, xOfStep, yOfDia, type Mark, type Page, type StaffBox, type System } from './model';
import { drawGlyph, drawMark, onSystem, type Ink } from './paint';

export interface Look extends Ink { accent: string; loop: string; head: string }
export interface Over {
  /** The whole page, and what is edited on it: the same, or one instrument of a full score. */
  page: Page; r: Reading;
  /** The colour an instrument's sounding notes light up in. */
  lit: (part: number) => string;
  /** The page's number of the edited instrument's first event. */
  base: number; notes: readonly Note[]; ch: Channel; tuning: readonly number[] | null;
  bars: readonly Span[]; moving: Moving | null; box: Box | null;
  write: { sys: System; x: number; y: number; staff: StaffBox | null; label: string } | null;
  /** Steps: where playback starts, its loop, and where it is (−1 = stopped). */
  start: number | null; loop: { a: number; b: number } | null; at: number;
  /** Length of the next note written, for its head. */
  len: number;
  /** The accidental it gets. */
  acc: Accidental | null;
  /** Where the keyboard writes. */
  caret: { step: number; staff: number } | null;
}

const headOf = (len: number): GlyphName => (len >= 16 ? 'headWhole' : len >= 8 ? 'headHalf' : 'headBlack');
const bar = (g: CanvasRenderingContext2D, x0: number, x1: number, y: number, h: number) => {
  g.beginPath(); g.roundRect(x0, y - h / 2, Math.max(0.3, x1 - x0), h, h / 2); g.fill();
};

/** A head on a staff with the ledger lines it needs. */
function head(g: CanvasRenderingContext2D, b: StaffBox, x: number, y: number, glyph: GlyphName, ink: string, line: string): void {
  g.fillStyle = line;
  for (let l = b.y - 1; l >= y - 0.01; l--) g.fillRect(x - HEAD_W / 2 - 0.35, l - 0.08, HEAD_W + 0.7, 0.16);
  for (let l = b.y + 5; l <= y + 0.01; l++) g.fillRect(x - HEAD_W / 2 - 0.35, l - 0.08, HEAD_W + 0.7, 0.16);
  g.fillStyle = ink;
  drawGlyph(g, glyph, x - HEAD_W / 2, y);
}

/** The marks one event has to itself, by event: what lights up when it sounds. */
const owned = new WeakMap<System, Map<number, Mark[]>>();
function marksOf(sys: System): Map<number, Mark[]> {
  let by = owned.get(sys);
  if (!by) {
    owned.set(sys, by = new Map());
    for (const m of sys.marks) if (m.ev?.length === 1 && m.t !== 'line') { const l = by.get(m.ev[0]); if (l) l.push(m); else by.set(m.ev[0], [m]); }
  }
  return by;
}

export const soundsAt = (e: NotationEvent, step: number): boolean => !e.rest && step >= e.onset - 1e-6 && step < e.onset + e.lenSteps - 1e-6;

/** A stored note as it is now, on every staff of its system it is written on. */
function drawNote(g: CanvasRenderingContext2D, o: Over, sys: System, n: Note, step: number, staff: number | undefined, string: number | undefined, look: Look): void {
  const x = xOfStep(sys, step), end = step + n.len, stop = sys.time[sys.time.length - 1].step, midi = keyOf(n, o.ch), f = o.r.score.fifths;
  const x1 = Math.max(x + HEAD_W, xOfStep(sys, Math.min(end, stop)) - (end < stop ? HANDLE : 0.4));
  const five = sys.staves.filter(b => b.staff), on = five.find(b => b.staff === staff) ?? five[0];
  for (const b of sys.staves) {
    if (b.staff) {
      if (b !== on) continue;
      const d = chosenName(midi, n.spell)?.d ?? midiToDia(midi, f), y = yOfDia(b, x, d), alter = midi - naturalAt(d), natural = keyAlter(f, ((d % 7) + 7) % 7);
      g.fillStyle = look.accent; g.globalAlpha = 0.25; bar(g, x, x1, y, 0.7); g.globalAlpha = 1;
      head(g, b, x, y, headOf(n.len), look.accent, look.accent);
      if (alter !== natural) { drawGlyph(g, signGlyph(alter), x - HEAD_W / 2 - 1.2, y); }
    } else if (o.tuning) {
      const s = n.string != null && n.string <= o.tuning.length && midi >= o.tuning[n.string - 1] ? n.string - 1 : string ?? o.tuning.findIndex(t => t <= midi);
      if (s < 0) continue;
      const y = b.y + s * b.gap;
      g.fillStyle = look.accent; g.globalAlpha = 0.25; bar(g, x, x1, y, 0.7); g.globalAlpha = 1;
      drawMark(g, { t: 'text', s: String(midi - o.tuning[s]), x, y, size: TAB_GAP * 1.06, over: true }, look);
    }
  }
}

/** Draws everything over the systems in view. */
export function drawOverlay(g: CanvasRenderingContext2D, gap: number, top: number, h: number, o: Over, look: Look): void {
  const { page, score, places, notes: ix } = o.r, px = 1 / gap;
  const now = o.at >= 0 ? systemOfStep(o.page, o.at) : undefined, writing = o.caret && systemOfStep(page, o.caret.step);
  // where the notes being dragged were written
  const from = new Map<number, { staff: number; string?: number }>();
  if (o.moving?.idx.length) {
    const selected = new Set(o.moving.idx);
    score.events.forEach((e, k) => {
      if (e.noteIx != null && !from.has(ix[e.noteIx]) && selected.has(ix[e.noteIx])) from.set(ix[e.noteIx], { staff: e.staff, string: places.get(k)?.string });
    });
  }
  for (const [k, sys] of page.systems.entries()) {
    const all = o.page.systems[k];
    if ((sys.y + sys.h + 1) * gap < top || (sys.y - 1) * gap > top + h) continue;
    const first = sys.time[0].step, stop = sys.time[sys.time.length - 1].step;
    onSystem(g, sys, gap, top, () => {
      const foot = all.staves[all.staves.length - 1], head0 = all.staves[0].y, low = foot.y + (foot.lines - 1) * foot.gap;
      const { loop, start } = o;
      if (loop && loop.b > first && loop.a < stop) {
        const a = xOfStep(sys, Math.max(loop.a, first)) - (loop.a <= first ? HEAD_W / 2 : 0), b = xOfStep(sys, Math.min(loop.b, stop));
        g.fillStyle = look.loop; g.globalAlpha = 0.18; g.fillRect(a, 0.1, b - a, BAND - 0.4); g.globalAlpha = 1;
        if (loop.a >= first) g.fillRect(a, 0.1, 1.5 * px, BAND - 0.4);
        if (loop.b <= stop) g.fillRect(b - 1.5 * px, 0.1, 1.5 * px, BAND - 0.4);
      }
      if (start != null && start >= first && start < stop) {
        const x = xOfStep(sys, start), k = 5 * px;
        g.fillStyle = look.loop; g.beginPath(); g.moveTo(x - k, BAND - 0.3 - k * 1.3); g.lineTo(x + k, BAND - 0.3 - k * 1.3); g.lineTo(x, BAND - 0.3); g.closePath(); g.fill();
      }
      if (!o.moving) for (const b of o.bars) {
        if (b.sys !== sys) continue;
        g.fillStyle = look.accent; g.globalAlpha = 0.22; bar(g, b.x0, b.x1, b.y, 0.7);
        g.globalAlpha = 1;
        if (b.end) g.fillRect(b.x1 - px, b.y - 0.5, 2 * px, 1);
      }
      if (all === now) {
        const by = marksOf(all), base = o.base;
        for (const e of all.heads) if (soundsAt(e.e, o.at) && !o.moving?.gone.has(e.ev - base)) {
          g.fillStyle = g.strokeStyle = o.lit(e.on.part);
          for (const m of by.get(e.ev) ?? []) drawMark(g, m, look);
        }
        g.fillStyle = look.head; g.globalAlpha = 0.85;
        g.fillRect(xOfStep(sys, o.at) - 0.75 * px, head0 - 1, 1.5 * px, low - head0 + 2);
        g.globalAlpha = 1;
      }
      if (o.caret && sys === writing) {
        const five = sys.staves.filter(b => b.staff), b = five.find(x => x.staff === o.caret!.staff) ?? five[0];
        if (b) {
          // past the last bar it waits at the closing line: the next note makes the pattern longer
          const x = xOfStep(sys, o.caret.step) - (o.caret.step < stop - 1e-6 ? HEAD_W / 2 + 0.25 : -0.4);
          g.fillStyle = look.accent;
          g.globalAlpha = 0.2; g.fillRect(x, b.y - 1, HEAD_W + 0.5, 6);
          g.globalAlpha = 1; g.fillRect(x - px, b.y - 1, 2 * px, 6);
        }
      }
      if (o.write && o.write.sys === sys) {
        const { x, y, staff, label } = o.write;
        g.globalAlpha = 0.45;
        if (staff) {
          head(g, staff, x, y, headOf(o.len), look.accent, look.accent);
          if (o.acc != null) drawGlyph(g, signGlyph(o.acc), x - HEAD_W / 2 - 1.2, y);
        }
        else { g.fillStyle = look.accent; drawMark(g, { t: 'text', s: label, x, y, size: TAB_GAP * 1.06, over: true }, look); }
        g.globalAlpha = 1;
      }
      if (o.moving) for (const i of o.moving.idx) {
        const n = o.notes[i];
        if (!n || systemOfStep(page, n.step + o.moving.rep) !== sys) continue;
        const was = from.get(i);
        drawNote(g, o, sys, n, n.step + o.moving.rep, o.moving.staff || was?.staff, was?.string, look);
      }
    });
  }
  if (o.box) {
    const { x0, y0, x1, y1 } = o.box;
    g.fillStyle = g.strokeStyle = look.accent; g.lineWidth = 1;
    g.globalAlpha = 0.12; g.fillRect(x0 * gap, y0 * gap - top, (x1 - x0) * gap, (y1 - y0) * gap);
    g.globalAlpha = 0.8; g.strokeRect(x0 * gap, y0 * gap - top, (x1 - x0) * gap, (y1 - y0) * gap); g.globalAlpha = 1;
  }
}
