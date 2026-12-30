// The stage: every singer where the mix has them, left to right, a row per part. Empty places show who
// would sing; those who do light up with their loudness, stand higher or lower with their pitch, and
// draw breath between phrases. Dragging across the stage spreads the choir (Width).
import { onCleanup, onMount } from '../lib/reactive';
import type { ChoirParam } from '../api/types';
import { choirParts, choirSeat, newSinger, PART_KEY, singerAt, type Part } from '../lib/choir';
import { t, type TranslationKey } from '../lib/i18n';
import { noteName } from '../lib/pitch';
import { autoTweak, type Tweak } from '../state/automation';
import { tele } from '../state/telemetry';
import { say } from '../state/ui';
import { track } from '../ui/drag';
import { addFrameTask, fitCanvas, releaseCanvases } from '../ui/frameLoop';
import { gestName, setOps, shown, type InstPanel } from './instPanel';

const PARTS: TranslationKey[] = ['d.ch.sopranos', 'd.ch.altos', 'd.ch.tenors', 'd.ch.basses'];
const SIDE = 62;

export function ChoirStage(props: { p: InstPanel<ChoirParam> }) {
  const p = props.p;
  let cv!: HTMLCanvasElement;
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const r = cv.getBoundingClientRect(), mid = r.left + SIDE + (r.width - 2 * SIDE) / 2, from = Math.max(24, Math.abs(e.clientX - mid)), w0 = shown(p, 'width');
    let g: Tweak | null = null;
    track(ev => {
      g ??= autoTweak(p.target('width'), gestName(p, 'width'), v => setOps(p, 'width', p.table.denorm('width', v)));
      g.move(p.table.norm('width', (w0 || 10) * Math.abs(ev.clientX - mid) / from));
      say(p.chan().name + ' · ' + t('d.ch.width').toLowerCase() + ' ' + p.text('width', shown(p, 'width')));
    }, () => { g?.end(); }, 'ew-resize', e.pointerId);
  };
  onMount(() => {
    const s = newSinger();
    let was = '', sang = false;
    const stop = addFrameTask(() => {
      const W = cv.clientWidth, H = cv.clientHeight; if (!W || !H) return;
      const c = p.state(), f = tele.frame.choirs.get(p.chan().id), width = shown(p, 'width');
      const key = [W, H, devicePixelRatio, c.section, c.voices, width].join();
      if (!f && !sang && key === was) return;
      sang = !!f; was = key;
      fitCanvas(cv, W, H);
      const g = cv.getContext('2d'); if (!g) return;
      const css = getComputedStyle(cv), ink = (n: string) => css.getPropertyValue(n).trim();
      g.setTransform(cv.width / W, 0, 0, cv.height / H, 0, 0);
      g.clearRect(0, 0, W, H);
      const parts = choirParts(c.section), row = (H - 22) / parts.length, n = Math.round(c.voices);
      const X = (x: number) => W / 2 + x * (W / 2 - SIDE), Y = (i: number) => 4 + row * (i + 0.5);
      // singers in two ranks, as large as leaves their heads apart
      const apart = n > 1 ? (0.84 * Math.max(0.5, width / 100) * (W / 2 - SIDE)) / (n - 1) : W, size = Math.max(5, Math.min(row * 0.26, 24, apart * 1.15));
      const rank = (k: number) => (n > 4 ? (k % 2 ? size * 0.4 : -size * 0.4) : 0), ranks = n > 4 ? [0, 1] : [0];
      const dim = ink('--gp-dim'), body = (x: number, y: number) => {
        g.beginPath(); g.arc(x, y - size * 0.62, size * 0.5, 0, 7);
        g.moveTo(x - size * 0.95, y + size * 0.95); g.bezierCurveTo(x - size * 0.95, y - size * 0.02, x + size * 0.95, y - size * 0.02, x + size * 0.95, y + size * 0.95);
      };
      // the floor: a line per row, and the middle of the mix
      g.lineWidth = 1; g.strokeStyle = ink('--ch-line'); g.beginPath();
      parts.forEach((_, i) => { const y = Math.round(Y(i) + size * 0.95) + 3.5; g.moveTo(SIDE - 8, y); g.lineTo(W - SIDE + 8, y); });
      g.moveTo(W / 2, 4); g.lineTo(W / 2, H - 18); g.stroke();
      g.font = '500 11px ' + ink('--sans'); g.textBaseline = 'middle'; g.fillStyle = dim;
      g.textAlign = 'center'; g.fillText(t('d.ch.left'), X(-1), H - 8); g.fillText(t('d.ch.right'), X(1), H - 8);
      const busy = [0, 0, 0, 0], names: Set<number>[] = [new Set(), new Set(), new Set(), new Set()];
      for (let i = 0; f && i < f.n; i++) { singerAt(f.cast, i, s); if (s.level > 0.05) { busy[s.part]++; names[s.part].add(Math.round(s.key)); } }
      g.textAlign = 'left';
      parts.forEach((part, i) => {
        g.fillStyle = busy[part] ? ink('--ch-part' + part) : dim;
        g.fillText(t(PARTS[part]), 8, Y(i));
        // places nobody sings from
        if (busy[part]) return;
        g.strokeStyle = dim; g.globalAlpha = 0.6;
        g.fillStyle = ink('--gp-black');
        for (const r of ranks) for (let k = r; k < n; k += ranks.length) { body(X(Math.max(-1, Math.min(1, choirSeat({ voices: n, width }, part, k)))), Y(i) + rank(k)); g.globalAlpha = 1; g.fill(); g.globalAlpha = 0.6; g.stroke(); }
        g.globalAlpha = 1;
      });
      g.textAlign = 'right';
      for (const r of ranks) for (let i = r; f && i < f.n; i += ranks.length) {
        singerAt(f.cast, i, s);
        const at = parts.indexOf(s.part as Part); if (at < 0) continue;
        const x = X(Math.max(-1, Math.min(1, s.seat))), y = Y(at) - Math.max(-1, Math.min(1, (s.key - PART_KEY[s.part]) / 12)) * row * 0.16 + rank(i);
        const color = ink('--ch-part' + s.part);
        if (s.inhales && s.level < 0.05) { body(x, y); g.strokeStyle = color; g.globalAlpha = 0.7; g.setLineDash([2, 2]); g.stroke(); g.setLineDash([]); g.globalAlpha = 1; continue; }
        g.fillStyle = color;
        // a glow round a few; round many it would only blur them
        if (n <= 4) { g.globalAlpha = 0.16 * s.level; g.beginPath(); g.arc(x, y, size * (1.2 + 0.7 * s.level), 0, 7); g.fill(); }
        body(x, y); g.globalAlpha = 1; g.fillStyle = ink('--gp-black'); g.fill(); g.lineWidth = 3; g.strokeStyle = g.fillStyle; g.stroke(); g.lineWidth = 1;
        g.fillStyle = color; g.globalAlpha = 0.2 + 0.8 * s.level; g.fill();
        // the mouth, open as it is
        g.globalAlpha = 1; g.fillStyle = ink('--gp-black'); g.beginPath();
        g.ellipse(x, y - size * 0.5, size * 0.17, Math.max(0.6, size * 0.24 * s.open * (1 - s.shut)), 0, 0, 7); g.fill();
      }
      parts.forEach((part, i) => {
        g.fillStyle = ink('--ch-part' + part);
        g.fillText([...names[part]].sort((a, b) => a - b).map(noteName).slice(0, 3).join(' '), W - 6, Y(i));
      });
    });
    onCleanup(() => { stop(); releaseCanvases(cv); });
  });
  return <canvas ref={cv} class="ch-stage" role="img" aria-label={t('d.ch.stageLabel', { n: Math.round(p.state().voices), parts: choirParts(p.state().section).map(x => t(PARTS[x])).join(', ') })} title={t('d.ch.stageTip')} onPointerDown={down} />;
}
