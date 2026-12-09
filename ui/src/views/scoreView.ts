// The Piano Roll's Score view (issue #540, part 2): one channel's played notes as notation on
// the same time axis as the roll — measure 1 stays where the bar ruler's "1" is, the playhead
// keeps its line. Read-only in this pass: a click selects the note under a notehead. The
// notation itself is the engine's (notation.rs `notate_split` via the `staff_view` read);
// this file only draws what it says, with hand-drawn glyphs so no music font is needed.
import { rgba, T, theme } from '../ui/theme';
import type { Channel, Id, Note, NotationEvent, NotationScore } from '../api/types';
import { keyOf } from '../lib/pattern';
import { rollPalette, rollX, type RollGeo } from './patternDraw';

/** Staff line gap (px): a staff is 32 px tall, a grand staff 104 with the separation. */
const GAP = 8, STAFF_H = GAP * 4, STAFF_SEP = 40;
/** One diatonic position: letter 0 = C … 6 = B, so E4 = 30 (the treble staff's bottom line)
 *  and G2 = 18 (the bass staff's). Every y on a staff hangs off its bottom line. */
const dia = (letter: number, octave: number) => octave * 7 + letter;
const TREBLE_BOTTOM = dia(2, 4), BASS_BOTTOM = dia(4, 2);
const TREBLE_MID = dia(6, 4), BASS_MID = dia(1, 3); // B4 / D3: stems flip at the middle line
/** Key-signature accidental width (px): up to seven of them between clef and time signature. */
const KS_W = 8;
/** The fixed header's width past the keyboard column: brace, clef, key signature, time signature. */
export const scoreHeadW = (fifths: number) => 36 + (fifths ? Math.abs(fifths) * KS_W + 4 : 0) + 24;

/** The staves drawn for a layout: the ones events sit on, or — with nothing notated at all —
 *  the layout's own. An empty grand shows both staves, an empty Treble just the treble. */
function stavesOf(layout: 'grand' | 'treble' | 'bass', score: NotationScore): (1 | 2)[] {
  const used = new Set(score.events.map(e => e.staff));
  const both: (1 | 2)[] = [1, 2];
  return layout === 'grand' ? (used.size ? both.filter(s => used.has(s)) : both) : layout === 'treble' ? [1] : [2];
}

export interface ScorePlane {
  /** The staves drawn, top first, each placed: `top` is its top line's y. */
  staves: { staff: 1 | 2; top: number; bottomD: number; midD: number }[];
  /** The block's height and top (the barlines and the brace span it). */
  blockH: number; blockTop: number;
}
/** Vertical placement: the block is centred in the canvas (a single staff when that is all
 *  the layout or the music uses). Pure, so hit tests read the same geometry the painter drew. */
export function scorePlane(H: number, layout: 'grand' | 'treble' | 'bass', score: NotationScore): ScorePlane {
  const staves = stavesOf(layout, score);
  const blockH = staves.length * STAFF_H + (staves.length - 1) * STAFF_SEP;
  const blockTop = Math.max(6, Math.round((H - blockH) / 2));
  return {
    staves: staves.map((staff, i) => ({
      staff, top: blockTop + i * (STAFF_H + STAFF_SEP),
      bottomD: staff === 1 ? TREBLE_BOTTOM : BASS_BOTTOM,
      midD: staff === 1 ? TREBLE_MID : BASS_MID,
    })),
    blockH, blockTop,
  };
}

const diaOf = (e: NotationEvent) => dia(e.step ?? 0, e.octave ?? 4);
/** A notehead's centre: x on the shared time axis, y on its staff (a diatonic half-gap per step). */
export const scoreHead = (G: RollGeo, P: ScorePlane, e: NotationEvent) => {
  const s = P.staves.find(s => s.staff === e.staff) ?? P.staves[0];
  return { x: rollX(G, e.onset), y: s.top + STAFF_H - (diaOf(e) - s.bottomD) * (GAP / 2) };
};

