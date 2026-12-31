// The stage: the choir on its risers, each part a block in the order the mix has them, every singer in
// one fixed place that lights up with their voice; the notes stand under each part. Soloists (this
// channel with one voice, or the project's other choir channels that sing one line) stand in front,
// larger and in a light of their own. Dragging across the stage spreads the choir (Width).
import { onCleanup, onMount } from '../lib/reactive';
import type { Channel, ChoirParam } from '../api/types';
import { choirParts, choirPlaces, isSoloist, newSinger, singerAt, type Part, type Place } from '../lib/choir';
import { t, type TranslationKey } from '../lib/i18n';
import { noteName } from '../lib/pitch';
import { wakeFrames } from '../lib/wake';
import { autoTweak, type Tweak } from '../state/automation';
import { channels } from '../state/pattern';
import { tele } from '../state/telemetry';
import { say } from '../state/ui';
import { track } from '../ui/drag';
import { motionOK } from '../ui/editMotion';
import { addFrameTask, fitCanvas, releaseCanvases } from '../ui/frameLoop';
import { dprOf } from '../ui/surfaces';
import { theme } from '../ui/theme';
import { gestName, setOps, shown, type InstPanel } from './instPanel';

const PARTS: TranslationKey[] = ['d.ch.sopranos', 'd.ch.altos', 'd.ch.tenors', 'd.ch.basses'];
type ChoirChannel = Extract<Channel, { kind: 'choir' }>;

/** What a place shows, eased from frame to frame: how loud, how open the mouth, drawing breath. */
interface Look { level: number; open: number; breath: number; toLevel: number; toOpen: number; toBreath: number }
const look = (): Look => ({ level: 0, open: 0, breath: 0, toLevel: 0, toOpen: 0, toBreath: 0 });

