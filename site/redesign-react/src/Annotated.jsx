import React, {useEffect, useRef, useState} from 'react'
import {Film, Tags} from 'lucide-react'
import sizes from './sizes.json'

const url = p => import.meta.env.BASE_URL + p

// Watch whether an element is on screen; `once` stays true after the first sighting.
function useInView(ref, threshold = 0.3) {
  const [state, setState] = useState({now: false, once: false})
  useEffect(() => {
    const el = ref.current
    if (!el || !('IntersectionObserver' in window)) { setState({now: true, once: true}); return }
    const obs = new IntersectionObserver(([e]) => setState(s => ({now: e.isIntersecting, once: s.once || e.isIntersecting})), {threshold})
    obs.observe(el)
    return () => obs.disconnect()
  }, [ref, threshold])
  return state
}

/**
 * Scroll position → step. Step 0 starts when the figure's top reaches 72% of the
 * viewport; the last step ends when its bottom reaches 55%, so the whole legend has
 * been read by then. Returns the step and how far through it the reader is (0–1).
 * Nothing is pinned: the page keeps its normal length and scrolls normally.
 */
function useScrollStep(ref, count, enabled) {
  const [pos, setPos] = useState({step: 0, frac: 0})
  useEffect(() => {
    if (!enabled) return
    let frame = 0
    const sync = () => {
      frame = 0
      const el = ref.current
      if (!el) return
      const r = el.getBoundingClientRect(), vh = innerHeight
      if (r.bottom < 0 || r.top > vh) return
      const travel = r.height + 0.17 * vh
      const p = Math.min(0.9999, Math.max(0, (0.72 * vh - r.top) / travel)) * count
      const step = Math.floor(p), frac = Math.round((p - step) * 50) / 50
      setPos(s => (s.step === step && s.frac === frac ? s : {step, frac}))
    }
    const schedule = () => { if (!frame) frame = requestAnimationFrame(sync) }
    addEventListener('scroll', schedule, {passive: true})
    addEventListener('resize', schedule)
    sync()
    return () => { removeEventListener('scroll', schedule); removeEventListener('resize', schedule); cancelAnimationFrame(frame) }
  }, [ref, count, enabled])
  return pos
}

const box = s => ({left: s.x + '%', top: s.y + '%', width: s.w + '%', height: s.h + '%'})
// Pins sit inside the top-left corner of a region; thin toolbar regions get theirs
// just below, so the pin does not cover the control it explains.
const pinAt = s => ({
  left: (s.pin?.[0] ?? s.x + 1.2) + '%',
  top: (s.pin?.[1] ?? (s.h < 9 ? s.y + s.h + 1.2 : s.y + 2.5)) + '%',
})

/**
 * A real screenshot explained in place. Every `spot` is a region in percent of the
 * image (x, y, w, h) with a short title and one sentence.
 *
 * variant="tour": numbered pins plus a legend underneath. The spotlight follows the
 * scroll position: scrolling down moves to the next region, scrolling up goes back.
 * Hovering a pin or legend item shows that region; clicking one keeps it until the
 * figure leaves the screen.
 * variant="tags": labelled chips placed on the image itself; hovering one spotlights
 * its region. Used for the overview in the hero.
 */
export function Annotated({src, gif, alt, spots, variant = 'tour', priority = false, maxWidth}) {
  const [w, h] = sizes[src] ?? [1600, 900]
  const root = useRef(null)
  const view = useInView(root)
  const tour = variant === 'tour'
  const [moving, setMoving] = useState(false)
  const [hover, setHover] = useState(null)
  const [picked, setPicked] = useState(null)
  const scroll = useScrollStep(root, spots.length, tour && !moving && picked == null)
  useEffect(() => { if (!view.now) setPicked(null) }, [view.now])

  const active = hover ?? picked ?? (tour ? scroll.step : -1)
  const following = tour && hover == null && picked == null
  const spot = spots[active]
  const hold = i => ({
    onPointerEnter: () => setHover(i),
    onPointerLeave: () => setHover(null),
    onFocus: () => setHover(i),
    onBlur: () => setHover(null),
  })

  return (
    <figure ref={root} className={'annotated annotated-' + variant + (view.once ? ' is-seen' : '') + (moving ? ' is-moving' : '')} style={{maxWidth: maxWidth ?? undefined}}>
      <div className="shot">
        <img src={url(moving && gif ? gif : src)} width={w} height={h} alt={alt}
          loading={priority ? 'eager' : 'lazy'} decoding="async" fetchPriority={priority ? 'high' : 'auto'} />
        {!moving && (
          <>
            <div className={'spotlight' + (spot && view.once ? ' on' : '')} style={spot ? box(spot) : undefined} aria-hidden="true" />
            {spots.map((s, i) => (
              <button key={s.title} type="button" className={(tour ? 'pin' : 'tag') + (i === active ? ' active' : '')}
                style={{...pinAt(s), '--i': i}} aria-pressed={i === active}
                aria-label={tour ? `${i + 1}. ${s.title}` : s.title}
                {...hold(i)} onClick={() => tour && setPicked(p => (p === i ? null : i))}>
                {tour ? i + 1 : s.title}
              </button>
            ))}
          </>
        )}
      </div>

      {tour && (
        <div className="legend-wrap">
          <ol className="legend">
            {spots.map((s, i) => (
              <li key={s.title}>
                <button type="button" className={i === active && !moving ? 'active' : ''} aria-pressed={i === active}
                  {...hold(i)} onClick={() => { setMoving(false); setPicked(p => (p === i ? null : i)) }}>
                  <span className="legend-num">{i + 1}</span>
                  <span className="legend-text"><strong>{s.title}</strong>{s.text}</span>
                  {following && i === active && !moving && <span className="legend-progress" style={{transform: `scaleX(${scroll.frac})`}} aria-hidden="true" />}
                </button>
              </li>
            ))}
          </ol>
          {gif && (
            <div className="legend-controls">
              <button type="button" onClick={() => setMoving(m => !m)} aria-pressed={moving}>
                {moving ? <Tags size={14} /> : <Film size={14} />}{moving ? 'Show labels' : 'Watch it in motion'}
              </button>
            </div>
          )}
        </div>
      )}
    </figure>
  )
}
