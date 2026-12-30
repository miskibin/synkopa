// The effect picker groups FET under Compressor. Amber ships separately as a VST3.
const groups = {
  Instruments: {
    instruments: {
      'Synkopa Piano': 'synkopa-piano',
      'Synkopa Choir': 'synkopa-choir',
      'Synkopa Instruments': 'synkopa-instruments',
      Synthesizer: 'synthesizer',
      Hybrid: 'hybrid',
      Resonator: 'resonator',
      'Music Box': 'music-box',
      Sampler: 'sampler',
    },
  },
  'Sound design': {
    'creative-effects': {
      Bloom: 'bloom',
      Patina: 'patina',
      'Half-Speed': 'half-speed',
      Warp: 'warp',
      Saturator: 'saturator',
      Filter: 'filter',
      Phaser: 'phaser',
      Chorus: 'chorus',
    },
  },
  'Voice & harmony': {
    'creative-effects': {
      'Pitch Correct': 'pitch-correct',
      'Pitch & Formant': 'voice',
      Vocoder: 'vocoder',
      Denoiser: 'denoiser',
    },
    dynamics: { 'Vocal Leveler': 'vocal-rider', 'De-esser': 'de-esser' },
    'audio-analysis': { Chords: 'play-along' },
  },
  Mixing: {
    'creative-effects': { Reverb: 'reverb', Delay: 'delay', Stereo: 'stereo' },
    dynamics: {
      'Parametric EQ': 'parametric-eq',
      Compressor: 'compressor',
      Multiband: 'multiband',
      Gate: 'gate',
      Pump: 'pump',
      Limiter: 'limiter',
    },
    mastering: { Master: 'master', Analyzer: 'analyzer' },
  },
}

export function catalog(container) {
  for (const [title, pages] of Object.entries(groups)) {
    const group = document.createElement('div')
    const heading = document.createElement('h3')
    heading.textContent = title
    group.append(heading)
    for (const [page, entries] of Object.entries(pages)) {
      for (const [label, anchor] of Object.entries(entries)) {
        const link = document.createElement('a')
        link.href = `./docs/${page}.html#${anchor}`
        link.textContent = label
        group.append(link)
      }
    }
    container.append(group)
  }
}
