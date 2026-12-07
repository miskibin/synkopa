import React, {useEffect, useRef, useState} from 'react'
import {Pause, Play, Film, Tags} from 'lucide-react'
import sizes from './sizes.json'

const url = p => import.meta.env.BASE_URL + p
const prefersReducedMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches

// Watch whether an element is on screen; `once` stays true after the first sighting.
function useInView(ref, threshold = 0.4) {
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
 * variant="tour": numbered pins plus a legend underneath. While the screenshot is on
 * screen the spotlight walks through the regions; the progress bar shows when it moves
 * on. Hovering or focusing pauses it, clicking a region takes over manually.
 * variant="tags": labelled chips placed on the image itself; hovering one spotlights
 * its region. Used for the overview in the hero.
 */
export function Annotated({src, gif, alt, spots, variant = 'tour', priority = false, maxWidth, stepMs = 5200}) {
  const [w, h] = sizes[src] ?? [1600, 900]
  const root = useRef(null)
  const view = useInView(root)
  const tour = variant === 'tour'
  const [active, setActive] = useState(tour ? 0 : -1)
  const [auto, setAuto] = useState(() => tour && !prefersReducedMotion())
  const [holding, setHolding] = useState(false)
  const [moving, setMoving] = useState(false)
  const running = tour && auto && view.now && !holding && !moving
  const spot = spots[active]

  const choose = i => { setActive(i); setAuto(false) }
  const next = () => setActive(a => (a + 1) % spots.length)

  return (
    <figure
      ref={root}
      className={'annotated annotated-' + variant + (view.once ? ' is-seen' : '') + (moving ? ' is-moving' : '')}
      style={{maxWidth: maxWidth ?? undefined}}
    >
      <div
        className="shot"
        onPointerLeave={() => { setHolding(false); if (!tour) setActive(-1) }}
      >
        <img
          src={url(moving && gif ? gif : src)}
          width={w}
          height={h}
          alt={alt}
          loading={priority ? 'eager' : 'lazy'}
          decoding="async"
          fetchPriority={priority ? 'high' : 'auto'}
        />
        {!moving && (
          <>
            <div className={'spotlight' + (spot && view.once ? ' on' : '')} style={spot ? box(spot) : undefined} aria-hidden="true" />
            {spots.map((s, i) => (
              <button
                key={s.title}
                type="button"
                className={(tour ? 'pin' : 'tag') + (i === active ? ' active' : '')}
                style={{...pinAt(s), '--i': i}}
                aria-pressed={i === active}
                aria-label={tour ? `${i + 1}. ${s.title}` : s.title}
                onPointerEnter={() => { setHolding(true); setActive(i) }}
                onFocus={() => { setHolding(true); setActive(i) }}
                onBlur={() => { setHolding(false); if (!tour) setActive(-1) }}
                onClick={() => choose(i)}
              >
                {tour ? i + 1 : s.title}
              </button>
            ))}
          </>
        )}
      </div>

      {tour && (
        <div className="legend-wrap">
          <ol className="legend" onPointerLeave={() => setHolding(false)}>
            {spots.map((s, i) => (
              <li key={s.title}>
                <button
                  type="button"
                  className={i === active && !moving ? 'active' : ''}
                  aria-pressed={i === active}
                  onPointerEnter={() => { setHolding(true); if (!moving) setActive(i) }}
                  onFocus={() => { setHolding(true); setActive(i) }}
                  onBlur={() => setHolding(false)}
                  onClick={() => { setMoving(false); choose(i) }}
                >
                  <span className="legend-num">{i + 1}</span>
                  <span className="legend-text"><strong>{s.title}</strong>{s.text}</span>
                  {i === active && auto && !moving && (
                    <span
                      key={active}
                      className="legend-progress"
                      style={{animationDuration: stepMs + 'ms', animationPlayState: running ? 'running' : 'paused'}}
                      onAnimationEnd={next}
                      aria-hidden="true"
                    />
                  )}
                </button>
              </li>
            ))}
          </ol>
          <div className="legend-controls">
            {!moving && (
              <button type="button" onClick={() => setAuto(a => !a)} aria-label={auto ? 'Pause the guided tour' : 'Play the guided tour'}>
                {auto ? <Pause size={14} /> : <Play size={14} />}{auto ? 'Pause tour' : 'Play tour'}
              </button>
            )}
            {gif && (
              <button type="button" onClick={() => setMoving(m => !m)} aria-pressed={moving}>
                {moving ? <Tags size={14} /> : <Film size={14} />}{moving ? 'Show labels' : 'Watch it in motion'}
              </button>
            )}
          </div>
        </div>
      )}
    </figure>
  )
}
