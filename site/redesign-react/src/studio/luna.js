// Both instruments playing "Luna": `luna.strings` and `luna.singers` hold what the engine's strings and
// singers did while it rendered `luna.mp3` (see README), so what moves is what you hear.
import {
  drawGrand,
  drawMotion,
  follow,
  newMotion,
  scene,
} from '../../../../ui/src/lib/grandPiano'
import { choirStage, SINGERS } from './singers'

const FPS = 20
const FRAME = 177 // pedal, struck[88] (level / 2, + 128 while the key is held), ringing along[88]
const clock = (s) =>
  Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0')

// frame by frame, `size` bytes each
async function telemetry(name, size) {
  const file = await fetch('studio/' + name)
  if (!file.ok) throw new Error(file.statusText)
  const stream = file.body.pipeThrough(new DecompressionStream('deflate'))
  const packed = new Uint8Array(await new Response(stream).arrayBuffer())
  // stored byte by byte across all frames, each as the change from the one before
  const n = packed.length / size
  const frames = new Uint8Array(packed.length)
  for (let s = 0; s < size; s++)
    for (let i = 0, v = 0; i < n; i++)
      frames[i * size + s] = v = (v + packed[s * n + i]) & 255
  return frames
}

export function initLuna(section, beforePlay) {
  const canvas = section.querySelector('.grand')
  const choir = choirStage(section.querySelector('.choir'))
  const parts = [...section.querySelectorAll('.moments button')]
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
  player.src = 'studio/luna.mp3'
  let frames = null
  let singers = null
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
    let sung = null
    const i = Math.floor(player.currentTime * FPS)
    if (singers && !player.paused)
      sung = singers.subarray(i * SINGERS * 2, (i + 1) * SINGERS * 2)
    if (!sung?.length) sung = null
    if (frames && !player.paused && i < frames.length / FRAME) {
      f = frames.subarray(i * FRAME, (i + 1) * FRAME)
      for (let s = 0; s < 176; s++)
        levels[s] = s < 88 ? (f[1 + s] & 127) * 2 : f[1 + s]
    }
    let moves = 0
    for (let k = 0; k < steps; k++)
      moves = Math.max(
        follow(motion, f && levels, f ? f[0] / 255 : 0, (key) =>
          f ? f[1 + key - 21] > 127 : false,
        ),
        choir.follow(sung),
      )
    if (view) draw(now)
    choir.draw()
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
      (player.paused ? 'Play' : 'Pause') + ' Luna',
    )
    slider.value = at
    slider.setAttribute('aria-valuetext', clock(at))
    slider.style.setProperty('--played', (100 * at) / duration + '%')
    time.textContent = clock(at) + ' / ' + clock(duration)
    const now = at > 0 || !player.paused ? parts.findLast((b) => at >= +b.value) : null
    for (const b of parts) b.setAttribute('aria-current', b === now)
    run()
  }
  function failed() {
    player.pause()
    status.textContent = 'Could not play Luna. Press play to retry.'
    sync()
  }

  function play() {
    beforePlay()
    status.textContent = ''
    if (player.error) player.load()
    // the sound does not wait for its picture
    loading ??= Promise.all([
      telemetry('luna.strings', FRAME).then((f) => (frames = f)),
      telemetry('luna.singers', SINGERS * 2).then((f) => (singers = f)),
    ]).catch(() => (loading = null))
    player.play().catch((e) => {
      if (e.name !== 'AbortError') failed()
    })
  }
  button.onclick = () => (player.paused ? play() : player.pause())
  function seek(to) {
    player.currentTime = to
    slider.value = to
    sync()
  }
  slider.oninput = () => seek(slider.valueAsNumber)
  for (const b of parts)
    b.onclick = () => {
      seek(+b.value)
      if (player.paused) play()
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
