import { createMemo } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import { rackRows } from '../lib/rack';
import { midiHeld, midiStatus } from '../state/midi';
import { chanHeard, curPat, playPos } from '../state/pattern';
import { patternDataVersion, rawOf } from '../state/store';
import { typingHeld } from '../state/typingKeys';
import { U } from '../state/ui';
import { addFrameTask } from '../ui/frameLoop';
import type { Ctx } from './SynthPanel';

// A slowed-down illustration of articulation, not a pressure measurement.
// XY describes front/back and closed/open. Rounded back vowels protrude.
export function VocalTract(props: { ctx: Ctx; preview: number; pointerKey: number | null }) {
  const c = props.ctx;
  let svg!: SVGSVGElement;
  const back = () => c.v('vowel_x') / 100;
  const open = () => c.v('vowel_y') / 100;
  const lip = () => 196 + back() * (1 - open()) * 12;
  const jaw = () => 76 + 22 * open();
  const crest = () => 153 - 27 * back();
  const height = () => 63 + 29 * open();
  const lane = createMemo(() => {
    patternDataVersion();
    const pt = curPat(), ch = c.ch();
    return pt && rackRows(rawOf(pt), [rawOf(ch)]).get(ch.id);
  });
  const held = () => props.pointerKey ?? ((U.selCh ?? c.ch().id) === c.ch().id ? typingHeld().at(-1) : null)
    ?? (midiStatus()?.target === c.ch().id ? midiHeld().at(-1) : null);
  onMount(() => {
    let last = false, tail = 0;
    onCleanup(addFrameTask(now => {
      const pt = curPat();
      const play = (U.playing || U.patPlaying) && pt && chanHeard(c.ch()) && lane()?.activeAt(playPos(pt));
      if (play || now < props.preview || held() != null) tail = now + Math.min(c.v('amp_r'), 1000);
      const on = now < tail;
      if (on !== last) svg.toggleAttribute('data-voiced', on);
      last = on;
    }));
  });
  return (
    <div class="choir-tract flcd">
      <svg ref={svg} viewBox="0 0 274 166" role="img" aria-label="Vocal tract">
        <g fill="#202c39" stroke="#8292a7" stroke-width="1.25" stroke-linejoin="round">
          <path d="M56 173 Q58 116 42 79 C30 34 46 6 79 -5 H165 C177 3 166 11 181 24 L200 40 Q205 47 195 47 L186 48 L186 55 Q176 49 160 45 Q122 37 100 59 C95 83 92 116 94 173" />
          <path d="M141 14 Q150 11 161 16 M145 17 L156 18" fill="none" stroke="#71859d" />
          <path d="M70 52 C51 22 46 70 64 72 Q72 73 70 66 M58 50 Q67 45 64 58" fill="none" stroke="#526578" />
          <path d="M98 49 Q123 12 159 24 L187 40 Q150 35 135 37 Q115 41 98 49Z" fill="#121922" stroke="#526578" />
          <path d={`M103 173 L105 128 Q139 ${jaw()+13} 173 ${jaw()+7} L188 ${jaw()} Q182 ${jaw()+12} 184 ${jaw()+18} Q186 ${jaw()+33} 168 ${jaw()+34} Q130 ${jaw()+30} 129 173`} />
          <path d={`M186 55 Q${lip()+4} 60 ${lip()} 67 L178 66 L174 57 Q141 35 106 64 L100 59 Q126 27 186 55Z`} fill="#445067" />
          <path d={`M174 ${jaw()+13} L180 ${jaw()} Q${lip()+4} ${jaw()-3} ${lip()} ${jaw()+5} L184 ${jaw()+11}Z`} fill="#445067" />
          <path d={`M105 128 C112 108 ${crest()-30} ${height()} ${crest()} ${height()} C${crest()+14} ${height()} 159 ${jaw()+6} 178 ${jaw()+1} L174 ${jaw()+14} Q130 ${jaw()+30} 105 128Z`} fill="#554460" stroke="#c8a4d6" />
        </g>
        <g fill="none" stroke="#61ddc8" stroke-linecap="round">
          <path stroke-width="1" stroke-opacity=".3" d="M85 145 L85 168 M111 145 L111 168 M85 150 H93 M103 150 H111 M85 156 H93 M103 156 H111 M85 162 H93 M103 162 H111" />
          <path stroke-width="3" d="M85 136 L97 140 M112 136 L102 140" />
          <path class="choir-air" stroke-width="3" stroke-dasharray="2 12" d={`M99 169 Q93 87 105 74 C120 ${52+open()*19} 145 ${48+open()*22} 175 ${(63+jaw())/2} L${lip()+13} ${(67+jaw())/2}`} />
          <g class="choir-waves" stroke-width="2" transform={`translate(${lip()+20} ${(67+jaw())/2})`}>
            <path d="M0 -9 Q7 0 0 9" />
            <path d="M9 -16 Q21 0 9 16" />
            <path d="M19 -23 Q36 0 19 23" />
          </g>
        </g>
      </svg>
    </div>
  );
}
