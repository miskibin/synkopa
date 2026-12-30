// The inside of the singing mouth, cut in half and facing the vowels beside it: tongue, jaw, lips and
// breath follow the singers of the engine, the loudest most; at rest it shows the vowel they are given.
import { onCleanup, onMount } from '../lib/reactive';
import type { Id } from '../api/types';
import { gather, type Mouth } from '../lib/choir';
import { t } from '../lib/i18n';
import { wakeFrames } from '../lib/wake';
import { tele } from '../state/telemetry';
import { motionOK } from '../ui/editMotion';
import { addFrameTask } from '../ui/frameLoop';

/** The moving outlines for a tongue `front` 0..1, a mouth `open` 0..1 and lips or tongue `shut` 0..1. */
export function tract(front: number, open: number, shut: number) {
  const o = open * (1 - 0.75 * shut), jaw = 77 + 25 * o - 7 * shut, round = (1 - front) * (1 - 0.8 * open);
  // rounded back vowels push the lips out
  const lip = 197 + 12 * round, top = 122 + 36 * front - 6 * o, high = 59 + 33 * o - 3 * shut, f = (x: number) => x.toFixed(1);
  return {
    jaw: `M103 173L105 128Q139 ${f(jaw + 13)} 173 ${f(jaw + 7)}L188 ${f(jaw)}Q182 ${f(jaw + 12)} 184 ${f(jaw + 18)}Q186 ${f(jaw + 33)} 168 ${f(jaw + 34)}Q130 ${f(jaw + 30)} 129 173`,
    upper: `M186 55Q${f(lip + 4)} 60 ${f(lip)} 67Q190 72 178 66L174 57Q141 35 106 64L100 59Q126 27 186 55Z`,
    lower: `M174 ${f(jaw + 13)}L180 ${f(jaw)}Q${f(lip + 3)} ${f(jaw - 5)} ${f(lip)} ${f(jaw + 4)}Q196 ${f(jaw + 12)} 184 ${f(jaw + 11)}Z`,
    tongue: `M105 128C104 ${f(high + 26)} ${f(top - 26)} ${f(high)} ${f(top)} ${f(high)}C${f(top + 20)} ${f(high)} 158 ${f(jaw + 4)} 177 ${f(jaw + 2)}L174 ${f(jaw + 13)}Q130 ${f(jaw + 30)} 105 128Z`,
    air: `M99 170Q94 100 ${f(103)} 80C${f(112)} ${f(56 + 6 * o)} 145 ${f(high - 7)} 176 ${f((66 + jaw) / 2)}L${f(lip + 12)} ${f((67 + jaw) / 2)}`,
    out: `translate(${f(lip + 18)} ${f((67 + jaw) / 2)})`,
  };
}

export function ChoirMouth(props: { chan: Id; front: () => number; open: () => number; hum: () => number }) {
  let svg!: SVGSVGElement;
  onMount(() => {
    const el = (c: string) => svg.querySelector(c)!;
    const jaw = el('.jaw'), upper = el('.upper'), lower = el('.lower'), tongue = el('.tongue'), air = el('.air') as SVGPathElement, out = el('.out') as SVGGElement, folds = el('.folds');
    const m: Mouth = { level: 0, front: 0, open: 0, shut: 0, inhales: false }, at = [-1, -1, -1, 0];
    let last = 0, drift = 0;
    onCleanup(addFrameTask(now => {
      const f = tele.frame.choirs.get(props.chan);
      gather(f?.cast, f?.n ?? 0, m);
      const sings = m.level > 0.01, want = sings ? [m.front, m.open, m.shut, m.level] : [props.front(), props.open(), m.inhales ? 0 : props.hum(), 0];
      const dt = Math.min(0.1, (now - last) / 1000); last = now;
      const far = want.some((x, i) => Math.abs(x - at[i]) > 0.002);
      if (!far && !m.inhales && !sings) return;
      // the singers' own movement is smooth already; only a jump of the pad is eased
      const k = at[0] < 0 || !motionOK() ? 1 : 1 - Math.exp(-dt / 0.045);
      want.forEach((x, i) => { at[i] = Math.abs(x - at[i]) < 0.002 ? x : at[i] + (x - at[i]) * k; });
      if (far) wakeFrames();
      const d = tract(at[0], at[1], at[2]);
      jaw.setAttribute('d', d.jaw); upper.setAttribute('d', d.upper); lower.setAttribute('d', d.lower); tongue.setAttribute('d', d.tongue); air.setAttribute('d', d.air);
      out.setAttribute('transform', d.out);
      // the voice leaves by the lips, or, hummed, by the nose
      out.style.opacity = String(at[3] * (1 - 0.85 * at[2]));
      if (motionOK()) drift += dt * (m.inhales && !sings ? -46 : 30 + 40 * at[3]);
      air.style.strokeDashoffset = String(-drift);
      air.style.opacity = String(m.inhales && !sings ? 0.75 : 0.14 + 0.8 * at[3]);
      folds.setAttribute('stroke-width', String(3 + 2 * at[3]));
    }));
  });
  return (
    <svg ref={svg} class="ch-tract" viewBox="26 -24 218 197" role="img" aria-label={t('d.ch.mouthLabel')}>
      <title>{t('d.ch.mouthTip')}</title>
      {/* the face looks at the vowels: front ones lie by its lips */}
      <g class="flesh">
        <path class="head" d="M56 173Q58 116 42 79C24 22 62 -22 112 -20C146 -19 168 -8 170 8Q171 15 181 24L200 40Q205 47 195 47L186 48L186 55Q176 49 160 45Q122 37 100 59C95 83 92 116 94 173" />
        <path class="faint" d="M141 14Q150 11 161 16M145 17L156 18M70 52C51 22 46 70 64 72Q72 73 70 66M58 50Q67 45 64 58" />
        <path class="nose" d="M98 49Q123 12 159 24L187 40Q150 35 135 37Q115 41 98 49Z" />
        <path class="jaw" />
        <path class="upper lip" /><path class="lower lip" /><path class="tongue" />
      </g>
      <path class="rings" d="M85 148H93M103 148H111M85 155H93M103 155H111M85 162H93M103 162H111" />
      <path class="folds" d="M86 137L97 141M111 137L102 141" />
      <path class="air" />
      <g class="out"><path d="M0-8Q6 0 0 8M8-14Q18 0 8 14M17-20Q31 0 17 20" /></g>
    </svg>
  );
}
