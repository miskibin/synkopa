// The Synkopa Guitar's picture, playable: press a string at a fret, drag along it for a slurred line
// or across the strings to strum. Strings and fingers move as the engine's do (telemetry `guitars`);
// the mark over the soundhole is the right hand (Position). At rest nothing is drawn.
import { onCleanup, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import type { GuitarParam } from '../api/types';
import { drawGuitar, drawStrings, follow, fretAt, neck, newHand, pluckAt, pluckOf, type Neck } from '../lib/fretboard';
import { FRETS, OPEN, STRINGS } from '../lib/guitar';
import { t } from '../lib/i18n';
import { noteName } from '../lib/pitch';
import { wakeFrames } from '../lib/wake';
import { autoTweak } from '../state/automation';
import { tele } from '../state/telemetry';
import { say } from '../state/ui';
import { track } from '../ui/drag';
import { motionOK } from '../ui/editMotion';
import { addFrameTask, fitCanvas, Layer, releaseCanvases } from '../ui/frameLoop';
import { dprOf } from '../ui/surfaces';
import { art, picture } from '../ui/art';
import bench from '../art/guitar/bench.webp';
import body from '../art/guitar/body.webp';
import bridge from '../art/guitar/bridge.webp';
import neckArt from '../art/guitar/neck.webp';
import rosette from '../art/guitar/rosette.webp';
import { gestName, setOps, shown, type InstPanel } from './instPanel';

const LEGATO = 24;
const pictures = () => ({ bench: picture(bench), body: picture(body), rosette: picture(rosette), neck: picture(neckArt), bridge: picture(bridge) });
type Spot = { string: number; fret: number };

export function FretboardView(props: { p: InstPanel<GuitarParam> }) {
  const p = props.p;
  let cv!: HTMLCanvasElement;
  const still = new Layer(), m = newHand();
  let n: Neck | null = null, was = '', moving = true, over: Spot | null = null, grip = false, down: Spot | null = null, slur = false;

  const key = (q: Spot) => OPEN[q.string] + q.fret;
  const send = (k: number, on: boolean, string?: number) => {
    wakeFrames();
    be().typingNote({ ch: p.chan().id, key: k, vel: 0.8, on, string }).catch(e => { if (on) say(t('b.pk.fail', { err: String(e) })); });
  };
  const legato = (on: boolean) => { if (slur !== on) { slur = on; send(LEGATO, on); } };
  const press = (q: Spot | null) => {
    if (q && down && q.string === down.string && q.fret === down.fret) return;
    const old = down;
    // along the string the finger stays down: a hammer-on or a pull-off
    legato(!!q && !!old && q.string === old.string);
    down = q;
    if (q) { send(key(q), true, STRINGS - q.string); say(p.chan().name + ' · ' + noteName(key(q)) + ' · ' + t('d.gt.spot', { string: STRINGS - q.string, fret: q.fret })); }
    if (old && (!q || key(old) !== key(q))) send(key(old), false);
  };
  const release = () => { if (down) { press(null); legato(false); } };
  const at = (e: PointerEvent) => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top] as const; };
  const onMark = (x: number) => !!n && Math.abs(x - pluckAt(n, shown(p, 'pluck'))) < 8;

  const start = (e: PointerEvent) => {
    if (e.button !== 0 || !n) return;
    const [x, y] = at(e);
    if (onMark(x)) {
      const q = n, off = x - pluckAt(q, shown(p, 'pluck')), left = cv.getBoundingClientRect().left;
      const g = autoTweak(p.target('pluck'), gestName(p, 'pluck'), v => setOps(p, 'pluck', p.table.denorm('pluck', v)));
      e.preventDefault(); grip = true; wakeFrames();
      track(ev => {
        g.move(p.table.norm('pluck', pluckOf(q, ev.clientX - left - off)));
        say(p.chan().name + ' · ' + t(p.label.pluck).toLowerCase() + ' ' + p.text('pluck', shown(p, 'pluck')));
      }, () => { grip = false; g.end(); }, 'ew-resize', e.pointerId);
      return;
    }
    const q = fretAt(n, x, y); if (!q) return;
    cv.setPointerCapture(e.pointerId); over = null; press(q);
  };
  const move = (e: PointerEvent) => {
    if (!n || grip) return;
    const [x, y] = at(e), q = fretAt(n, x, y);
    if (down) { if (q) press(q); return; }
    const mark = onMark(x);
    cv.style.cursor = mark ? 'ew-resize' : q ? 'pointer' : 'default';
    over = mark ? null : q; wakeFrames();
  };

  onMount(() => {
    const stop = addFrameTask(now => {
      const W = cv.clientWidth, H = cv.clientHeight; if (!W || !H) return;
      const time = motionOK() ? now / 1000 : 0;
      const change = follow(m, tele.frame.guitars.get(p.chan().id) ?? null, time), pluck = shown(p, 'pluck'), mute = shown(p, 'mute') / 100, dpr = dprOf(cv);
      const is = [W, H, dpr, pluck, mute, over?.string, over?.fret, grip, !!time, art.epoch].join();
      if (is === was && !moving && change < 0.01) return;
      moving = change >= 0.01; if (moving) wakeFrames();
      if (!n || n.w !== W || n.h !== H) n = neck(W, H);
      was = is;
      fitCanvas(cv, W, H);
      const g = cv.getContext('2d'), q = n; if (!g) return;
      const back = still.get(W, H, 'e' + art.epoch, x => drawGuitar(x, q, pictures()), dpr);
      g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, cv.width, cv.height);
      if (back) g.drawImage(back as CanvasImageSource, 0, 0);
      g.setTransform(cv.width / W, 0, 0, cv.height / H, 0, 0);
      drawStrings(g, q, m, { pluck, mute, over, grip }, time);
    });
    onCleanup(() => { release(); stop(); releaseCanvases(cv, still); });
  });

  return (
    <canvas ref={cv} class="gt-view" role="img" aria-label={t('d.gt.viewLabel', { n: FRETS })} title={t('d.gt.viewTip')}
      onPointerDown={start} onPointerMove={move} onPointerLeave={() => { over = null; wakeFrames(); }}
      onPointerUp={release} onPointerCancel={release} onLostPointerCapture={release} />
  );
}
