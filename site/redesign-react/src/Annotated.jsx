import React, {useEffect, useRef, useState} from 'react'
import {ChevronsDown, Film, Tags} from 'lucide-react'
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
 * Pinned walkthrough. The track is taller than the screen; the stage inside it is
 * sticky, so while the reader scrolls through the track the screenshot stays put
 * and the scroll distance moves the spotlight from one region to the next. The
 * page itself still scrolls natively (no wheel hijacking), so trackpads, keyboard,
 * scrollbars and anchor links all keep working.
 */
function usePinnedStep(track, stage, count, enabled) {
  const [pos, setPos] = useState({step: 0, frac: 0})
  useEffect(() => {
    if (!enabled) return
    let frame = 0
    const sync = () => {
      frame = 0
      const t = track.current, st = stage.current
      if (!t || !st) return
      const r = t.getBoundingClientRect()
      if (r.bottom < 0 || r.top > innerHeight) return
      const top = pinBase(st)
      const travel = r.height - st.offsetHeight
      const p = Math.min(0.9999, Math.max(0, (top - r.top) / Math.max(1, travel))) * count
      const step = Math.floor(p), frac = Math.round((p - step) * 50) / 50
      setPos(s => (s.step === step && s.frac === frac ? s : {step, frac}))
    }
    const schedule = () => { if (!frame) frame = requestAnimationFrame(sync) }
    addEventListener('scroll', schedule, {passive: true})
    addEventListener('resize', schedule)
    sync()
    return () => { removeEventListener('scroll', schedule); removeEventListener('resize', schedule); cancelAnimationFrame(frame) }
  }, [track, stage, count, enabled])
  return pos
}

// Where the stage pins when the site header is showing. The header slides away while
// scrolling down the workflow, which moves the stage up; measuring against this fixed
// line keeps the step from jumping when the header comes and goes.
const pinBase = st => innerHeight - st.offsetHeight