export function ChoirStage(props: { p: InstPanel<ChoirParam> }) {
  const p = props.p;
  let cv!: HTMLCanvasElement;
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const r = cv.getBoundingClientRect(), mid = r.left + r.width / 2, from = Math.max(24, Math.abs(e.clientX - mid)), w0 = shown(p, 'width');
    let g: Tweak | null = null;
    track(ev => {
      g ??= autoTweak(p.target('width'), gestName(p, 'width'), v => setOps(p, 'width', p.table.denorm('width', v)));
      g.move(p.table.norm('width', (w0 || 10) * Math.abs(ev.clientX - mid) / from));
      say(p.chan().name + ' · ' + t('d.ch.width').toLowerCase() + ' ' + p.text('width', shown(p, 'width')));
    }, () => { g?.end(); }, 'ew-resize', e.pointerId);
  };
  onMount(() => {
    const s = newSinger(), names: Set<number>[] = [new Set(), new Set(), new Set(), new Set()];
    let was = '', last = 0, moving = false, sounded = false, places: Place[] = [], looks: Look[] = [], fronts: Look[] = [];
    let color: string[] = [], dim = '', black = '', line = '', ink = '', font = '';
    const hear = (l: Look) => {
      if (s.level > l.toLevel) { l.toLevel = s.level; l.toOpen = s.open * (1 - s.shut); }
      if (s.inhales && s.level < 0.05) l.toBreath = 1;
    };
    const stop = addFrameTask(now => {
      const W = cv.clientWidth, H = cv.clientHeight; if (!W || !H) return;
      const c = p.state(), id = p.chan().id, width = shown(p, 'width'), f = tele.frame.choirs.get(id), n = Math.round(c.voices), parts = choirParts(c.section);
      const own = isSoloist(c), solos = own ? [] : channels().filter((x): x is ChoirChannel => x.kind === 'choir' && x.id !== id && isSoloist(x.choir));
      const key = [W, H, dprOf(cv), theme.epoch, c.section, n, width, ...solos.flatMap(x => [x.id, x.name, x.choir.section])].join('|'), fresh = key !== was;
      const sounds = !!f || solos.some(x => tele.frame.choirs.has(x.id)), ended = sounded && !sounds;
      sounded = sounds;
      if (!sounds && !ended && !moving && !fresh) return;
      if (fresh) {
        was = key;
        const css = getComputedStyle(cv), v = (x: string) => css.getPropertyValue(x).trim();
        color = [0, 1, 2, 3].map(i => v('--ch-part' + i)); dim = v('--gp-dim'); black = v('--gp-black'); line = v('--ch-line'); ink = v('--gp-ink'); font = v('--sans');
        const old = places, kept = looks;
        places = choirPlaces(parts, n, width, W, solos.length ? H * 0.45 : H - 34);
        // whoever stays in the choir keeps singing while its size changes
        looks = places.map(q => kept[old.findIndex(o => o.part === q.part && o.i === q.i)] ?? look());
        fronts = solos.map((_, i) => fronts[i] ?? look());
      }
      const dt = Math.max(0, Math.min(0.1, (now - last) / 1000)); last = now;
      for (const l of looks) l.toLevel = l.toOpen = l.toBreath = 0;
      for (const l of fronts) l.toLevel = l.toOpen = l.toBreath = 0;
      for (const x of names) x.clear();
      for (let i = 0; f && i < f.n; i++) {
        singerAt(f.cast, i, s);
        if (s.level > 0.05) names[s.part].add(Math.round(s.key));
        const at = places.findIndex(q => q.part === s.part && q.i === s.i);
        if (at >= 0) hear(looks[at]);
      }
      const front = solos.map((x, i) => {
        const e = tele.frame.choirs.get(x.id); let note = '';
        for (let j = 0; e && j < e.n; j++) { singerAt(e.cast, j, s); hear(fronts[i]); if (s.level > 0.05) note = noteName(Math.round(s.key)); }
        return note;
      });
      moving = false;
      for (const l of [...looks, ...fronts]) {
        const to = (x: number, goal: number, tau: number) => (Math.abs(goal - x) < 0.004 || !motionOK() ? goal : goal + (x - goal) * Math.exp(-dt / tau));
        l.level = to(l.level, l.toLevel, l.toLevel > l.level ? 0.05 : 0.14); l.open = to(l.open, l.toOpen, 0.05); l.breath = to(l.breath, l.toBreath, 0.08);
        if (l.level !== l.toLevel || l.open !== l.toOpen || l.breath !== l.toBreath) moving = true;
      }
      if (moving) wakeFrames();

      fitCanvas(cv, W, H);
      const g = cv.getContext('2d'); if (!g) return;
      g.setTransform(cv.width / W, 0, 0, cv.height / H, 0, 0);
      g.clearRect(0, 0, W, H);
      g.textAlign = 'center'; g.textBaseline = 'middle';
      const person = (x: number, y: number, size: number, l: Look, hue: string) => {
        const up = l.breath * size * 0.07; // shoulders rise with the breath
        g.beginPath(); g.arc(x, y - size * 0.62 - up, size * 0.5, 0, 7);
        g.moveTo(x - size * 0.95, y + size * 0.95); g.bezierCurveTo(x - size * 0.95, y - size * 0.02 - up, x + size * 0.95, y - size * 0.02 - up, x + size * 0.95, y + size * 0.95); g.closePath();
        g.globalAlpha = 1; g.fillStyle = black; g.fill(); g.lineWidth = 2.5; g.strokeStyle = black; g.stroke();
        g.fillStyle = hue; g.globalAlpha = 0.2 + 0.8 * l.level; g.fill();
        g.lineWidth = 1; g.strokeStyle = hue; g.globalAlpha = 0.35 + 0.4 * l.breath; g.stroke();
        g.globalAlpha = 1; g.fillStyle = black; g.beginPath();
        g.ellipse(x, y - size * 0.45 - up, size * 0.17, Math.max(0.5, size * 0.24 * l.open), 0, 0, 7); g.fill();
      };
      // a soloist's light: a beam from above and the pool it makes on the floor
      const light = (x: number, y: number, size: number, l: Look, hue: string, top: number) => {
        const a = 0.25 + 0.75 * l.level, floor = y + size * 0.95, beam = g.createLinearGradient(0, top, 0, floor);
        beam.addColorStop(0, 'transparent'); beam.addColorStop(1, hue);
        g.fillStyle = beam; g.globalAlpha = 0.2 * a; g.beginPath();
        g.moveTo(x - size * 0.35, top); g.lineTo(x + size * 0.35, top); g.lineTo(x + size * 1.7, floor); g.lineTo(x - size * 1.7, floor); g.fill();
        g.fillStyle = hue; g.globalAlpha = 0.3 * a; g.beginPath(); g.ellipse(x, floor, size * 1.7, size * 0.26, 0, 0, 7); g.fill(); g.globalAlpha = 1;
      };
      const said = (x: number, y: number, name: string, note: string, hue: string, room: number) => {
        g.font = '500 11px ' + font; g.fillStyle = note ? hue : dim; g.fillText(name, x, y, room);
        g.font = '600 12px ' + font; g.fillStyle = ink; if (note) g.fillText(note, x, y + 15, room);
      };

      if (own) light(places[0].x, places[0].y, places[0].size, looks[0], color[places[0].part], 0);
      else {
        g.lineWidth = 1; g.strokeStyle = line;
        for (const r of new Set(places.map(q => q.row))) {
          g.beginPath();
          places.filter(q => q.row === r).forEach((q, i) => { const y = q.y + q.size * 0.95 + 1.5; if (i) g.lineTo(q.x, y); else { g.moveTo(q.x - q.size, y); g.lineTo(q.x, y); } });
          g.stroke();
        }
      }
      for (let r = Math.max(...places.map(q => q.row)); r >= 0; r--) places.forEach((q, i) => { if (q.row === r) person(q.x, q.y, q.size, looks[i], color[q.part]); });
      const under = Math.max(...places.map(q => q.y + q.size * 0.95)) + 13;
      for (const part of parts) {
        const mine = places.filter(q => q.part === part), x = (mine[0].x + mine[mine.length - 1].x) / 2;
        said(x, under, t(PARTS[part]), [...names[part]].sort((a, b) => a - b).map(noteName).slice(0, 3).join(' '), color[part], W / parts.length - 6);
      }
      const each = W / Math.max(1, solos.length), size = Math.min((H - under - 50) / 2.1, each * 0.3, 34);
      solos.forEach((x, i) => {
        const cx = each * (i + 0.5), cy = H - 32 - size * 0.95, hue = color[choirParts(x.choir.section)[0] as Part];
        light(cx, cy, size, fronts[i], hue, under + 18); person(cx, cy, size, fronts[i], hue);
        said(cx, H - 21, each < 30 ? '' : x.name, front[i], hue, each - 8);
      });
    });
    onCleanup(() => { stop(); releaseCanvases(cv); });
  });
  return <canvas ref={cv} class="ch-stage" role="img" aria-label={t('d.ch.stageLabel', { n: Math.round(p.state().voices), parts: choirParts(p.state().section).map(x => t(PARTS[x])).join(', ') })} title={t('d.ch.stageTip')} onPointerDown={down} />;
}
