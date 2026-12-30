import './studio.css'
import './explore.css'
import './sheets.css'
import { initExplore } from './explore'
import { listenTo, preview } from './motion'
import { initSheets } from './sheets'
import { showRepoStars } from '../repo-stars'
import { installer, platform } from '../installer'
showRepoStars(document.querySelector('.repo-star'))
const downloads = document.querySelectorAll('a.download')
const options = document.querySelector('#download-options')
const releases = options.querySelector('.packages').href
installer().then((url) => {
  if (url) for (const link of downloads) link.href = url
})
// Keep the native installer link. Neither support nor analytics gates the download.
if (options.showModal) {
  for (const link of downloads) {
    link.addEventListener('click', (event) => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button !== 0) return
      const direct = link.href !== releases
      options.querySelector('h2').textContent = direct
        ? 'Thanks for downloading!'
        : 'Download Synkopa'
      options.querySelector('#download-note').textContent = direct
        ? `Your ${platform.name} download should start shortly. If it doesn’t, choose your installer below.`
        : 'Choose your free installer under Assets on GitHub.'
      options.classList.toggle('direct', direct)
      options.showModal()
      if (!direct) event.preventDefault()
    })
  }
  options.addEventListener('click', (event) => {
    if (event.target === options) options.close()
  })
}
const $ = (q) => document.querySelector(q),
  scene = $('#scene'),
  pins = $('#pins'),
  panel = $('aside'),
  screenBox = $('#screen'),
  mobile = matchMedia('(max-width:860px)')
// annotation: label x and centre y, then the leader from the label to the gear.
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
    annotation: [207, 172, '391,188 513,155'],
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
    annotation: [150, 252, '290,268 328,315'],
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
    annotation: [1290, 632, '1262,648 1050,697'],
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
    annotation: [1302, 307, '1243,323 1188,245'],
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
    annotation: [1302, 202, '1160,218'],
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
    annotation: [1274, 566, '1251,605 1251,766'],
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
    annotation: [191, 593, '380,609 437,535'],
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
    annotation: [108, 252, '270,268 328,315'],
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
    annotation: [1302, 307, '1243,323 1188,245'],
    clip: 'drums',
    sample: ['drums', 'Isolated drums \u00b7 Night Tram'],
  },
  {
    label: 'Read the score',
    gear: 'Sheet music',
    title: 'See your notes on paper',
    desc: 'Switch the piano roll to a score or guitar tab. Synkopa writes both from the notes you played, and you can edit them on the page. Click a bar to play from there.',
    doc: 'patterns#score-view',
    // the scene stays where it is and the page comes up from the desk
    cx: 468.16,
    cy: 470.5,
    zoom: 1,
    annotation: [205, 642, '372,658 300,770'],
    sample: ['march', 'Hear it on the piano'],
    sheet: true,
  },
]
const groups = [
  [7, 2, 8, 0, 9],
  [1, 3, 4, 6, 5],
]
const stage = $('#stage'),
  main = $('main'),
  dialog = $('#video-dialog'),
  listen = $('#listen'),
  parts = $('#parts')
