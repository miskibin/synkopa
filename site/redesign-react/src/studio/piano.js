// The app's own Synkopa Piano picture, playing: `nocturne.strings` holds what the engine's strings
// did while it rendered `nocturne.mp3` (see README), so the strings that move are the ones you hear.
import {
  drawGrand,
  drawMotion,
  follow,
  newMotion,
  scene,
} from '../../../../ui/src/lib/grandPiano'

const FPS = 20
const FRAME = 177 // pedal, struck[88] (level / 2, + 128 while the key is held), ringing along[88]
const clock = (s) => '0:' + String(Math.floor(s)).padStart(2, '0')

async function strings() {
  const file = await fetch('studio/nocturne.strings')
  if (!file.ok) throw new Error(file.statusText)
  const stream = file.body.pipeThrough(new DecompressionStream('deflate'))
  const packed = new Uint8Array(await new Response(stream).arrayBuffer())
  // stored string by string, each frame as the change from the one before
  const n = packed.length / FRAME
  const frames = new Uint8Array(packed.length)
  for (let s = 0; s < FRAME; s++)
    for (let i = 0, v = 0; i < n; i++)
      frames[i * FRAME + s] = v = (v + packed[s * n + i]) & 255
  return frames
}

export function initPiano(section, beforePlay) {
  const canvas = section.querySelector('canvas')
  const button = section.querySelector('.listen')
  const slider = section.querySelector('input')
  const time = section.querySelector('small')
  const status = section.querySelector('[role=status]')
  const duration = +slider.max
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  const motion = newMotion()
  const levels = new Uint8Array(176)
  const player = new Audio()
  player.preload = 'none'
  player.src = 'studio/nocturne.mp3'
  let frames = null
  let loading = null
  let view = null
  let back = null
  let pending = 0
  let last = 0

  function layout() {
    const w = canvas.clientWidth
    const h = canvas.clientHeight
    if (!w || !h) return
    const d = Math.min(2, devicePixelRatio)
    canvas.width = Math.round(w * d)
    canvas.height = Math.round(h * d)
    view = scene(w, h, 1, w > h ? 0 : 0.8)
    back = Object.assign(document.createElement('canvas'), {
      width: canvas.width,
      height: canvas.height,
    })
    const g = back.getContext('2d')
    g.setTransform(canvas.width / w, 0, 0, canvas.height / h, 0, 0)
    drawGrand(g, view)
    draw(0)
  }

  function draw(now) {
    const g = canvas.getContext('2d')
    g.setTransform(1, 0, 0, 1, 0, 0)
    g.drawImage(back, 0, 0)
    g.setTransform(
      canvas.width / view.W,
      0,
      0,
      canvas.height / view.H,
      0,
      0,
    )
    drawMotion(g, view, motion, still.matches ? 0 : now / 1000)
  }

  // one step of the picture per sixtieth of a second, whatever the display's rate
  function tick(now) {
    pending = 0
    const steps = Math.min(4, Math.round((now - last) / 16.7))
    if (!steps) return run()
    last = now
    let f = null
    if (frames && !player.paused) {
      const i = Math.min(
        frames.length / FRAME - 1,
        Math.floor(player.currentTime * FPS),
      )
      f = frames.subarray(i * FRAME, (i + 1) * FRAME)
      for (let s = 0; s < 176; s++)
        levels[s] = s < 88 ? (f[1 + s] & 127) * 2 : f[1 + s]
    }
    let moves = 0
    for (let i = 0; i < steps; i++)
      moves = follow(motion, f && levels, f ? f[0] / 255 : 0, (key) =>
        f ? f[1 + key - 21] > 127 : false,
      )
    if (view) draw(now)
    if (!player.paused || moves > 0.01) run()
  }
  function run() {
    pending ||= requestAnimationFrame(tick)
  }

  function sync() {
    const at = Math.min(duration, player.currentTime || slider.valueAsNumber)
    button.dataset.playing = !player.paused
    button.setAttribute(
      'aria-label',
      (player.paused ? 'Play' : 'Pause') + ' Nocturne in C sharp minor',
    )
    slider.value = at
    slider.setAttribute('aria-valuetext', clock(at))
    slider.style.setProperty('--played', (100 * at) / duration + '%')
    time.textContent = clock(at) + ' / ' + clock(duration)
    run()
  }
  function failed() {
    player.pause()
    status.textContent = 'Could not play the nocturne. Press play to retry.'
    sync()
  }

  button.onclick = () => {
    if (!player.paused) return player.pause()
    beforePlay()
    status.textContent = ''
    if (player.error) player.load()
    // the sound does not wait for its picture
    loading ??= strings().then(
      (f) => (frames = f),
      () => (loading = null),
    )
    player.play().catch((e) => {
      if (e.name !== 'AbortError') failed()
    })
  }
  slider.oninput = () => {
    player.currentTime = slider.valueAsNumber
    sync()
  }
  player.onerror = failed
  player.onplaying = sync
  player.onpause = sync
  player.ontimeupdate = sync
  player.onended = () => {
    player.currentTime = 0
    slider.value = 0
    sync()
  }

  new ResizeObserver(layout).observe(canvas)
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) player.pause()
  }).observe(section)
  sync()
  return player
}
