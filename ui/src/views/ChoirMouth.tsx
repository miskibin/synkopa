// The singer beside the plane of vowels: a face in gold lines whose jaw, lips and breath follow the singers
// of the engine, the loudest most; at rest it shows the vowel they are given.
import { createUniqueId } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import type { Id } from '../api/types';
import { gather, type Mouth } from '../lib/choir';
import { t } from '../lib/i18n';
import { wakeFrames } from '../lib/wake';
import { tele } from '../state/telemetry';
import { motionOK } from '../ui/editMotion';
import { addFrameTask } from '../ui/frameLoop';

/** How the jaw (turned at its joint, degrees) and the breath leaving the lips stand for a tongue `front`
 *  0..1, a mouth `open` 0..1 and lips or tongue `shut` 0..1. Rounded back vowels push the lips out. */
export function face(front: number, open: number, shut: number) {
  const o = open * (1 - 0.75 * shut), round = (1 - front) * (1 - 0.8 * open) * (1 - shut);
  return { jaw: `translate(${(2.5 * round).toFixed(2)} 0) rotate(${(1 + 10 * o).toFixed(2)} 100 110)`, out: `translate(${(192 + 2.5 * round).toFixed(1)} ${(108 + 5 * o).toFixed(1)})` };
}

export function ChoirMouth(props: { chan: Id; front: () => number; open: () => number; hum: () => number }) {
  let svg!: SVGSVGElement;
  const id = createUniqueId(), url = (x: string) => `url(#${id}${x})`;
  onMount(() => {
    const jaw = svg.querySelector('.jaw')!, out = svg.querySelector<SVGGElement>('.out')!;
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
      const d = face(at[0], at[1], at[2]);
      jaw.setAttribute('transform', d.jaw); out.setAttribute('transform', d.out);
      const inhales = m.inhales && !sings;
      out.style.opacity = String(inhales ? 0.55 : at[3] * (1 - 0.7 * at[2]));
      if (motionOK()) drift += dt * (inhales ? -46 : 30 + 40 * at[3]);
      out.style.strokeDashoffset = String(-drift);
    }));
  });
  return (
    <svg ref={svg} class="ch-face" viewBox="0 0 268 262" role="img" aria-label={t('d.ch.mouthLabel')} fill="none" stroke-linecap="round" stroke-linejoin="round">
      <title>{t('d.ch.mouthTip')}</title>
     <defs>
       <linearGradient id={id + 'Gold'} x1="0" x2="1" y1=".75" y2=".38">
        <stop stop-color="#88552c"/><stop offset=".26" stop-color="#f8b451"/><stop offset=".46" stop-color="#fff5c3"/><stop offset=".68" stop-color="#c8813b"/><stop offset="1" stop-color="#ffdc8c"/>
       </linearGradient>
       <radialGradient id={id + 'Stone'} gradientUnits="userSpaceOnUse" cx="197" cy="97" r="44">
        <stop stop-color="#3d3027"/><stop offset=".35" stop-color="#17212b"/><stop offset="1" stop-color="#0c151e"/>
       </radialGradient>
       <linearGradient id={id + 'Light'}><stop stop-color="#9f632e" stop-opacity="0"/><stop offset="1" stop-color="#ffc16b" stop-opacity=".85"/></linearGradient>
      </defs>
      <g stroke={url('Gold')} stroke-width="1.25">
       <path fill={url('Stone')} stroke="none" d="M25 219C37 184 76 189 80 153C40 165 12 144 25 113C33 93 47 93 46 64C45 17 102-1 135 19C152 21 161 36 165 52C168 66 164 69 174 76L190 86Q196 91 188 94L180 96Q176 98 181 102C186 105 189 107 187 109Q177 112 171 110Q159 113 157 128L127 149C107 164 101 186 118 201C135 221 162 215 174 239"/>
       <path fill="#09121c" d="M143 23C125 5 88 8 67 23C39 44 43 63 26 81C4 105 4 131 25 144C42 155 79 148 79 170C94 149 53 131 63 105C70 83 105 86 122 67C138 49 127 36 143 23Z"/>
       <path stroke-width="1.7" d="M143 23C128 18 115 24 99 43C80 66 53 63 41 82C27 104 54 123 31 137M143 23C119 24 137 57 112 70C91 81 66 76 54 99C42 126 78 141 56 160M64 113C66 94 82 92 103 83C143 65 124 29 144 25"/>
       <path stroke-width=".66" d="M18 127C10 95 39 85 48 52C57 20 101 4 132 18M16 126C14 94 53 81 58 51C63 28 102 10 126 17M25 133C50 114 18 87 70 70C99 61 111 33 126 31M26 144C65 151 52 113 46 107C27 74 97 82 114 49M40 143C73 139 33 118 64 87M74 98C103 85 128 90 132 59M52 56C82 40 95 15 128 19M74 46Q116 18 116 19M17 141Q26 149 48 148"/>
       <path stroke-width=".9" d="M76 104Q85 118 75 140T48 177M83 112Q97 147 57 181M95 117C112 153 68 170 57 190M91 166C64 190 104 208 133 219C149 225 169 245 192 245M12 229C24 200 51 185 73 196C103 210 110 236 163 242M18 235C44 192 72 211 89 223M99 201C124 227 144 209 165 229"/>
       <path fill={url('Light')} stroke="none" d="M140 25Q158 33 163 55Q150 32 140 32Q133 44 122 54Z M143 57Q159 55 164 63L162 68Q155 59 143 57 M160 66Q166 76 189 89Q183 93 177 92L171 86Z M139 99Q169 107 181 102L187 109L165 108Z"/>
       <path stroke="#ffcd75" stroke-width="1.35" d="M143 23C157 30 163 44 165 52C168 66 164 69 174 76L190 86Q196 91 188 94L180 96Q176 98 181 102C186 105 189 107 187 109Q177 112 171 110"/>
       <path fill="#d9a65a" stroke="none" d="M135 61Q151 54 160 65Q151 60 135 61 M137 72Q152 83 165 72Q154 87 137 72 M145 76L141 72L151 78 M149 77L146 72L154 78 M153 77L152 72L157 77"/>
       <path stroke-width=".72" d="M156 73Q150 73 146 70 M172 92Q176 90 181 93M172 108Q178 102 182 104"/>
      </g>
      <path fill="#0b121a" d="M166 110Q161 115 174 127L151 127L151 111Z"/>
      <path stroke={url('Gold')} stroke-width="1" d="M115 154Q95 185 118 201C135 221 162 215 174 239"/>
      <g class="jaw" stroke={url('Gold')}>
       <path stroke="none" fill={url('Stone')} d="M105 111Q149 105 171 110L187 109C191 111 187 115 181 118C176 122 184 130 178 136C171 144 142 133 123 153L107 163Z"/>
       <path stroke={url('Light')} stroke-width="2.4" d="M167 111Q177 114 187 110C190 116 174 115 180 128Q182 140 160 138"/>
       <path stroke="#ffcf80" stroke-width="1.5" d="M171 110Q183 111 187 109C191 111 187 115 181 118C176 122 184 130 178 136C171 144 142 133 123 153"/>
       <path stroke-width=".75" d="M151 140Q126 142 116 158M183 115Q176 118 169 114"/>
      </g>
      <g class="out"><path d="M0 0C22-9 40-13 74-7M0 2C24 0 44 4 74 1M0 4C20 12 42 14 74 8" /></g>
    </svg>
  );
}
