// The plane the vowels lie on, as phonetics draws it: tongue from front (left) to back, mouth from
// closed (top) to open. A drag moves the choir's vowel (one undo step, or one take of both while
// automation records); the small dots are the mouths of the parts that sing right now.
import { For } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import type { ChoirParam } from '../api/types';
import { gather, type Mouth, type Part } from '../lib/choir';
import { t } from '../lib/i18n';
import { CHOIR_LABEL_KEY } from '../lib/automation';
import { captureArmed, capturePair, noteManualTweak, paramMenu } from '../state/automation';
import { commit, Gesture } from '../state/edit';
import { tele } from '../state/telemetry';
import { openMenu, say } from '../state/ui';
import { dblCheck, track } from '../ui/drag';
import { addFrameTask } from '../ui/frameLoop';
import { gestName, setOps, shown, type InstPanel } from './instPanel';

/** Letter, tongue front 0..100, mouth open 0..100; the first five were measured, the rest lie between them. */
const VOWELS: [string, number, number, boolean][] = [
  ['i', 100, 0, true], ['e', 100, 40, true], ['a', 50, 100, true], ['o', 0, 45, true], ['u', 0, 0, true],
  ['ɨ', 50, 0, false], ['ə', 50, 50, false], ['æ', 88, 78, false], ['ɔ', 12, 78, false],
];
const at = (front: number, open: number) => ({ left: 100 - front + '%', top: open + '%' });

export function VowelPad(props: { p: InstPanel<ChoirParam> }) {
  const p = props.p, front = () => shown(p, 'front'), open = () => shown(p, 'open');
  const dots: HTMLElement[] = [];
  let glass!: HTMLDivElement;
  let finish: (() => void) | undefined;
  const targets = () => [p.target('front'), p.target('open')] as const;
  const put = (f: number, o: number) => p.write({ ...p.state(), preset: null, front: Math.round(f * 100), open: Math.round(o * 100) });
  const begin = () => {
    const [a, b] = targets();
    if (captureArmed()) return capturePair(t('d.ch.vowel'), a, b, p.chan().color);
    noteManualTweak(a); noteManualTweak(b);
    return null;
  };
  const tell = () => say(t('d.ch.vowelSay', { front: Math.round(front()), open: Math.round(open()) }));
  /** One move without a drag: a letter, the keyboard, the wheel. */
  const set = (f: number, o: number) => {
    if (finish) return;
    f = Math.max(0, Math.min(100, f)); o = Math.max(0, Math.min(100, o));
    const caps = begin();
    if (caps) { caps[0].move(f / 100); caps[1].move(o / 100); caps.forEach(k => k.end()); }
    else commit(put(f / 100, o / 100), t('d.ch.vowel'));
    tell();
  };
  const down = (e: PointerEvent) => {
    if (e.button !== 0 || finish) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement, r = el.getBoundingClientRect();
    el.focus({ preventScroll: true });
    if (e.altKey || dblCheck('chv' + p.chan().id)) return set(p.table.knob('front').def, p.table.knob('open').def);
    const caps = begin(), g = caps ? null : new Gesture(t('d.ch.vowel'));
    const move = (ev: PointerEvent) => {
      const x = (ev.clientX - r.left) / r.width, y = (ev.clientY - r.top) / r.height;
      // the letters are magnetic; Shift passes between them
      const hit = ev.shiftKey ? undefined : VOWELS.find(([, f, o]) => Math.hypot((x - 1 + f / 100) * r.width, (y - o / 100) * r.height) < 11);
      const f = hit ? hit[1] / 100 : 1 - Math.max(0, Math.min(1, x)), o = hit ? hit[2] / 100 : Math.max(0, Math.min(1, y));
      if (caps) { caps[0].move(f); caps[1].move(o); } else g!.update(put(f, o));
      tell();
    };
    move(e);
    const end = () => { finish = undefined; caps?.forEach(k => k.end()); g?.end(); };
    const cancel = track(move, end, 'grabbing', e.pointerId);
    finish = () => { cancel(); end(); };
  };
  const key = (e: KeyboardEvent) => {
    const d = { ArrowLeft: [1, 0], ArrowRight: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!d) return;
    e.preventDefault(); e.stopPropagation();
    const n = e.shiftKey ? 1 : 5;
    set(front() + d[0] * n, open() + d[1] * n);
  };
  /** Each axis has the menu of a knob: automation, MIDI, a typed value. */
  const menu = (e: MouseEvent) => {
    e.preventDefault();
    const x = e.clientX, y = e.clientY;
    openMenu(x, y, [
      { t: 'title', label: t('d.ch.vowel') },
      ...(['front', 'open'] as const).map(id => ({
        t: 'item' as const, label: t(CHOIR_LABEL_KEY[id]) + ' · ' + p.text(id, shown(p, id)),
        act: () => paramMenu(x, y, p.target(id), () => commit(setOps(p, id, p.table.knob(id).def), gestName(p, id)), p.chan().color),
      })),
    ]);
  };
  onMount(() => {
    const m: Mouth = { level: 0, front: 0, open: 0, shut: 0, inhales: false }, was = [0, 0, 0, 0];
    let lit = -1;
    const stop = addFrameTask(() => {
      const f = tele.frame.choirs.get(p.chan().id);
      if (!f && was.every(x => x === 0)) return;
      dots.forEach((el, i) => {
        gather(f?.cast, f?.n ?? 0, m, i as Part);
        if (m.level || was[i]) { el.style.opacity = String(Math.min(1, 1.4 * m.level) * (1 - 0.7 * m.shut)); }
        if (m.level) { el.style.left = (1 - m.front) * 100 + '%'; el.style.top = m.open * 100 + '%'; }
        was[i] = m.level;
      });
      // the window is lit from behind by those who sing
      const light = Math.round(20 * Math.max(...was)) / 20;
      if (light !== lit) { lit = light; glass.style.setProperty('--light', String(Math.min(1, 0.45 + 0.7 * light))); }
    });
    onCleanup(() => { finish?.(); stop(); });
  });
  return (
    <div class="ch-plane">
      <div class="ch-rose" ref={glass} aria-hidden="true" style={{ '--x': 19 + 0.62 * (100 - front()) + '%', '--y': 17 + 0.7 * open() + '%' }} />
      <div class="ch-pad" role="group" tabindex="0" aria-label={t('d.ch.vowelLabel', { front: Math.round(front()), open: Math.round(open()) })} title={t('d.ch.vowelTip')} onPointerDown={down} onKeyDown={key} onContextMenu={menu}>
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true"><path d="M0 0H100V45L50 100L0 40Z" /><path d="M50 0V100M0 40L50 50L100 45" /></svg>
        <div class="ch-at" style={at(front(), open())} />
        <For each={[0, 1, 2, 3]}>{i => <i class="ch-live" style={{ '--part': `var(--ch-part${i})` }} ref={el => { dots[i] = el; }} />}</For>
        <For each={VOWELS}>{([name, f, o, main]) => (
          <span class={['ch-vowel', { main, on: Math.hypot(front() - f, open() - o) < 8 }]} style={at(f, o)}>{name}</span>
        )}</For>
      </div>
    </div>
  );
}
