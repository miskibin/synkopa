// The painter of the Score view: the engraver's marks on a canvas, in the theme's ink. Only the
// systems in view are drawn, and everything that moves goes on a second canvas above
// (overlay.ts), so playback never repaints the page.
import { GLYPHS, type GlyphName } from './glyphs';
import type { Mark, Page, System } from './model';

export interface Ink { ink: string; line: string; dim: string; paper: string; bad: string; font: string }

const paths = new Map<GlyphName, Path2D>();
const pathOf = (g: GlyphName): Path2D => {
  let p = paths.get(g);
  if (!p) paths.set(g, p = new Path2D(GLYPHS[g].d));
  return p;
};

/** One glyph at (x, y) in staff spaces, on a context already scaled to them. */
export function drawGlyph(g: CanvasRenderingContext2D, name: GlyphName, x: number, y: number, k = 1): void {
  g.save();
  g.translate(x, y);
  // a brace grows with its staves but keeps its waist
  if (k !== 1) g.scale(name === 'brace' ? 1.6 : k, k);
  g.fill(pathOf(name));
  g.restore();
}

/** A level or upright line on whole device pixels: staff lines are equally thick and dark only
 *  when none of them falls between two rows. */
function crisp(g: CanvasRenderingContext2D, m: { x0: number; y0: number; x1: number; y1: number; w: number }): void {
  const { a: k, e, f } = g.getTransform(), w = Math.max(1, Math.round(m.w * k));
  g.save();
  g.setTransform(1, 0, 0, 1, 0, 0);
  if (m.y0 === m.y1) g.fillRect(m.x0 * k + e, Math.round(m.y0 * k + f - w / 2), (m.x1 - m.x0) * k, w);
  else {
    const top = Math.min(m.y0, m.y1), bottom = Math.max(m.y0, m.y1);
    g.fillRect(Math.round(m.x0 * k + e - w / 2), top * k + f, w, (bottom - top) * k);
  }
  g.restore();
}

export function drawMark(g: CanvasRenderingContext2D, m: Mark, ink: Ink): void {
  switch (m.t) {
    case 'glyph': drawGlyph(g, m.g, m.x, m.y, m.k); break;
    case 'line':
      if (m.x0 === m.x1 || m.y0 === m.y1) { crisp(g, m); break; }
      g.lineWidth = m.w; g.beginPath(); g.moveTo(m.x0, m.y0); g.lineTo(m.x1, m.y1); g.stroke();
      break;
    case 'beam':
      g.beginPath(); g.moveTo(m.x0, m.y0); g.lineTo(m.x1, m.y1); g.lineTo(m.x1, m.y1 + m.h); g.lineTo(m.x0, m.y0 + m.h); g.closePath(); g.fill();
      break;
    case 'tie': {
      // two arcs that meet in points: thick in the middle, thin at the ends
      const inset = Math.min((m.x1 - m.x0) * 0.3, 1.6), far = m.y + m.h * 1.33, near = far - 0.27 * Math.sign(m.h);
      g.beginPath(); g.moveTo(m.x0, m.y);
      g.bezierCurveTo(m.x0 + inset, far, m.x1 - inset, far, m.x1, m.y);
      g.bezierCurveTo(m.x1 - inset, near, m.x0 + inset, near, m.x0, m.y);
      g.fill();
      break;
    }
    case 'text': {
      g.font = `${m.dim ? 500 : 600} ${m.size}px ${ink.font}`;
      g.textAlign = m.left ? 'left' : m.name != null ? 'right' : 'center'; g.textBaseline = 'alphabetic';
      if (m.over) {
        const w = g.measureText(m.s).width, was = g.fillStyle;
        g.fillStyle = ink.paper; g.fillRect(m.x - w / 2 - 0.16, m.y - 0.6, w + 0.32, 1.2); g.fillStyle = was;
      }
      g.fillText(m.s, m.x, m.y + (m.left ? 0 : m.size * 0.36));
      break;
    }
  }
}

/** Runs `draw` with the context in the system's own staff spaces. */
export function onSystem(g: CanvasRenderingContext2D, s: System, gap: number, top: number, draw: () => void): void {
  g.save();
  g.translate(0, s.y * gap - top);
  g.scale(gap, gap);
  g.lineCap = 'butt';
  draw();
  g.restore();
}

/** The page's systems in view: `gap` px to a staff space, `top` the scroll offset in px. `tint`:
 *  events in another colour (the selection); what they share with others keeps the ink. `fade`: events a
 *  drag has picked up. `active`: the instrument whose name stands out. */
export function paintPage(g: CanvasRenderingContext2D, page: Page, gap: number, top: number, h: number, ink: Ink, tint?: { ev: ReadonlySet<number>; colour: string }, fade?: ReadonlySet<number>, active?: { part: number; colour: string }): void {
  for (const s of page.systems) {
    if ((s.y + s.h + 1) * gap < top || (s.y - 1) * gap > top + h) continue;
    onSystem(g, s, gap, top, () => {
      g.fillStyle = g.strokeStyle = ink.line;
      for (const m of s.lines) drawMark(g, m, ink);
      for (const m of s.marks) {
        g.fillStyle = g.strokeStyle = m.t === 'text' && m.bad ? ink.bad : m.t === 'text' && m.dim ? ink.dim : m.t === 'text' && m.name != null && m.name === active?.part ? active.colour : tint && m.ev?.length && m.ev.every(i => tint.ev.has(i)) ? tint.colour : ink.ink;
        g.globalAlpha = fade && m.ev?.length && m.ev.every(i => fade.has(i)) ? 0.22 : 1;
        drawMark(g, m, ink);
      }
      g.globalAlpha = 1;
    });
  }
}
