import React, {useEffect, useRef, useState} from 'react'
import {ArrowDownRight, Pause, Play} from 'lucide-react'

// The AI spectrum: groups placed along an axis from tools that help the musician
// to tools that replace parts of the creative process. The dashed vertical line is
// the creator's line between assistive and generative tools.
export const axisGroups = [
  {id: 'ai-understand', name: 'Understand', color: '#7fd6b8', art: 'chords', items: [['tempo-key', 'Tempo & key'], ['chords', 'Chord detection']]},
  {id: 'ai-extract', name: 'Find & extract', color: '#8fb8f0', art: 'stems', items: [['stems', 'Stem separation'], ['audio-midi', 'Audio to MIDI'], ['similar-samples', 'Similar samples']]},
  {id: 'ai-correct', name: 'Correct', color: '#f2a0b4', art: 'pitch', items: [['pitch-edit', 'Pitch editing'], ['reference-tuning', 'Tune to reference']]},
  {id: 'ai-polish', name: 'Polish', color: '#b8e3a5', art: 'masking', items: [['masking', 'Mix assistant'], ['auto-vocal', 'Auto vocal'], ['smart-master', 'Smart Master']]},
  {id: 'loop-sketchpad', name: 'Generate', color: '#ffb46b', art: 'loop', generative: true, items: [['loop-sketchpad', 'Loop Sketchpad']]},
  {id: 'audio-variations', name: 'Reimagine', color: '#ff8f8f', art: 'variation', generative: true, items: [['audio-variations', 'Audio variations']]},
]

// Deterministic waveform bars.
function Wave({x = 10, y = 40, w = 220, h = 40, seed = 1, color = 'currentColor', step = 5, opacity = 1, className}) {
  const bars = Math.floor(w / step)
  return (
    <g opacity={opacity} className={className}>
      {Array.from({length: bars}, (_, i) => {
        const a = Math.max(3, Math.abs(Math.sin(i * 1.77 + seed) * Math.cos(i * 0.29 + seed) * Math.sin(i * 0.071 + 1)) * h)
        return <line key={i} x1={x + i * step} x2={x + i * step} y1={y - a / 2} y2={y + a / 2} stroke={color} strokeWidth="2.6" strokeLinecap="round" />
      })}
    </g>
  )
}
const T = ({x, y, children, fill = '#e9e8e3', size = 13, weight = 600, anchor}) => (
  <text x={x} y={y} fill={fill} fontSize={size} fontWeight={weight} textAnchor={anchor} fontFamily="Geist, system-ui, sans-serif">{children}</text>
)
const Down = ({x = 120, y = 50, color}) => <path d={`M${x} ${y}v14m-6-6 6 6 6-6`} fill="none" stroke={color} strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />

/** Small, legible diagrams (viewBox 240×140) that each show input → result. */
export function AxisArt({kind, color}) {
  let content
  if (kind === 'chords') content = <>
    <Wave y={30} h={36} color="#8f96a3" />
    <line className="scan" x1="10" x2="10" y1="10" y2="52" stroke={color} strokeWidth="2" />
    <Down y={58} color={color} />
    {['Cm', 'Fm', 'Cm', 'G'].map((c, i) => (
      <g key={c + i} className="rise" style={{'--d': i * 160 + 'ms'}}>
        <rect x={10 + i * 56} y="84" width="52" height="34" rx="5" fill={color} fillOpacity=".16" stroke={color} strokeWidth="1.5" />
        <T x={36 + i * 56} y={106} anchor="middle" size={15}>{c}</T>
      </g>
    ))}
  </>
  else if (kind === 'stems') content = <>
    <Wave x={8} y={70} w={64} h={60} color="#8f96a3" />
    <path d="M80 70h16m-6-6 6 6-6 6" fill="none" stroke={color} strokeWidth="2" strokeLinecap="round" />
    {[['Vocals', '#e58fae'], ['Drums', '#e9b879'], ['Bass', '#9fb4f0'], ['Other', '#8ad3c5']].map(([n, c], i) => (
      <g key={n} className="slide" style={{'--d': i * 140 + 'ms'}}>
        <T x={104} y={30 + i * 30} fill={c} size={12}>{n}</T>
        <Wave x={152} w={82} y={26 + i * 30} h={20} color={c} seed={i + 2} step={5} />
      </g>
    ))}
  </>
  else if (kind === 'pitch') content = <>
    <g stroke="#ffffff" strokeOpacity=".1">{[30, 55, 80, 105].map(y => <path key={y} d={`M10 ${y}H230`} />)}</g>
    <path d="M14 96Q34 70 56 84T98 68T138 58T178 36T228 42" fill="none" stroke="#9aa1ad" strokeWidth="2" strokeDasharray="4 4" />
    {[[18, 80, 42, 7], [66, 55, 40, -8], [114, 55, 40, 9], [162, 30, 60, -7]].map(([x, y, w, dy], i) => (
      <rect key={i} className="snap" style={{'--dy': dy + 'px', '--d': i * 120 + 'ms'}} x={x} y={y - 6} width={w} height="12" rx="3" fill={color} />
    ))}
    <T x={10} y={132} fill="#b6b8bf" size={12} weight={500}>sung pitch → notes in key</T>
  </>
  else if (kind === 'masking') content = <>
    <path d="M10 112Q50 112 80 60T150 46T230 112" fill="none" stroke="#9fb4f0" strokeWidth="2.4" />
    <path d="M10 116Q60 116 100 50T168 52T230 116" fill="none" stroke="#e9b879" strokeWidth="2.4" />
    <path className="clash" d="M88 80Q112 36 140 44T176 74L176 112H88Z" fill="#e9b879" fillOpacity=".22" />
    <T x={30} y={30} fill="#9fb4f0" size={13}>Kick</T>
    <T x={190} y={30} fill="#e9b879" size={13} anchor="middle">808</T>
    <path className="fix" d="M96 120Q118 120 128 92T160 120" fill="none" stroke={color} strokeWidth="2.6" strokeDasharray="5 4" />
    <T x={118} y={136} fill={color} size={12} anchor="middle">EQ dip</T>
  </>
  else if (kind === 'loop') content = <>
    <rect x="10" y="10" width="220" height="34" rx="6" fill={color} fillOpacity=".12" stroke={color} strokeWidth="1.5" />
    <T x={22} y={32} size={13} weight={500}>“warm keys, 4 bars”</T>
    <rect className="caret" x="168" y="19" width="2" height="16" fill={color} />
    <Down y={52} color={color} />
    <g className="rise"><Wave y={102} h={50} color={color} seed={4} /></g>
  </>
  else content = <>
    <T x={10} y={18} fill="#b6b8bf" size={12} weight={500}>original</T>
    <Wave y={38} h={30} color="#8f96a3" seed={2} />
    <Down y={58} color={color} />
    <T x={10} y={92} fill={color} size={12} weight={500}>variation</T>
    <g className="rise"><Wave y={114} h={34} color={color} seed={7} /></g>
  </>
  return <svg className="axis-art" viewBox="0 0 240 140" aria-hidden="true">{content}</svg>
}

export function AITimeline() {
  const ref = useRef(null)
  const [visible, setVisible] = useState(false)
  const [paused, setPaused] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches)
  useEffect(() => {
    const o = new IntersectionObserver(([e]) => setVisible(e.isIntersecting))
    o.observe(ref.current)
    return () => o.disconnect()
  }, [])
  return (
    <div ref={ref} className={'axis' + (visible && !paused ? ' is-moving' : '')} id="ai-tools">
      <div className="axis-labels"><span>Helps the musician</span><span>Replaces parts of the creative process →</span></div>
      <div className="timeline">
        {axisGroups.map((g, i) => (
          <div key={g.id} className={'milestone' + (i % 2 ? ' below' : '') + (g.generative ? ' generate' : '')} style={{'--c': g.color}}>
            <div className="milestone-copy">
              <a className="group-link" href={'#' + g.id}>{g.name}<ArrowDownRight size={15} aria-hidden="true" /></a>
              <ul className="feature-links">
                {g.items.map(([id, name]) => <li key={id}><a href={'#' + id}>{name}</a></li>)}
              </ul>
            </div>
            <a className="art-link" href={'#' + g.id} aria-label={'Go to ' + g.name}><AxisArt kind={g.art} color={g.color} /></a>
            <i className="stem" aria-hidden="true" /><i className="dot" aria-hidden="true" />
          </div>
        ))}
      </div>
      <div className="axis-footer">
        <button type="button" onClick={() => setPaused(p => !p)}>{paused ? <Play size={13} /> : <Pause size={13} />}{paused ? 'Play illustrations' : 'Pause illustrations'}</button>
        <p className="boundary">Creator’s line · assistive tools | generative tools</p>
      </div>
    </div>
  )
}
