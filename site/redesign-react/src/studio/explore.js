import { audition, choices } from './audition'
import { catalog } from './catalog'
import { initLuna } from './luna'
import bloom from '../../../docs/images/plugin-bloom.webp'
import patina from '../../../docs/images/plugin-patina.webp'
import half from '../../../docs/images/plugin-half-speed.webp'
import score from '../../../docs/images/full-score.webp'
import tab from '../../../docs/images/compose-tab.webp'
import roll from '../../../docs/images/compose-piano-after.webp'

const effects = {
  'grand-piano': [
    'docs/images/instrument-grand-piano.webp',
    'The sampled grand piano with its factory settings.',
  ],
  bloom: [
    bloom,
    'Velvet Cloud turns the piano’s attacks into a soft pad that lingers between chords.',
  ],
  patina: [
    patina,
    'The piano drifts slightly out of tune over a bed of vinyl crackle.',
  ],
  'half-speed': [
    half,
    'After the first bar, the piano drops an octave and restarts on each downbeat.',
  ],
}

export function initExplore({ $, main, movie, audio, silence }) {
  const luna = initLuna($('#luna'), () => {
    silence()
    fx.pause()
  })
  const fx = audition(
    $('#tools'),
    'bloom',
    (id, name) => {
      const [image, detail] = effects[id]
      $('#window img').src = image
      $('#window img').alt = name + ' in Synkopa'
      $('#tools figcaption strong').textContent = name
      $('#tools figcaption span').textContent = detail
    },
    () => {
      silence()
      luna.pause()
    },
  )
  function pause() {
    luna.pause()
    fx.pause()
  }
  audio.addEventListener('play', () => {
    if (!audio.muted) pause()
  })
  audio.addEventListener('volumechange', () => {
    if (!audio.paused && !audio.muted) pause()
  })
  movie.addEventListener('volumechange', () => {
    if (!movie.muted) pause()
  })
  window.addEventListener('blur', pause)
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) silence()
  }).observe(main)

  catalog($('#catalog .groups'))
  choices($('#choices'), 'full-score', (id, name) => {
    const img = $('#compose img')
    img.src = {
      'full-score': score,
      'compose-tab': tab,
      'compose-piano-after': roll,
    }[id]
    img.alt = name + ' in Synkopa'
  })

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
