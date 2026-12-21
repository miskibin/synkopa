// Speaker cones and sound waves. While a sample plays they follow its hits.
const still = matchMedia('(prefers-reduced-motion: reduce)')
const speakers = [
  ['l', 102, 1],
  ['r', 1547, -1],
].map(([side, x, facing]) => {
  const box = document.querySelector('.speaker-' + side)
  // Arcs open toward the room. A few are reused in turn, so the DOM never grows.
  const waves = Array.from({ length: 5 }, () => {
    const arc = document.createElementNS('http://www.w3.org/2000/svg', 'path')
    arc.setAttribute(
      'd',
      `M${x + facing * 47} 547A60 60 0 0 ${facing > 0 ? 1 : 0} ${x + facing * 47} 621`,
    )
    arc.style.transformOrigin = x + 'px 584px'
    box.querySelector('.waves').append(arc)
    return arc
  })
  return { cone: box.querySelector('.cone'), waves }
})
let turn = 0
// An open feature zooms in on the monitor and leaves the speakers out of view,
// so its waves travel far enough to come into the picture.
function beat(strength = 0.6, far = false) {
  if (still.matches) return
  for (const { cone, waves } of speakers) {
    cone.animate(
      [
        { opacity: 1, transform: 'scale(1)' },
        {
          opacity: 1,
          transform: `scale(${1.03 + strength * 0.04})`,
          offset: 0.2,
        },
        { opacity: 1, transform: 'scale(1)' },
      ],
      { duration: 260, easing: 'ease-out' },
    )
    waves[turn % waves.length].animate(
      [
        { opacity: 0, transform: 'scale(1)' },
        { opacity: 0.55 + strength * 0.4, offset: far ? 0.45 : 0.12 },
        {
          opacity: 0,
          transform: `scale(${far ? 5 : 2.1 + strength * 0.8})`,
        },
      ],
      { duration: far ? 1200 : 950, easing: 'cubic-bezier(.2,.6,.4,1)' },
    )
  }
  turn++
}

let timer
export function preview(on) {
  clearInterval(timer)
  if (!on) return
  beat()
  timer = setInterval(() => beat(), 500)
}

let context, analyser, bins, frame
const tapped = new WeakSet()
// Call from a click: browsers keep an audio context silent until then.
export function listenTo(media) {
  if (still.matches) return
  try {
    if (!context) {
      context = new AudioContext()
      analyser = context.createAnalyser()
      analyser.fftSize = 1024
      analyser.smoothingTimeConstant = 0
      analyser.connect(context.destination)
      bins = new Uint8Array(80)
    }
    context.resume()
    if (!tapped.has(media)) {
      context.createMediaElementSource(media).connect(analyser)
      tapped.add(media)
    }
  } catch {
    return // the sample still plays, only without the motion
  }
  cancelAnimationFrame(frame)
  follow(media)
}
// A hit is a jump in the spectrum well above the recent average.
function follow(media) {
  const before = new Uint8Array(bins.length)
  let average = 0,
    last = 0
  const step = (now) => {
    const silent = media.paused || media.muted
    // play() may still be waiting for data, so give it a moment before stopping
    if (silent && now - started > 3000) return
    frame = requestAnimationFrame(step)
    if (silent) return
    analyser.getByteFrequencyData(bins)
    let rise = 0
    for (let i = 0; i < bins.length; i++) {
      rise += Math.max(0, bins[i] - before[i])
      before[i] = bins[i]
    }
    rise /= bins.length
    if (rise > 5 && rise > average * 1.7 && now - last > 170) {
      beat(Math.min(1, rise / 40), true)
      last = now
    }
    average += (rise - average) * 0.06
  }
  const started = performance.now()
  frame = requestAnimationFrame(step)
}