/** The pattern note a notated event came from: same pitch, and the event's onset — quantized
 *  onto the engine's 48-unit division by the notation — at or inside the note's span. The
 *  quantization can move the drawn onset up to half a division (1/8 of a 1/16 step) off the
 *  stored start, so the match tolerates that much in both directions instead of the roll's
 *  exact-hit epsilon (an Alt-placed note at step 0.21875 notates at 0.25 and would not be
 *  found by `noteAt`, which the click and the selection colouring share). */
const QUANT_SLACK = 0.26;
export function scoreNoteAt(notes: readonly Note[], ch: Id, chan: Channel | undefined, midi: number, onset: number): number {
  for (let i = notes.length - 1; i >= 0; i--) {
    const n = notes[i];
    if (n.ch !== ch) continue;
    const start = keyOf(n, chan) === midi ? n.step : -1;
    if (start < 0) continue;
    if (onset >= start - QUANT_SLACK && onset < start + Math.max(n.len, QUANT_SLACK)) return i;
  }
  return -1;
}

/** The events sounding at `step` (the playhead's beat in steps), noteheads only. */
export function soundingEvents(score: NotationScore, step: number): NotationEvent[] {
  return score.events.filter(e => !e.rest && e.onset <= step && step < e.onset + e.lenSteps);
}

/** The notehead nearest (x, y) within reach, for click-to-select. */
export function scoreHit(G: RollGeo, P: ScorePlane, score: NotationScore, x: number, y: number): { onset: number; midi: number; noteIx: number | null } | null {
  let best: { onset: number; midi: number; noteIx: number | null } | null = null, bestD = 18 * 18;
  for (const e of score.events) {
    if (e.rest || e.step == null) continue;
    const h = scoreHead(G, P, e), dx = x - h.x, dy = y - h.y, d = dx * dx + dy * dy;
    if (d < bestD) { bestD = d; best = { onset: e.onset, midi: e.midi ?? 60, noteIx: e.noteIx ?? null }; }
  }
  return best;
}

// ---- glyphs (hand-drawn: no music font to load, the same shapes in every theme) -------------

/** The accidental glyph `e` shows, drawn at (x, y) centre — a sharp, a flat or a natural. */
function drawAccidental(g: CanvasRenderingContext2D, kind: NonNullable<NotationEvent['accidental']>, x: number, y: number, color: string) {
  g.strokeStyle = color; g.fillStyle = color;
  g.lineWidth = 1.2; g.beginPath();
  if (kind === 'sharp') {
    for (const dx of [-1.6, 1.6]) { g.moveTo(x + dx - 0.7, y - 4.4); g.lineTo(x + dx + 0.7, y + 4.4); }
    for (const dy of [-1.8, 1.8]) { g.moveTo(x - 3.2, y + dy - 0.9); g.lineTo(x + 3.2, y + dy - 1.9); }
    g.stroke();
  } else if (kind === 'flat') {
    g.moveTo(x - 0.6, y - 4.8); g.lineTo(x - 0.6, y + 4.6);
    g.stroke();
    g.beginPath(); g.moveTo(x - 0.6, y + 0.4);
    g.bezierCurveTo(x + 3.6, y - 1.4, x + 3.4, y + 3.4, x - 0.6, y + 4.4);
    g.stroke();
  } else { // natural: the two verticals restore, the slants say "back to the key's own"
    g.moveTo(x - 1.8, y - 4.2); g.lineTo(x - 1.8, y + 4.2);
    g.moveTo(x + 1.8, y - 4.2); g.lineTo(x + 1.8, y + 4.2);
    g.moveTo(x - 1.8, y - 1.2); g.lineTo(x + 1.8, y - 2.6);
    g.moveTo(x - 1.8, y + 2.6); g.lineTo(x + 1.8, y + 1.2);
    g.stroke();
  }
}