const focusAreas = { 1: 'mic', 2: 'keys', 5: 'scarlett', 7: 'mic', 9: 'sheet' }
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
  if (items[shown]?.sheet) return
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
  // Hovering shows what the speakers do. An open feature moves them only with real sound.
  preview(i >= 0 && current < 0 && !focusAreas[i])
  if (i !== shown) {
    shown = i
    movie.pause()
    movie.muted = true
    movie.classList.remove('ready')
    if (i < 0 || items[i].sheet) {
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
  if (i >= 0) pins.classList.add('found')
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
    sample[0] === 'video'
      ? !movie.muted && !movie.paused
      : !audio.muted && !audio.paused
  listen.textContent = playing ? 'Ⅱ  Pause audio' : '▶  ' + sample[1]
}
function silence() {
  // the notes on the page go on without sound, as the videos do
  if (items[current]?.sheet) audio.muted = true
  else audio.pause()
  movie.muted = true
  soundLabel()
}
function playSample(name, offset = 0, quiet = false) {
  if (name !== source) {
    source = name
    audio.src =
      (['marimba', 'pazur', 'march'].includes(name) ? 'studio/' : 'media/real-ai/') +
      name +
      '.mp3'
    audio.currentTime = offset
  }
  for (const button of parts.children)
    button.setAttribute('aria-pressed', button.value === source)
  if (!quiet) listenTo(audio)
  audio.play().catch((e) => {
    if (e.name !== 'AbortError') listen.textContent = 'Audio unavailable'
  })
}
// The march, from a time in seconds; `quiet` only moves the notes on the page.
function playSheet(from, quiet = false) {
  playSample('march', 0, quiet)
  audio.muted = quiet
  audio.currentTime = from
}
audio.onplay = audio.onpause = audio.onended = audio.onvolumechange = soundLabel
listen.onclick = () => {
  const [name] = items[current].sample
  if (name === 'video') {
    if (!movie.muted) return silence()
    movie.currentTime = 0
    movie.muted = false
    listenTo(movie)
    movie.play().catch(silence)
    soundLabel()
  } else if (items[current].sheet) {
    if (!audio.muted && !audio.paused) silence()
    else playSheet(0)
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
const sheets = initSheets({
  main,
  stage,
  inline: $('#inline'),
  audio,
  mobile,
  play: playSheet,
})
for (const [id, title] of Object.entries({ score: 'Score', tab: 'Guitar tab' })) {
  const b = document.createElement('button')
  b.textContent = title
  b.value = id
  b.onclick = () => showPage(id)
  $('#pages').append(b)
}
function showPage(id) {
  sheets.show(id)
  for (const b of $('#pages').children)
    b.setAttribute('aria-pressed', b.value === id)
}
function select(i) {
  if (current < 0) last = mobile.matches ? items[i].mobile : items[i].pin
  silence()
  audio.pause()
  audio.muted = false
  audio.loop = !!items[i].sheet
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
  $('#shot').hidden = !!v.sheet
  $('#pages').hidden = !v.sheet
  showPage(v.sheet ? 'score' : null)
  if (v.sheet && !matchMedia('(prefers-reduced-motion: reduce)').matches)
    playSheet(0, true)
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
  audio.pause()
  sheets.show(null)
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
    '<polyline/><polyline class="glint" pathLength="100"/><circle cx="' +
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
// The gear itself is a target too. The monitor shares several features, so it
// opens the one whose marker is nearest to where the pointer came in.
const gear = {
  display: 'M417 143H1255V594H417Z',
  mic: 'M289 238H364V360H400V510H264V360H289Z',
  keys: 'M404 780L480 684H1092L1174 780V828H404Z',
  sheet: 'M120 750L195 709L418 730L443 890L170 912L86 868Z',
  scarlett: 'M1169 690L1502 676L1583 716V805L1215 818L1169 770Z',
}
for (const [area, d] of Object.entries(gear)) {
  const hit = document.createElementNS('http://www.w3.org/2000/svg', 'path')
  hit.setAttribute('d', d)
  hit.classList.add('hit')
  $('#pins svg').prepend(hit)
  let target = -1
  const find = (e) => {
    const box = pins.getBoundingClientRect(),
      x = ((e.clientX - box.left) / box.width) * 1672,
      y = ((e.clientY - box.top) / box.height) * 941
    const distance = (i) => {
      const [ex, ey] = items[i].annotation[2].split(' ').pop().split(',')
      return Math.hypot(ex - x, ey - y)
    }
    return order
      .filter((i) => (focusAreas[i] || 'display') === area)
      .reduce((a, b) => (a < 0 || distance(b) < distance(a) ? b : a), -1)
  }
  hit.onmouseenter = (e) => {
    target = find(e)
    hit.classList.toggle('idle', target < 0)
    if (target >= 0) hover(target)
  }
  hit.onmouseleave = () => target >= 0 && hover(-1)
  hit.onclick = (e) => {
    const i = order.includes(target) ? target : find(e)
    if (i >= 0) select(i)
  }
}
// Each leader runs under its own label, so the text width sets where it starts.
function drawLeaders() {
  const scale = 1672 / pins.clientWidth
  for (const v of items) {
    if (!v.pin.offsetWidth) continue
    const [x, y, points] = v.annotation,
      style = getComputedStyle(v.pin),
      width =
        v.pin.offsetWidth -
        parseFloat(style.paddingLeft) -
        parseFloat(style.paddingRight),
      right = x + width * scale,
      under = y + 16
    const ends = x > 1000 ? [right, x] : [x, right]
    for (const line of v.line.querySelectorAll('polyline'))
      line.setAttribute(
        'points',
        ends.map((end) => end + ',' + under).join(' ') + ' ' + points,
      )
  }
}
const modes = document.querySelectorAll('#mode button')
function switchMode(n) {
  reset(false)
  order = groups[n]
  modes.forEach((b, j) => b.setAttribute('aria-pressed', j === n))
  items.forEach((v, i) => {
    v.pin.hidden = v.mobile.hidden = !order.includes(i)
    v.line.style.display = v.pin.hidden ? 'none' : ''
  })
  order.forEach((i, n) => {
    items[i].line.style.setProperty('--turn', n)
    pins.append(items[i].pin)
    $('#mobile').append(items[i].mobile)
  })
  drawLeaders()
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
  if (dialog.open || options.open || current < 0 || document.activeElement?.closest('#explore'))
    return
  if (e.key === 'Escape') reset()
  if (['ArrowLeft', 'ArrowRight'].includes(e.key))
    select(adjacent(e.key === 'ArrowRight' ? 1 : -1))
})
window.addEventListener('resize', () => {
  position()
  sheets.place()
  drawLeaders()
})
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
  if (sheets.open) sheets.show(sheets.open)
})

initExplore({ $, main, movie, audio, silence })
