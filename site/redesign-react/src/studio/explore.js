import { audition, choices } from './audition'
import { catalog } from './catalog'
import grand from '../../../../ui/src/art/keys/grand-piano.webp'
import harp from '../../../../ui/src/art/keys/harp.webp'
import celesta from '../../../../ui/src/art/keys/celesta.webp'
import bloom from '../../../docs/images/plugin-bloom.webp'
import patina from '../../../docs/images/plugin-patina.webp'
import half from '../../../docs/images/plugin-half-speed.webp'
import score from '../../../docs/images/full-score.webp'
import tab from '../../../docs/images/compose-tab.webp'
import roll from '../../../docs/images/compose-piano-after.webp'

// The path follows the desktop menu labels, in each language.
const languages = {
  en: ['Make music', 'in your language', 'File → Settings → General → Language'],
  pl: ['Twórz muzykę', 'w swoim języku', 'Plik → Ustawienia → Ogólne → Język'],
  de: ['Mach Musik', 'in deiner Sprache', 'Datei → Einstellungen → Allgemein → Sprache'],
  es: ['Crea música', 'en tu idioma', 'Archivo → Ajustes → General → Idioma'],
  fr: ['Créez de la musique', 'dans votre langue', 'Fichier → Paramètres → Général → Langue'],
  ru: ['Создавайте музыку', 'на своём языке', 'Файл → Настройки → Общие → Язык'],
}

const instruments = {
  'grand-piano': [grand, 'Yamaha C5 · Four dynamic layers'],
  harp: [harp, 'Plucked strings · Natural decay'],
  celesta: [celesta, 'Two dynamic layers · One octave up'],
}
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
  const piano = audition(
    $('#numbers'),
    'harp',
    (id, name) => {
      const [image, detail] = instruments[id]
      $('.portrait img').src = image
      $('.portrait figcaption').textContent = name + ' · ' + detail
    },
    () => {
      silence()
      fx.pause()
    },
  )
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
      piano.pause()
    },
  )
  function pause() {
    piano.pause()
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

  const preview = $('#languages [aria-live]')
  const language = navigator.languages
    .map((locale) => locale.split('-')[0])
    .find((code) => Object.hasOwn(languages, code))
  choices($('#languages .variants'), language ?? 'en', (code) => {
    const [title, ending, path] = languages[code]
    preview.lang = code
    const emphasis = document.createElement('em')
    emphasis.textContent = ending
    preview.querySelector('h2').replaceChildren(title + ' ', emphasis)
    preview.querySelector('p').textContent = path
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