/** One flag of a stem: a filled sweep from the tip, at `k` (0, 1, …) of the stack. */
function drawFlag(g: CanvasRenderingContext2D, x: number, y: number, up: boolean, k: number, color: string) {
  const dir = up ? -1 : 1;
  g.fillStyle = color; g.beginPath();
  g.moveTo(x, y + dir * k * GAP * 0.95);
  g.quadraticCurveTo(x + GAP * 1.7, y + dir * (k * GAP * 0.95 + GAP * 0.55), x + GAP * 0.95, y + dir * (k * GAP * 0.95 + GAP * 2.1));
  g.quadraticCurveTo(x + GAP * 1.15, y + dir * (k * GAP * 0.95 + GAP * 1.0), x, y + dir * (k * GAP * 0.95 + GAP * 1.05));
  g.closePath(); g.fill();
}

/** A rest, drawn at `x` on `s`'s staff. Whole/measure rests hang under the 4th line, half
 *  rests sit on the middle one; the short ones stand between the middle two lines. */
function drawRest(g: CanvasRenderingContext2D, e: NotationEvent, x: number, s: ScorePlane['staves'][number], color: string) {
  g.fillStyle = color; g.strokeStyle = color;
  const mid = s.top + GAP * 2;
  const t = e.noteType;
  if (e.measureRest || t === 'whole' || t === 'breve') {
    g.fillRect(x - GAP * 0.9, s.top + GAP + 0.5, GAP * 1.8, GAP * 0.55);
  } else if (t === 'half') {
    g.fillRect(x - GAP * 0.9, mid - GAP * 0.55 - 0.5, GAP * 1.8, GAP * 0.55);
  } else if (t === 'quarter') {
    g.lineWidth = 1.7; g.lineCap = 'round'; g.beginPath();
    g.moveTo(x + 1.5, mid - GAP * 1.6);
    g.bezierCurveTo(x + 4, mid - GAP * 0.4, x - 3.5, mid + GAP * 0.1, x + 1, mid + GAP * 0.6);
    g.bezierCurveTo(x + 3.5, mid + GAP * 1.0, x - 2.5, mid + GAP * 1.3, x - 3, mid + GAP * 1.9);
    g.stroke();
  } else {
    // eighth and shorter: a blob at the top with one tail stroke per flag level
    const n = t === '16th' ? 2 : t === '32nd' ? 3 : 1;
    g.lineWidth = 1.4; g.beginPath();
    g.moveTo(x - 2.5, mid + GAP * 2.2); g.lineTo(x + 2.5, mid - GAP * 1.5);
    g.stroke();
    for (let i = 0; i < n; i++) {
      g.beginPath(); g.arc(x - 2.5, mid - GAP * 1.5 + i * GAP * 0.8, 1.6, 0, Math.PI * 2); g.fill();
    }
  }
}

/** The clefs: a stylized G curl on the treble, the F hook and its two dots on the bass. */
function drawClef(g: CanvasRenderingContext2D, staff: 1 | 2, x: number, top: number, color: string) {
  g.strokeStyle = color; g.fillStyle = color; g.lineWidth = 1.5; g.lineCap = 'round';
  if (staff === 1) {
    // the G curl sweeps from the top loop down past the G4 line (the 2nd from bottom) to a hook
    const cx = x + 8, yBot = top + STAFF_H + 6;
    g.beginPath();
    g.moveTo(cx + 2, yBot - 4);
    g.bezierCurveTo(cx + 6, yBot + 1, cx - 3, yBot + 2, cx - 2, yBot - 5);
    g.bezierCurveTo(cx - 1, yBot - 11, cx + 5, yBot - 15, cx + 4, yBot - 22);
    g.bezierCurveTo(cx + 3, yBot - 28, cx - 5, yBot - 27, cx - 4, yBot - 21);
    g.bezierCurveTo(cx - 3, yBot - 15, cx + 6, yBot - 12, cx + 3, yBot - 4);
    g.stroke();
    g.beginPath(); g.arc(cx + 4, yBot - 26, 1.3, 0, Math.PI * 2); g.fill();
  } else {
    // the F hook: a dot on the F3 line, a bowl swinging left of it, the two dots right of it
    const fy = top + GAP * 3;
    g.beginPath();
    g.moveTo(x + 6, fy - GAP * 1.6);
    g.bezierCurveTo(x - 1, fy - GAP * 1.1, x - 1, fy + GAP * 1.3, x + 6, fy + GAP * 0.9);
    g.stroke();
    g.beginPath(); g.arc(x + 6, fy - GAP * 1.6, 1.6, 0, Math.PI * 2); g.fill();
    for (const dy of [-GAP * 0.5, GAP * 0.5]) { g.beginPath(); g.arc(x + 10, fy + dy, 1.3, 0, Math.PI * 2); g.fill(); }
  }
}

