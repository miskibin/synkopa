import { peaks } from './waves'
export function initExplore({ $, main, movie, audio, silence }) {
  const loops = [
    ['guitar-acoustic', 'Acoustic guitar', 129, '#edb482'],
    ['piano-ambient', 'Ambient piano', 104, '#adc6e0'],
    ['pad-cinematic', 'Cinematic pad', 110, '#c7b1db'],
    ['flute-eastern', 'Flute', 130, '#a4d5bb'],
  ]
  const player = new Audio(),
    tempos = document.querySelectorAll('.tempo button')
  player.preservesPitch = true
  let active,
    fit = false,
    frame
  function progress() {
    if (!active) return
    const played = player.currentTime / player.duration || 0
    active.bar.setAttribute('width', 426 * played)
    if (!player.paused) frame = requestAnimationFrame(progress)
  }
  function sync() {
    cancelAnimationFrame(frame)
    for (const loop of loops) {
      const playing = loop === active && !player.paused
      loop.button.setAttribute('aria-pressed', playing)
      loop.button.querySelector('i').textContent = playing ? 'Ⅱ' : '▶'
      if (loop !== active || player.ended) loop.bar.setAttribute('width', 0)
    }
    if (!player.paused) progress()
  }
  function tempo() {
    tempos.forEach((b, i) => b.setAttribute('aria-pressed', i === Number(fit)))
    for (const loop of loops)
      loop.button.querySelector('small').textContent =
        (fit ? 120 : loop[2]) + ' BPM'
    if (active) player.playbackRate = fit ? 120 / active[2] : 1
  }
  tempos.forEach(
    (b, i) =>
      (b.onclick = () => {
        fit = !!i
        tempo()
      }),
  )
  for (const loop of loops) {
    const [id, name, bpm, color] = loop
    const b = (loop.button = document.createElement('button'))
    b.className = 'track'
    b.style.setProperty('--tone', color)
    const path = peaks[id]
      .map((h, i) => 'M' + (3 * i + 1.5) + ' ' + (20 - h / 2) + 'v' + h)
      .join('')
    b.innerHTML =
      '<i aria-hidden="true"></i><span>' +
      name +
      '</span><svg aria-hidden="true" viewBox="0 0 426 40" preserveAspectRatio="none"><clipPath id="' +
      id +
      '"><rect height="40" width="0" fill="white" stroke="none"/></clipPath><path d="' +
      path +
      '" stroke="' +
      color +
      '" opacity=".62"/><path d="' +
      path +
      '" stroke="white" clip-path="url(#' +
      id +
      ')"/></svg><small></small>'
    loop.bar = b.querySelector('rect')
    $('#tracks').append(b)
    b.onclick = () => {
      if (loop === active && !player.paused) return player.pause()
      silence()
      $('#feedback').textContent = ''
      if (active !== loop) {
        active = loop
        player.src = 'studio/' + id + '.mp3'
      }
      tempo()
      player.play().catch((e) => {
        if (e.name !== 'AbortError')
          $('#feedback').textContent = 'Could not play this loop. Try again.'
      })
    }
  }
  player.onpause = player.onplay = player.onended = sync
  player.onloadedmetadata = tempo
  tempo()
  sync()
  audio.addEventListener('play', () => player.pause())
  movie.addEventListener('volumechange', () => {
    if (!movie.muted) player.pause()
  })
  window.addEventListener('blur', () => player.pause())
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) silence()
  }).observe(main)
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) player.pause()
  }).observe($('#tracks'))
  const tools = [
    [
      'Nebula',
      'nebula',
      'Type “warm soft keys” and hear matching presets play your melody at equal loudness. Similar sounds sit together on the map.',
    ],
    [
      'Grand Piano',
      'instrument-grand-piano',
      'Play a sampled concert grand as soon as you open Synkopa. Adjust the tone and stereo width.',
    ],
    [
      'Hybrid',
      'plugin-hybrid',
      'Layer a recording with synth oscillators. Give a piano note the long, soft tail of a pad.',
    ],
    [
      'Pump',
      'plugin-pump',
      'Draw a volume curve to make space for the kick. Duck just the bass or move the whole track.',
    ],
    [
      'Reverb',
      'plugin-reverb',
      'Put a close vocal in a small room or let the last word ring out in a hall.',
    ],
    [
      'Master',
      'plugin-master',
      'Choose a loudness target and let Master listen to your mix. Fine-tune the suggested settings before export.',
    ],
  ]
  for (const [name, file, desc] of tools) {
    const b = document.createElement('button')
    b.textContent = name
    $('#choices').append(b)
    b.onclick = () => {
      for (const btn of $('#choices').children)
        btn.setAttribute('aria-pressed', btn === b)
      const img = $('#window img')
      img.src = 'docs/images/' + file + '.webp'
      img.alt = name + ' in Synkopa'
      $('figcaption strong').textContent = name
      $('figcaption span').textContent = desc
    }
  }
  $('#choices').children[0].click()

  const clients = document.querySelectorAll('#clients button'),
    cmd = $('.command code'),
    copy = $('#copy')
  const commands = [
    cmd.textContent,
    'claude mcp add --scope user synkopa -- synkopa mcp',
  ]
  let timeout
  clients.forEach(
    (b, i) =>
      (b.onclick = () => {
        clients.forEach((btn, j) => btn.setAttribute('aria-pressed', i === j))
        cmd.textContent = commands[i]
        copy.textContent = 'Copy'
      }),
  )
  copy.onclick = async () => {
    const value = cmd.textContent
    clearTimeout(timeout)
    try {
      await navigator.clipboard.writeText(value)
      if (cmd.textContent === value) copy.textContent = 'Copied'
    } catch {
      window.getSelection().selectAllChildren(cmd)
      copy.textContent = 'Select & copy'
    }
    timeout = setTimeout(() => (copy.textContent = 'Copy'), 2000)
  }
}
