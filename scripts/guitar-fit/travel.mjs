// Run from the checkout root with refs/ present. Mark Bodino, Romance and
// Lágrima (CC BY 3.0). Only the scrapes between attacks, in seconds.
import { readFileSync, writeFileSync } from 'node:fs'
import { fft } from './fft.mjs'

const cuts = [
  ['romance', [71.356, 71.512, 104.931, 105.086, 129.928]],
  ['ref_lag', [11.406, 13.076]],
]
const rate = 48000, size = 2048, hop = size / 4, length = 5760
const window = Float64Array.from({ length: size }, (_, i) => Math.sin(Math.PI * i / size) ** 2)

function scrape(wave, start) {
  const at = wave.indexOf('data') + 8 + Math.round(start * rate) * 4
  const mono = i => (wave.readInt16LE(at + 4*i) + wave.readInt16LE(at + 4*i + 2)) / 65536
  const out = new Float64Array(length)
  for (let offset = hop - size; offset < length; offset += hop) {
    const [re, im] = fft(window.map((w, i) => w * mono(offset + i)))
    const mag = re.map((x, i) => Math.hypot(x, im[i]))
    // Keep broadband friction. Reject narrow peaks (sustained partials)
    // against the local floor, including their skirts. Discard the whole
    // low register and taper the top before decimating.
    for (let i = 0; i <= size / 2; i++) {
      const hz = i * rate / size
      let gain = 0
      if (hz > 1200 && hz < 10800) {
        const floor = mag.slice(i - 12, i + 13).sort()[8]
        const line = Math.max(mag[i-1], mag[i], mag[i+1]) / (5 * floor + 1e-10)
        const band = Math.min(1, (hz - 1200) / 700, (10800 - hz) / 3300)
        gain = band / (1 + line ** 4)
      }
      re[i] *= gain
      im[i] *= gain
      if (i > 0 && i < size / 2) {
        re[size - i] = re[i]
        im[size - i] = -im[i]
      }
    }
    fft(re, im, true)
    for (let i = Math.max(0, -offset); i < Math.min(size, length - offset); i++) {
      out[offset + i] += re[i] * window[i] / 1.5
    }
  }
  // 120 ms mono, 24 kHz signed little-endian. Leave room for transients.
  const rms = Math.sqrt(out.reduce((s, x) => s + x*x, 0) / length)
  const scale = Math.min(3900 / rms, 32000 / Math.max(...out.map(Math.abs)))
  const bytes = Buffer.alloc(length)
  for (let i = 0; i < length; i += 2) bytes.writeInt16LE(Math.round(out[i] * scale), i)
  return bytes
}

const pieces = cuts.flatMap(([name, starts]) => {
  const wave = readFileSync(`refs/${name}.wav`)
  if (wave.readUInt32LE(24) !== rate || wave.readUInt16LE(22) !== 2 || wave.readUInt16LE(34) !== 16)
    throw Error('Expected 48 kHz stereo 16-bit audio')
  return starts.map(t => scrape(wave, t))
})
writeFileSync('crates/instruments/src/guitar/travel.bin', Buffer.concat(pieces))