/** The grand staff's brace: a shallow S joining the two staves. */
function drawBrace(g: CanvasRenderingContext2D, x: number, top: number, bottom: number, color: string) {
  g.strokeStyle = color; g.lineWidth = 1.6; g.beginPath();
  const mid = (top + bottom) / 2;
  g.moveTo(x + 3, top);
  g.bezierCurveTo(x - 2, top + 10, x + 4, mid - 8, x, mid);
  g.bezierCurveTo(x + 4, mid + 8, x - 2, bottom - 10, x + 3, bottom);
  g.stroke();
}

// ---- the painter -----------------------------------------------------------------------------

export interface ScoreOpts {
  layout: 'grand' | 'treble' | 'bass';
  ch: Channel;
  /** The channel's notes with their pattern indices (`chanNotes`): a selected event is found
   *  by pitch and onset — the engine's `noteIx` counts played notes (loops expanded, sorted),
   *  not pattern indices, so it must not meet the selection directly. */
  notes: readonly { n: Note; i: number }[];
  /** Selected notes (indices into the pattern's notes, the roll's own selection). */
  sel: Set<number>;
  /** The pattern's bar in steps: where each measure's barline falls. */
  barSteps: number;
}

/** The pattern note an event notates (see `scoreNoteAt`): −1 when the note is gone (an edit
 *  raced the notation) — drawn unselected. */
const patternIx = (o: ScoreOpts, e: NotationEvent) =>
  e.midi == null ? -1 : scoreNoteAt(o.notes.map(x => x.n), o.ch.id, o.ch, e.midi, e.onset);

/**
 * Draws the score over `W`×`H`. `G.kw` must be the keyboard column PLUS the header width
 * ([`scoreHeadW`]): the notes' time axis starts after the fixed clef block, so measure 1
 * and the bar ruler's "1" agree. The header is repainted over the scrolled content, notes
 * scroll under it as they do under the keyboard column.
 */