/** Scroll the page so the pinned track sits at step `i` (its middle), or past the end. */
function scrollToStep(track, stage, count, i) {
  const t = track.current, st = stage.current
  if (!t || !st) return
  const top = pinBase(st)
  const travel = t.offsetHeight - st.offsetHeight
  const y = scrollY + t.getBoundingClientRect().top - top + (i >= count ? t.offsetHeight : travel * (i + 0.5) / count)
  scrollTo({top: y, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth'})
}

// Phones get no pinning: a wide screenshot pinned on a tall screen leaves half of it
// empty, so there the walkthrough is a plain figure stepped by tapping the numbers.
const PIN_QUERY = '(min-width: 701px)'
function usePinnable() {
  const [ok, setOk] = useState(() => typeof matchMedia === 'undefined' || matchMedia(PIN_QUERY).matches)
  useEffect(() => {
    const mq = matchMedia(PIN_QUERY)
    const on = () => setOk(mq.matches)
    on(); mq.addEventListener('change', on)
    return () => mq.removeEventListener('change', on)
  }, [])
  return ok
}

const box = s => ({left: s.x + '%', top: s.y + '%', width: s.w + '%', height: s.h + '%'})
// Pins sit inside the top-left corner of a region; thin toolbar regions get theirs
// just below, so the pin does not cover the control it explains.
const pinAt = s => ({
  left: (s.pin?.[0] ?? s.x + 1.2) + '%',
  top: (s.pin?.[1] ?? (s.h < 9 ? (s.y + s.h > 88 ? s.y - 6 : s.y + s.h + 1.2) : s.y + 2.5)) + "%",
})

// The description card sits next to the highlighted region: under it when there is
// room, above it otherwise, and inside its top corner when the region fills the shot.
const calloutAt = s => {
  const left = `clamp(12px, ${s.x}%, calc(100% - 352px))`
  if (s.y + s.h <= 68) return {left, top: `calc(${s.y + s.h}% + 12px)`}
  if (s.y >= 32) return {left, bottom: `calc(${100 - s.y}% + 12px)`}
  return {left: `clamp(12px, calc(${s.x}% + 24px), calc(100% - 352px))`, top: `calc(${s.y}% + 48px)`}
}

/**
 * A real screenshot explained in place. Every `spot` is a region in percent of the
 * image (x, y, w, h) with a short title and one sentence.
 *
 * variant="tour": numbered pins and a legend. The figure pins to the screen and
 * scrolling walks the spotlight through the regions; scrolling up goes back. Hover
 * previews a region; clicking a number scrolls to its step. "Skip" jumps past.
 * variant="tags": labelled chips placed on the image itself; hovering one spotlights
 * its region. Used for the overview in the hero.
 */
export function Annotated({src, gif, alt, spots, variant = 'tour', priority = false, maxWidth}) {
  const [w, h] = sizes[src] ?? [1600, 900]
  const root = useRef(null), track = useRef(null), stage = useRef(null)
  const view = useInView(root)
  const tour = variant === 'tour'
  const [moving, setMoving] = useState(false)
  const [hover, setHover] = useState(null)
  const pinned = usePinnable()
  const [picked, setPicked] = useState(0)
  const pinnedStep = usePinnedStep(track, stage, spots.length, tour && pinned && !moving)
  const scroll = pinned ? pinnedStep : {step: picked, frac: 0}

  // Scrolling always wins over a hover, or a mouse resting on the legend would freeze the tour.
  useEffect(() => setHover(null), [scroll.step])
  const active = hover ?? (tour ? scroll.step : -1)
  const spot = spots[active]
  const hold = i => ({
    onPointerEnter: e => e.pointerType === 'mouse' && setHover(i),
    onPointerLeave: () => setHover(null),
    onFocus: () => setHover(i),
    onBlur: () => setHover(null),
  })
  const go = i => {
    setHover(null); setMoving(false)
    if (pinned) scrollToStep(track, stage, spots.length, i)
    else setPicked(i)
  }

  const figure = (
    <figure ref={root} className={'annotated annotated-' + variant + (view.once ? ' is-seen' : '') + (moving ? ' is-moving' : '')}
      style={{maxWidth: maxWidth ?? undefined, '--ar': w / h}}>
      <div className="shot">
        <img src={url(moving && gif ? gif : src)} width={w} height={h} alt={alt}
          loading={priority ? 'eager' : 'lazy'} decoding="async" fetchPriority={priority ? 'high' : 'auto'} />
        {!moving && (
          <>
            <div className={'spotlight' + (spot && view.once ? ' on' : '')} style={spot ? box(spot) : undefined} aria-hidden="true" />
            {tour && spot && view.once && (
              <div key={active} className="callout" style={calloutAt(spot)} aria-hidden="true">
                <strong><span>{active + 1}</span>{spot.title}</strong>{spot.text}
              </div>
            )}
            {spots.map((s, i) => (
              <button key={s.title} type="button" className={(tour ? 'pin' : 'tag') + (i === active ? ' active' : '')}
                style={{...pinAt(s), '--i': i}} aria-pressed={i === active}
                aria-label={tour ? `${i + 1}. ${s.title}` : s.title}
                {...hold(i)} onClick={() => tour && go(i)}>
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
                  {...hold(i)} onClick={() => go(i)}>
                  <span className="legend-num">{i + 1}</span>
                  <span className="legend-text"><strong>{s.title}</strong><span>{s.text}</span></span>
                  {hover == null && i === active && !moving && <span className="legend-progress" style={{transform: `scaleX(${scroll.frac})`}} aria-hidden="true" />}
                </button>
              </li>
            ))}
          </ol>
          {spot && !moving && <p className="caption" aria-live="polite"><strong>{spot.title}</strong>{spot.text}</p>}
          <div className="legend-controls">
            {gif && (
              <button type="button" onClick={() => setMoving(m => !m)} aria-pressed={moving}>
                {moving ? <Tags size={14} /> : <Film size={14} />}{moving ? 'Show labels' : 'Watch it in motion'}
              </button>
            )}
            {pinned && <button type="button" className="skip-tour" onClick={() => go(spots.length)}><ChevronsDown size={14} />Skip</button>}
          </div>
        </div>
      )}
    </figure>
  )

  if (!tour) return figure
  return (
    <div ref={track} className={'scrolly' + (pinned ? '' : ' unpinned')} style={{'--n': spots.length}}>
      <div ref={stage} className="stage">{figure}</div>
    </div>
  )
}
