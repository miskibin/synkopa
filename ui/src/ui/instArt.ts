// Coloured flat artwork of Synkopa's own instruments (viewBox 0 0 100 100, no background), in the
// style of the effect artwork in fxArt.ts. Rendered via innerHTML by DeviceIcon inside a round
// plate (a round plate means "instrument"), so keep them static markup without ids.

const svg = (body: string) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none" width="100%" height="100%">${body}</svg>`;
const K = '#1E1E24';

/** Synkopa's built-in instruments, as the Channel Rack's "Add channel" menu offers them. */
export type BuiltinInstrument = 'synth' | 'hybrid' | 'keys' | 'musicbox' | 'resonator' | 'piano' | 'choir' | 'guitar' | 'flute';

export const INST_ART: Record<BuiltinInstrument, string> = {
  synth: svg(`
  <rect x="8" y="22" width="84" height="58" rx="9" fill="#2563EB" stroke="${K}" stroke-width="3"/>
  <rect x="16" y="30" width="44" height="28" rx="4" fill="#0B1E4A"/>
  <polyline points="20,52 32,36 32,52 44,36 44,52 56,36" stroke="#60E0FF" stroke-width="3.5" stroke-linejoin="round" stroke-linecap="round"/>
  <circle cx="74" cy="38" r="8" fill="#BFDBFE" stroke="${K}" stroke-width="2.5"/>
  <line x1="74" y1="38" x2="74" y2="31" stroke="${K}" stroke-width="3" stroke-linecap="round"/>
  <circle cx="74" cy="62" r="8" fill="#BFDBFE" stroke="${K}" stroke-width="2.5"/>
  <line x1="74" y1="62" x2="80" y2="58" stroke="${K}" stroke-width="3" stroke-linecap="round"/>
  <rect x="16" y="64" width="44" height="8" rx="3" fill="#93C5FD"/>`),
  hybrid: svg(`
  <circle cx="38" cy="50" r="30" fill="#F59E0B" stroke="${K}" stroke-width="3"/>
  <circle cx="38" cy="50" r="21" stroke="#B45309" stroke-width="2.5"/>
  <circle cx="38" cy="50" r="13" stroke="#B45309" stroke-width="2.5"/>
  <circle cx="38" cy="50" r="5" fill="#FEF3C7" stroke="${K}" stroke-width="2.5"/>
  <rect x="50" y="30" width="42" height="40" rx="7" fill="#2563EB" stroke="${K}" stroke-width="3"/>
  <polyline points="56,56 64,42 72,56 80,42 86,50" stroke="#60E0FF" stroke-width="3.5" stroke-linejoin="round" stroke-linecap="round"/>`),
  keys: svg(`
  <rect x="8" y="24" width="84" height="56" rx="7" fill="#7C2D12" stroke="${K}" stroke-width="3"/>
  <rect x="14" y="40" width="72" height="34" rx="3" fill="#FFFBF2" stroke="${K}" stroke-width="2.5"/>
  ${[24.3, 34.6, 44.9, 55.1, 65.4, 75.7].map(x => `<line x1="${x}" y1="40" x2="${x}" y2="74" stroke="${K}" stroke-width="2"/>`).join('')}
  ${[21, 31, 52, 62, 72].map(x => `<rect x="${x}" y="40" width="7" height="20" rx="1.5" fill="${K}"/>`).join('')}
  <circle cx="22" cy="32" r="3" fill="#FDBA74"/><circle cx="32" cy="32" r="3" fill="#FDBA74"/>
  <rect x="58" y="29" width="24" height="6" rx="3" fill="#FDBA74"/>`),
  musicbox: svg(`
  <path d="M8 46h66v32a4 4 0 0 1-4 4H12a4 4 0 0 1-4-4z" fill="#B45309" stroke="${K}" stroke-width="3"/>
  <path d="M4 30l8-12h58l8 12z" fill="#F59E0B" stroke="${K}" stroke-width="3"/>
  <rect x="4" y="30" width="74" height="16" rx="2" fill="#FBBF24" stroke="${K}" stroke-width="3"/>
  ${[18, 26, 34, 42, 50].map((x, i) => `<rect x="${x}" y="54" width="5" height="${20 - i * 3}" rx="2" fill="#E5E7EB" stroke="${K}" stroke-width="2"/>`).join('')}
  <circle cx="62" cy="62" r="6" fill="#FDE68A" stroke="${K}" stroke-width="2.5"/>
  <path d="M74 60h12v-10" stroke="${K}" stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="86" cy="46" r="5" fill="#FDE68A" stroke="${K}" stroke-width="2.5"/>`),
  flute: svg(`
  <g transform="rotate(-42 50 50)" stroke="${K}" stroke-width="2.5">
    <rect x="2" y="42" width="96" height="16" rx="3" fill="#9DDDD2"/>
    <rect x="10" y="39" width="19" height="22" rx="8" fill="#D6F4EF"/>
    <ellipse cx="19" cy="50" rx="4" ry="3" fill="${K}"/>
    <path d="M37 42V58M43 40H93"/>
    ${[47, 60, 73, 86].map(x => `<circle cx="${x}" cy="51" r="6" fill="#F1FFFC"/>`).join('')}
  </g>`),
  choir: svg(`
  <circle cx="26" cy="33" r="10" fill="#F2C39A" stroke="${K}" stroke-width="3"/><path d="M8 78C8 58 15 47 26 47C37 47 44 58 44 78z" fill="#7C6BD6" stroke="${K}" stroke-width="3"/>
  <circle cx="74" cy="33" r="10" fill="#F2C39A" stroke="${K}" stroke-width="3"/><path d="M56 78C56 58 63 47 74 47C85 47 92 58 92 78z" fill="#5C93D8" stroke="${K}" stroke-width="3"/>
  <path d="M27 90C27 65 36 51 50 51C64 51 73 65 73 90z" fill="#E58F7B" stroke="${K}" stroke-width="3"/>
  <circle cx="50" cy="32" r="14" fill="#FFD9B4" stroke="${K}" stroke-width="3"/><ellipse cx="50" cy="38" rx="4" ry="5" fill="${K}"/>
  <path d="M42 30Q45 27 47.500 30M52.500 30Q55 27 58 30" fill="none" stroke="${K}" stroke-width="2.500" stroke-linecap="round"/>`),
  guitar: svg(`
  <g transform="rotate(42 50 50)">
  <path d="M50 44C62 44 66 50 65 57C64 63 71 67 71 78C71 91 62 97 50 97C38 97 29 91 29 78C29 67 36 63 35 57C34 50 38 44 50 44z" fill="#D99A55" stroke="${K}" stroke-width="3"/>
  <circle cx="50" cy="66" r="7.500" fill="#2A1A10" stroke="#8A4B22" stroke-width="2.500"/>
  <rect x="40" y="82" width="20" height="5" rx="1.500" fill="#4A2C17"/>
  <rect x="45" y="8" width="10" height="52" fill="#4A2C17" stroke="${K}" stroke-width="2.500"/>
  <path d="M43 9L44 -9H56L57 9z" fill="#8A4B22" stroke="${K}" stroke-width="2.500"/>
  <path d="M45 18H55M45 26H55M45 33H55M45 39.500H55" stroke="#E8D6B0" stroke-width="1.500"/>
  <path d="M48 6V83M52 6V83" stroke="#FFF7E0" stroke-width="1.300"/>
  </g>`),
  piano: svg(`
  <path d="M12 82V26C12 14 20 9 31 9C47 9 48 24 55 36C62 48 88 46 88 62V82z" fill="#17181C" stroke="${K}" stroke-width="3"/>
  <path d="M19 66V28C19 20 24 16 31 16C42 16 43 30 50 41C57 51 80 52 81 66z" fill="#D8A657"/>
  <path d="M24 64L38 24M30 64L42 32M36 64L46 38" stroke="#7C3F16" stroke-width="2.5" stroke-linecap="round"/>
  <path d="M46 64L42 46M54 64L52 50M62 64L61 55M70 64L69 58" stroke="#FFF7E0" stroke-width="2.5" stroke-linecap="round"/>
  <rect x="17" y="70" width="66" height="16" rx="2" fill="#FFFBF2" stroke="${K}" stroke-width="2.5"/>
  ${[25, 34, 47, 56, 65, 74].map(x => `<rect x="${x}" y="70" width="4.5" height="9" fill="${K}"/>`).join('')}`),
  resonator: svg(`
  <rect x="8" y="20" width="84" height="62" rx="10" fill="#0E7490" stroke="${K}" stroke-width="3"/>
  <rect x="15" y="27" width="70" height="48" rx="6" fill="#083344" stroke="${K}" stroke-width="2.5"/>
  <path d="M22 65V42M31 65V34M40 65V47M49 65V32M58 65V44M67 65V51M76 65V56" stroke="#67E8F9" stroke-width="4" stroke-linecap="round"/>
  <circle cx="31" cy="34" r="3.5" fill="#FDE047"/>
  <circle cx="49" cy="32" r="3.5" fill="#FDE047"/>
  <path d="M18 68h64" stroke="#22D3EE" stroke-width="2.5" stroke-linecap="round"/>`),
};
