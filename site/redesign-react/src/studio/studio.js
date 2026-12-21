import './studio.css'
import './explore.css'
import { initExplore } from './explore'
import { installer } from '../installer'
installer().then((url) => {
  if (url)
    for (const link of document.querySelectorAll('a.download')) link.href = url
})
const $ = (q) => document.querySelector(q),
  scene = $('#scene'),
  pins = $('#pins'),
  panel = $('aside'),
  screenBox = $('#screen'),
  mobile = matchMedia('(max-width:860px)')
const items = [
  {
    label: 'Find sounds',
    gear: 'Nebula',
    title: 'Find your sound',
    desc: 'Type \u201cdark keys\u201d and play a few nearby sounds. The same melody lets you hear what each instrument adds.',
    doc: 'instruments#find-a-sound',
    cx: 835,
    cy: 374,
    zoom: 1.13,
    annotation: [207, 173, '340,188 391,188 513,155'],
    clip: 'nebula',
    sample: ['video', 'Hear the presets'],
  },
  {
    label: 'Comp vocals',
    gear: 'Microphone',
    title: 'Keep the best lines',
    desc: 'Loop a verse and sing it a few times. Select the phrases you like across the takes to build one vocal track.',
    doc: 'record',
    cx: 330,
    cy: 383,
    zoom: 2.1,
    annotation: [150, 256, '256,275 328,315'],
    clip: 'takes',
  },
  {
    label: 'Record MIDI',
    gear: 'MIDI keyboard',
    title: 'Play a chord',
    desc: 'Play a melody or chords on a MIDI keyboard or your computer keys. Move any note in the piano roll to change its pitch or timing.',
    doc: 'midi',
    cx: 786,
    cy: 745,
    zoom: 1.22,
    annotation: [175, 759, '324,759 617,759 692,687'],
    clip: 'midi',
    sample: ['marimba', 'Example beat \u00b7 Marimba'],
  },
  {
    label: 'Quantize audio',
    gear: 'Playlist',
    title: 'Tighten a live take',
    desc: 'Synkopa finds sharp attacks in recorded audio and moves them toward the grid with warp markers. Hits that would need too much stretching stay put.',
    doc: 'audio-editing',
    cx: 835,
    cy: 374,
    zoom: 1.13,
    annotation: [1302, 316, '1293,323 1243,323 1188,245'],
    clip: 'timing',
  },
  {
    label: 'Split stems',
    gear: 'Audio clip',
    title: 'Take a track apart',
    desc: 'Separate a finished track into vocals, drums, bass and other instruments on your machine. Solo a part to study it or build a new arrangement around it.',
    doc: 'audio-analysis',
    cx: 835,
    cy: 374,
    zoom: 1.13,
    annotation: [1302, 191, '1293,201 1244,201 1160,218'],
    clip: 'stems',
    sample: ['original', 'Night Tram'],
  },
  {
    label: 'Input latency',
    gear: 'Audio interface',
    title: 'Stay on the beat',
    desc: 'Measure the round-trip delay of your audio setup. Synkopa compensates for that delay when placing recordings. It also accounts for latency introduced by plug-ins.',
    doc: 'setup',
    cx: 1370,
    cy: 746,
    zoom: 2,
    annotation: [1274, 566, '1363,592 1363,646 1251,766'],
    clip: 'latency',
  },
  {
    label: 'Master a track',
    gear: 'Master channel',
    title: 'Master the whole song',
    desc: 'Choose a loudness target. Master listens to the song before setting tone, compression and stereo width. Adjust the settings yourself before export.',
    doc: 'mastering',
    cx: 835,
    cy: 374,
    zoom: 1.13,
    annotation: [191, 593, '297,573 380,573 437,535'],
    clip: 'master',
    sample: ['pazur', 'Example track \u00b7 Pazur'],
  },
  {
    label: 'Record vocals',
    gear: 'Microphone',
    title: 'Sing over a beat',
    desc: 'Choose your microphone, arm a track and press record. Your voice appears alongside the beat as you sing.',
    doc: 'record',
    cx: 330,
    cy: 383,
    zoom: 2.1,
    annotation: [108, 252, '266,270 328,315'],
    clip: 'vocals',
  },
  {
    label: 'Make a drum loop',
    gear: 'Playlist',
    title: 'Build a beat',
    desc: 'Click squares to place kicks, snares and hi-hats. Play the loop and add or remove hits until the rhythm feels right.',
    doc: 'patterns',
    cx: 835,
    cy: 374,
    zoom: 1.13,
    annotation: [1302, 316, '1293,323 1243,323 1188,245'],
    clip: 'drums',
    sample: ['drums', 'Isolated drums \u00b7 Night Tram'],
  },
]
const groups = [
  [7, 2, 8, 0],
  [1, 3, 4, 6, 5],
]
const stage = $('#stage'),
  main = $('main'),
  dialog = $('dialog'),
  listen = $('#listen'),
  parts = $('#parts')
