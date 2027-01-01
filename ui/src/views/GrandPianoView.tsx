// The Synkopa Piano's picture: an open grand whose strings, dampers and keys move as the engine's
// do (telemetry `pianos`), and whose keyboard plays. At rest nothing is drawn.
import { onCleanup, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import type { Id } from '../api/types';
import { drawGrand, drawMotion, follow, keyAt, newMotion, scene, type Scene } from '../lib/grandPiano';
import { t } from '../lib/i18n';
import { wakeFrames } from '../lib/wake';
import { tele } from '../state/telemetry';
import { say } from '../state/ui';
import { motionOK } from '../ui/editMotion';
import { addFrameTask, fitCanvas, Layer, releaseCanvases } from '../ui/frameLoop';
import { dprOf } from '../ui/surfaces';
import { art, picture } from '../ui/art';
import casting from '../art/piano/casting.webp';
import lacquer from '../art/piano/lacquer.webp';
import sheens from '../art/piano/sheens.webp';
import spruce from '../art/piano/spruce.webp';

const pictures = () => ({ casting: picture(casting), lacquer: picture(lacquer), sheens: picture(sheens), spruce: picture(spruce) });

export function GrandPianoView(props: { chan: Id; lid: () => number; pedal: () => number }) {
  let cv!: HTMLCanvasElement;
  const still = new Layer(), m = newMotion();
  const held = new Set<number>();
  let sc: Scene | null = null, scKey = '', moving = true, down: number | null = null;

  const send = (key: number, vel: number, on: boolean) => {
    if (on) held.add(key); else held.delete(key);
    wakeFrames();
    be().typingNote({ ch: props.chan, key, vel, on }).catch(e => { if (on) say(t('b.pk.fail', { err: String(e) })); });
  };
  const release = () => { if (down != null) { const k = down; down = null; send(k, 0, false); } };
  const play = (e: PointerEvent) => {
    const r = cv.getBoundingClientRect(), h = sc && keyAt(sc, e.clientX - r.left, e.clientY - r.top);
    if (!h || h.key === down) return;
    release();
    down = h.key;
    send(h.key, Math.round((0.3 + 0.7 * h.v) * 100) / 100, true);
  };

  onMount(() => {
    const offMidi = be().on('midi-note', ev => { if (ev.note.on) held.add(ev.note.key); else held.delete(ev.note.key); wakeFrames(); });
    const stop = addFrameTask(now => {
      const W = cv.clientWidth, H = cv.clientHeight;
      if (!W || !H) return;
      const f = tele.frame.pianos.get(props.chan), pedal = Math.max(f?.pedal ?? 0, props.pedal());
      const change = follow(m, f?.strings ?? null, pedal, k => held.has(k));
      const dpr = dprOf(cv), key = W + 'x' + H + '@' + dpr + 'l' + Math.round(props.lid() * 100) + 'e' + art.epoch;
      const fresh = key !== scKey;
      if (!fresh && !moving && change < 0.01) return;
      moving = change >= 0.01;
      if (moving) wakeFrames();
      if (fresh) { scKey = key; sc = scene(W, H, props.lid(), 0); }
      fitCanvas(cv, W, H);
      const g = cv.getContext('2d');
      if (!g || !sc) return;
      const s = sc, back = still.get(W, H, key, x => drawGrand(x, s, pictures()), dpr);
      g.setTransform(1, 0, 0, 1, 0, 0);
      if (back) g.drawImage(back as CanvasImageSource, 0, 0);
      g.setTransform(cv.width / W, 0, 0, cv.height / H, 0, 0);
      drawMotion(g, s, m, motionOK() ? now / 1000 : 0);
    });
    onCleanup(() => { release(); stop(); void offMidi.then(un => un()); releaseCanvases(cv, still); });
  });

  return (
    <canvas ref={cv} class="gp-view" role="img" aria-label={t('d.gp.viewLabel')} title={t('d.gp.viewTip')}
      onPointerDown={e => { if (e.button !== 0) return; cv.setPointerCapture(e.pointerId); play(e); }}
      onPointerMove={e => { if (down != null) play(e); }}
      onPointerUp={release} onPointerCancel={release} onLostPointerCapture={release} />
  );
}
