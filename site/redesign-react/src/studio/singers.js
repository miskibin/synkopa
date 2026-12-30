// The choir's stage as the app's own ChoirStage draws it (same places, from ui/src/lib/choir.ts), with the
// two soloists at the sides, where the mix has them. Canvas only; luna.js feeds it.
import { choirPlaces } from '../../../../ui/src/lib/choir'

export const SINGERS = 66 // 16 of each part, then the soprano and the baritone
const HUES = ['#ffc98a', '#f0978a', '#7fb4f2', '#9b8cf0']
const NAMES = ['Sopranos', 'Altos', 'Tenors', 'Basses']
const DARK = '#0b0b0d'

export function choirStage(canvas) {
  const looks = Array.from({ length: SINGERS }, () => ({ level: 0, open: 0 }))
  let W = 0
  let H = 0
  let people = []
  let names = []

  function layout() {
    W = canvas.clientWidth
    H = canvas.clientHeight
    if (!W || !H) return
    const d = Math.min(2, devicePixelRatio)
    canvas.width = Math.round(W * d)
    canvas.height = Math.round(H * d)
    const side = Math.min(W * 0.17, 150)
    const front = Math.min(H * 0.2, side * 0.34)
    const places = choirPlaces([0, 1, 2, 3], 16, 100, W - 2 * side, H - 26)
    people = places
      .map((q) => ({ ...q, x: q.x + side, look: q.part * 16 + q.i, hue: HUES[q.part] }))
      .sort((a, b) => b.row - a.row)
    names = NAMES.map((name, part) => {
      const mine = people.filter((q) => q.part === part)
      const x = mine.reduce((sum, q) => sum + q.x, 0) / mine.length
      return { name, x, hue: HUES[part], from: part * 16, n: 16 }
    })
    ;['Soprano', 'Baritone'].forEach((name, i) => {
      const x = i ? W - side / 2 : side / 2
      const hue = HUES[i * 2]
      people.push({ x, y: H - 26 - front, size: front, look: 64 + i, hue, light: true })
      names.push({ name, x, hue, from: 64 + i, n: 1 })
    })
    draw()
  }

  function draw() {
    if (!W) return
    const g = canvas.getContext('2d')
    g.setTransform(canvas.width / W, 0, 0, canvas.height / H, 0, 0)
    g.clearRect(0, 0, W, H)
    for (const { x, y, size, look, hue, light } of people) {
      const { level, open } = looks[look]
      if (light) {
        const floor = y + size * 0.95
        const beam = g.createLinearGradient(0, 0, 0, floor)
        beam.addColorStop(0, 'transparent')
        beam.addColorStop(1, hue)
        g.fillStyle = beam
        g.globalAlpha = 0.04 + 0.2 * level
        g.beginPath()
        g.moveTo(x - size * 0.35, 0)
        g.lineTo(x + size * 0.35, 0)
        g.lineTo(x + size * 1.45, floor)
        g.lineTo(x - size * 1.45, floor)
        g.fill()
      }
      g.beginPath()
      g.arc(x, y - size * 0.62, size * 0.5, 0, 7)
      g.moveTo(x - size * 0.95, y + size * 0.95)
      g.bezierCurveTo(x - size * 0.95, y - size * 0.02, x + size * 0.95, y - size * 0.02, x + size * 0.95, y + size * 0.95)
      g.closePath()
      g.globalAlpha = 1
      g.fillStyle = g.strokeStyle = DARK
      g.fill()
      g.lineWidth = 2.5
      g.stroke()
      g.fillStyle = g.strokeStyle = hue
      g.globalAlpha = 0.2 + 0.8 * level
      g.fill()
      g.lineWidth = 1
      g.globalAlpha = 0.35
      g.stroke()
      g.globalAlpha = 1
      g.fillStyle = DARK
      g.beginPath()
      g.ellipse(x, y - size * 0.45, size * 0.17, Math.max(0.5, size * 0.24 * open), 0, 0, 7)
      g.fill()
    }
    g.textAlign = 'center'
    g.font = '500 ' + (W < 520 ? 11 : 13) + 'px Arial, sans-serif'
    for (const { name, x, hue, from, n } of names) {
      let loud = 0
      for (let i = from; i < from + n; i++) loud = Math.max(loud, looks[i].level)
      g.fillStyle = loud > 0.15 ? hue : '#a59eab'
      g.fillText(name, x, H - 6)
    }
  }

  // one sixtieth of a second towards `frame` (null: silence); returns how much still moves
  function follow(frame) {
    let moves = 0
    looks.forEach((l, i) => {
      const level = frame ? frame[i * 2] / 24 : 0
      const open = frame ? frame[i * 2 + 1] / 12 : 0
      moves = Math.max(moves, Math.abs(level - l.level), Math.abs(open - l.open))
      l.level += (level - l.level) * (level > l.level ? 0.28 : 0.11)
      l.open += (open - l.open) * 0.28
    })
    return moves
  }

  new ResizeObserver(layout).observe(canvas)
  return { follow, draw }
}