const focusAreas = { 1: 'mic', 2: 'keys', 5: 'scarlett', 7: 'mic' }
const movie = document.createElement('video'),
  audio = new Audio()
movie.muted = true
movie.playsInline = true
movie.loop = true
let current = -1,
  shown = -1,
  last,
  pending,
  order = groups[0],
  source
const adjacent = (step) =>
  order[(order.indexOf(current) + step + order.length) % order.length]
function placeMovie() {
  const inline = current >= 0 && (mobile.matches || focusAreas[current])
  const parent = dialog.open ? $('#large') : inline ? $('#inline') : screenBox
  if (movie.parentNode !== parent) {
    parent.append(movie)
    if (shown >= 0) movie.play().catch(() => {})
  }
}
function showImage(i) {
  clearTimeout(pending)
  pins.classList.toggle('previewing', i >= 0)
  if (i < 0) delete scene.dataset.focus
  else scene.dataset.focus = focusAreas[i] || 'display'
  items.forEach((v, j) => v.pin.classList.toggle('lit', j === i))
  if (i !== shown) {
    shown = i
    movie.pause()
    movie.muted = true
    movie.classList.remove('ready')
    if (i < 0) {
      movie.remove()
      return
    }
    movie.src = 'studio/' + items[i].clip + '.mp4'
    movie.setAttribute('aria-label', items[i].label)
    movie.play().catch(() => {})
  }
  if (i >= 0) placeMovie()
}
movie.onplaying = () => {
  movie.classList.toggle('ready', shown >= 0)
  soundLabel()
}
function hover(i) {
  if (current >= 0) return
  clearTimeout(pending)
  items.forEach((v, j) => {
    v.pin.classList.toggle('over', j === i)
    v.line.classList.toggle('over', j === i)
  })
  if (
    !mobile.matches &&
    !matchMedia('(prefers-reduced-motion: reduce)').matches
  )
    pending = setTimeout(() => showImage(i), i < 0 ? 85 : 170)
}
function position() {
  if (current < 0) return
  const v = items[current],
    left = v.cx > 835 && current !== 0
  panel.classList.toggle('left', left)
  const z = mobile.matches
    ? Math.max(1.35, v.zoom)
    : Math.min(
        v.zoom,
        v.cx === 835 ? (1.12 * main.clientWidth) / stage.clientWidth : 2.1,
      )
  const dx =
      (mobile.matches ? 50 : left ? 72 : 28) -
      50 -
      ((v.cx / 1672) * 100 - 50) * z,
    dy = -((v.cy / 941) * 100 - 50) * z
  const clamp = (val, max) => Math.max(-max, Math.min(max, val))
  const boundY = Math.max(
    0,
    50 * (z - (mobile.matches ? 1 : main.clientHeight / stage.clientHeight)),
  )
  const x = mobile.matches
    ? clamp(dx, 50 * (z - 1))
    : clamp(dx, 50 * (z - 1) + 26)
  scene.style.transform =
    'translate(' + x + '%,' + clamp(dy, boundY) + '%) scale(' + z + ')'
}
function soundLabel() {
  const sample = items[current]?.sample
  if (!sample) return
  const playing =
    sample[0] === 'video' ? !movie.muted && !movie.paused : !audio.paused
  listen.textContent = playing ? 'Ⅱ  Pause audio' : '▶  ' + sample[1]
}
function silence() {
  audio.pause()
  movie.muted = true
  soundLabel()
}
function playSample(name, offset = 0) {
  if (name !== source) {
    source = name
    audio.src =
      (['marimba', 'pazur'].includes(name) ? 'studio/' : 'media/real-ai/') +
      name +
      '.mp3'
    audio.currentTime = offset
  }
  for (const button of parts.children)
    button.setAttribute('aria-pressed', button.value === source)
  audio.play().catch((e) => {
    if (e.name !== 'AbortError') listen.textContent = 'Audio unavailable'
  })
}
audio.onplay = audio.onpause = audio.onended = soundLabel
listen.onclick = () => {
  const [name] = items[current].sample
  if (name === 'video') {
    if (!movie.muted) return silence()
    movie.currentTime = 0
    movie.muted = false
    movie.play().catch(silence)
    soundLabel()
  } else if (!audio.paused) audio.pause()
  else playSample(source || name)
}
for (const [id, title] of Object.entries({
  original: 'Mix',
  drums: 'Drums',
  bass: 'Bass',
  other: 'Other',
})) {
  const b = document.createElement('button')
  b.textContent = title
  b.value = id
  b.onclick = () => playSample(id, audio.ended ? 0 : audio.currentTime)
  parts.append(b)
}
function select(i) {
  if (current < 0) last = mobile.matches ? items[i].mobile : items[i].pin
  silence()
  source = null
  audio.removeAttribute('src')
  audio.load()
  hover(-1)
  current = i
  const v = items[i]
  panel.hidden = false
  panel.scrollTop = 0
  main.classList.add('active')
  showImage(i)
  position()
  $('#count').textContent =
    v.gear + '   /   ' + (order.indexOf(i) + 1) + ' of ' + order.length
  $('h2').textContent = v.title
  $('#desc').textContent = v.desc
  listen.hidden = !v.sample
  parts.hidden = i !== 4
  for (const b of parts.children)
    b.setAttribute('aria-pressed', b.value === 'original')
  soundLabel()
  $('#guide').href = './docs/' + v.doc.replace(/(^[^#]+)/, '$1.html')
  $('#next').textContent = items[adjacent(1)].label + ' →'
  $('#close').focus({ preventScroll: true })
  if (mobile.matches) window.scrollTo(0, 0)
}
function reset(restore = true) {
  silence()
  current = -1
  showImage(-1)
  panel.hidden = true
  scene.style.transform = ''
  main.classList.remove('active')
  if (restore) last?.focus({ preventScroll: true })
  hover(-1)
}
items.forEach((v, i) => {
  const [x, y, points] = v.annotation,
    btn = document.createElement('button')
  const end = points.split(' ').pop().split(',')

  const line = document.createElementNS('http://www.w3.org/2000/svg', 'g')
  line.innerHTML =
    '<polyline points="' +
    points +
    '"/><circle cx="' +
    end[0] +
    '" cy="' +
    end[1] +
    '" r="5"/><circle class="ring" cx="' +
    end[0] +
    '" cy="' +
    end[1] +
    '" r="13"/>'
  $('#pins svg').append(line)
  v.line = line
  btn.classList.add('pin')
  v.pin = btn
  btn.style.left = x / 16.72 + '%'
  btn.style.top = y / 9.41 + '%'
  btn.textContent = v.label
  pins.append(btn)
  for (const el of [btn, line.querySelector('.ring')]) {
    el.onmouseenter = () => hover(i)
    el.onmouseleave = () => hover(-1)
    el.onclick = () => select(i)
  }
  btn.onfocus = () => hover(i)
  btn.onblur = () => hover(-1)
  const b = (v.mobile = document.createElement('button'))
  b.textContent = v.label + ' ↗'
  b.onclick = () => select(i)
  $('#mobile').append(b)
})
const modes = document.querySelectorAll('#mode button')
function switchMode(n) {
  reset(false)
  order = groups[n]
  modes.forEach((b, j) => b.setAttribute('aria-pressed', j === n))
  items.forEach((v, i) => {
    v.pin.hidden = v.mobile.hidden = !order.includes(i)
    v.line.style.display = v.pin.hidden ? 'none' : ''
  })
  order.forEach((i) => {
    pins.append(items[i].pin)
    $('#mobile').append(items[i].mobile)
  })
}
modes.forEach((b, n) => (b.onclick = () => switchMode(n)))
switchMode(0)
movie.onvolumechange = soundLabel
$('#close').onclick = () => reset()
$('#next').onclick = () => select(adjacent(1))
$('#shot').onclick = () => {
  dialog.showModal()
  movie.controls = true
  placeMovie()
}
dialog.onclick = (e) => {
  if (e.target !== movie) dialog.close()
}
dialog.onclose = () => {
  movie.controls = false
  silence()
  placeMovie()
}
stage.onclick = (e) => {
  if (current >= 0 && !pins.contains(e.target)) reset()
}
document.addEventListener('keydown', (e) => {
  if (dialog.open || current < 0 || document.activeElement?.closest('#explore'))
    return
  if (e.key === 'Escape') reset()
  if (['ArrowLeft', 'ArrowRight'].includes(e.key))
    select(adjacent(e.key === 'ArrowRight' ? 1 : -1))
})
window.addEventListener('resize', position)
window.addEventListener('blur', () => {
  silence()
  if (current < 0) {
    hover(-1)
    showImage(-1)
  }
})
mobile.addEventListener('change', () => {
  if (current < 0) showImage(-1)
  else placeMovie()
})

initExplore({ $, main, movie, audio, silence })