export function drawScore(g: CanvasRenderingContext2D, W: number, H: number, score: NotationScore, G: RollGeo, o: ScoreOpts) {
  const P = rollPalette();
  g.fillStyle = P.white; g.fillRect(0, 0, W, H);
  const plane = scorePlane(H, o.layout, score);
  const ink = theme.light ? T.fg : T.fgHi;
  const line = rgba(ink, theme.light ? 0.5 : 0.42), bar = rgba(ink, theme.light ? 0.3 : 0.26);
  const noteColor = (e: NotationEvent) => {
    const i = patternIx(o, e);
    return i >= 0 && o.sel.has(o.notes[i].i) ? o.ch.color : theme.light ? T.fg2 : T.fgHi;
  };

  // scrolled content first: the staff lines, then barlines over them, then the events (notes and rests)
  const top = plane.staves[0].top, bottom = plane.staves[plane.staves.length - 1].top + STAFF_H;
  const m0 = Math.max(0, Math.floor(G.sx / G.pps / o.barSteps) - 1);
  const nm = score.measures.length;
  g.fillStyle = line;
  for (const s of plane.staves) for (let i = 0; i <= 4; i++) g.fillRect(0, Math.round(s.top + i * GAP) + 0.5, W, 1);
  g.fillStyle = bar;
  for (let m = m0; m <= nm; m++) {
    const x = Math.round(rollX(G, m * o.barSteps));
    if (x < G.kw - 1 || x > W) continue;
    g.fillRect(x, top, 1, plane.blockH);
  }
  const heads: { e: NotationEvent; x: number; y: number; d: number }[] = [];
  for (const e of score.events) {
    const x = rollX(G, e.onset);
    if (x < G.kw - GAP * 3 || x > W + GAP * 3) continue;
    if (e.rest) {
      const s = plane.staves.find(s => s.staff === e.staff);
      if (s) drawRest(g, e, x + GAP * 0.7, s, noteColor(e));
      continue;
    }
    const { x: hx, y: hy } = scoreHead(G, plane, e);
    // a layout change can outrun the next notation read: an event whose staff the plane does
    // not draw (the old grand score while Treble is chosen) is skipped, not dereferenced
    const s = plane.staves.find(s => s.staff === e.staff);
    if (!s) continue;
    const d = diaOf(e);
    // ledger lines: one short line per line position past the staff — the walk starts at the
    // first real line position outside the staff (bottomD ± 2) so an off-parity d (B3 on the
    // treble) still draws only the C4 line above it, never one through the notehead
    if (d < s.bottomD || d > s.bottomD + 8) {
      g.fillStyle = line;
      if (d < s.bottomD) for (let dd = s.bottomD - 2; dd >= d; dd -= 2) {
        const y = s.top + STAFF_H - (dd - s.bottomD) * (GAP / 2);
        g.fillRect(hx - GAP * 1.15, Math.round(y) - 0.5, GAP * 2.3, 1);
      }
      else for (let dd = s.bottomD + 10; dd <= d; dd += 2) {
        const y = s.top + STAFF_H - (dd - s.bottomD) * (GAP / 2);
        g.fillRect(hx - GAP * 1.15, Math.round(y) - 0.5, GAP * 2.3, 1);
      }
    }
    heads.push({ e, x: hx, y: hy, d });
  }
  for (const { e, x, y, d } of heads) {
    const col = noteColor(e);
    const whole = e.noteType === 'whole' || e.noteType === 'breve';
    const hollow = whole || e.noteType === 'half';
    const rx = GAP * (whole ? 0.95 : 0.68), ry = GAP * 0.5;
    g.fillStyle = col; g.strokeStyle = col; g.lineWidth = 1.3;
    g.beginPath();
    g.ellipse(x, y, rx, ry, -0.32, 0, Math.PI * 2);
    if (hollow) g.stroke(); else g.fill();
    // stem: up on the right below the middle line, down on the left above it (whole notes none)
    const up = d < (plane.staves.find(s => s.staff === e.staff)?.midD ?? TREBLE_MID);
    const stemX = up ? x + rx - 0.7 : x - rx + 0.7, tipY = y + (up ? -1 : 1) * GAP * 3.4;
    if (!whole) {
      g.beginPath(); g.moveTo(stemX, y - 0.5); g.lineTo(stemX, Math.round(tipY) + 0.5); g.stroke();
      const flags = e.noteType === 'eighth' ? 1 : e.noteType === '16th' ? 2 : e.noteType === '32nd' ? 3 : 0;
      for (let k = 0; k < flags; k++) drawFlag(g, stemX, Math.round(tipY), up, k, col);
    }
    for (let i = 0; i < e.dots; i++) { g.beginPath(); g.arc(x + rx * 2 + 2.5 + i * GAP * 0.6, y - GAP * 0.22, 1.1, 0, Math.PI * 2); g.fill(); }
    if (e.tuplet) {
      g.font = 'italic 600 10px "Geist Mono Variable", "Geist Mono", monospace';
      g.fillStyle = rgba(ink, 0.85);
      g.fillText('3', x + (up ? GAP * 0.9 : -GAP * 1.2), tipY + (up ? -GAP * 0.6 : GAP * 1.4));
      g.fillStyle = col;
    }
    if (e.accidental) drawAccidental(g, e.accidental, x - rx - GAP * 1.1, y, col);
  }
  // ties: an arc from each chain's first piece to the piece that stops it (same note, same staff)
  const first: Map<number, { x: number; y: number; staff: 1 | 2; d: number }> = new Map();
  for (const h of heads) {
    if (h.e.noteIx == null) continue;
    if (h.e.tieStop && first.has(h.e.noteIx)) {
      const a = first.get(h.e.noteIx)!;
      if (a.staff === h.e.staff && h.x > a.x) {
        const up = a.d < (plane.staves.find(s => s.staff === a.staff)?.midD ?? TREBLE_MID);
        const dir = up ? -1 : 1;
        g.strokeStyle = rgba(theme.light ? T.fg : T.fgHi, 0.8); g.lineWidth = 1.2;
        g.beginPath();
        g.moveTo(a.x + GAP * 0.9, a.y + dir * GAP * 0.8);
        g.quadraticCurveTo((a.x + h.x) / 2, a.y + dir * GAP * 2.4, h.x - GAP * 0.9, h.y + dir * GAP * 0.8);
        g.stroke();
      }
    }
    if (!first.has(h.e.noteIx)) first.set(h.e.noteIx, { x: h.x, y: h.y, staff: h.e.staff, d: h.d });
  }

  // the fixed header: painted over the scrolled content, then the glyphs on redrawn staff lines
  const kw = G.kw;
  g.fillStyle = P.white; g.fillRect(0, 0, kw, H);
  g.fillStyle = line;
  for (const s of plane.staves) for (let i = 0; i <= 4; i++) g.fillRect(2, Math.round(s.top + i * GAP) + 0.5, kw - 2, 1);
  g.fillRect(Math.round(kw - 1.5), top, 1, plane.blockH); // the header's own opening barline
  const inkHead = rgba(ink, theme.light ? 0.85 : 0.8);
  if (plane.staves.length === 2) drawBrace(g, 5, top, bottom, inkHead);
  for (const s of plane.staves) drawClef(g, s.staff, 11, s.top, inkHead);
  // key signature: the sharp/flat order, an octave lower on the bass staff (treble d − 14)
  if (score.fifths) {
    const SHARP_D = [38, 35, 39, 36, 33, 37, 34], FLAT_D = [34, 37, 33, 36, 32, 35, 30];
    const order = score.fifths > 0 ? SHARP_D : FLAT_D;
    const kind = score.fifths > 0 ? 'sharp' : 'flat';
    for (const s of plane.staves) {
      const glyph: NonNullable<NotationEvent['accidental']> = kind;
      for (let i = 0; i < Math.min(Math.abs(score.fifths), 7); i++) {
        const d = order[i] + (s.staff === 2 ? -14 : 0);
        const y = s.top + STAFF_H - (d - s.bottomD) * (GAP / 2);
        drawAccidental(g, glyph, 32 + i * KS_W, y, inkHead);
      }
    }
  }
  // time signature: the two numbers stacked over the staff's halves
  const tsX = kw - 16;
  g.font = '600 13px "Geist Mono Variable", "Geist Mono", monospace';
  g.fillStyle = inkHead; g.textAlign = 'center';
  for (const s of plane.staves) {
    g.fillText(String(score.timeNum), tsX, s.top + GAP * 1.9);
    g.fillText(String(score.timeDen), tsX, s.top + GAP * 3.6);
  }
  g.textAlign = 'left';
}
