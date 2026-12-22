// Sets the march with the app's own engraver (ui/src/views/score) and writes the two sheets on
// the desk: public/studio/score.svg and tab.svg. Run `node score/render.mjs` after a change to
// the engraver. notation.json is the engine's `staff_view` reply for the notes in march.mjs.
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { createServer } from 'vite'

const here = (path) => fileURLToPath(new URL(path, import.meta.url))
const vite = await createServer({
  configFile: false,
  root: here('../../../ui/src/views/score'),
  server: { middlewareMode: true, ws: false },
  optimizeDeps: { noDiscovery: true },
  logLevel: 'error',
})
const { engrave } = await vite.ssrLoadModule('/engrave.ts')
const { fingerScore, TUNINGS } = await vite.ssrLoadModule('/tab.ts')
const { GLYPHS } = await vite.ssrLoadModule('/glyphs.ts')
await vite.close()

const notation = JSON.parse(readFileSync(here('notation.json'), 'utf8'))
const n = (v) => String(+v.toFixed(2))
const MARGIN = 5, TOP = 12, RATIO = 1.414

function draw(m, id) {
  switch (m.t) {
    case 'glyph': {
      const k = m.k ?? 1
      const scale = k === 1 ? '' : ` scale(${n(m.g === 'brace' ? 1.6 : k)} ${n(k)})`
      return `<use href="#${id}-${m.g}" transform="translate(${n(m.x)} ${n(m.y)})${scale}"/>`
    }
    case 'line':
      return `<path class="l" stroke-width="${n(m.w)}" d="M${n(m.x0)} ${n(m.y0)}L${n(m.x1)} ${n(m.y1)}"/>`
    case 'beam':
      return `<path d="M${n(m.x0)} ${n(m.y0)}L${n(m.x1)} ${n(m.y1)}v${n(m.h)}L${n(m.x0)} ${n(m.y0 + m.h)}z"/>`
    case 'tie': {
      const inset = Math.min((m.x1 - m.x0) * 0.3, 1.6),
        far = m.y + m.h * 1.33,
        near = far - 0.27 * Math.sign(m.h)
      return `<path d="M${n(m.x0)} ${n(m.y)}C${n(m.x0 + inset)} ${n(far)} ${n(m.x1 - inset)} ${n(far)} ${n(m.x1)} ${n(m.y)}C${n(m.x1 - inset)} ${n(near)} ${n(m.x0 + inset)} ${n(near)} ${n(m.x0)} ${n(m.y)}z"/>`
    }
    case 'text': {
      const w = m.s.length * m.size * 0.56
      const clear = m.over
        ? `<rect class="p" x="${n(m.x - w / 2 - 0.16)}" y="${n(m.y - 0.6)}" width="${n(w + 0.32)}" height="1.2"/>`
        : ''
      return `${clear}<text class="${m.dim ? 'n' : 't'}" x="${n(m.x)}" y="${n(m.y + (m.left ? 0 : m.size * 0.36))}" font-size="${n(m.size)}"${m.left ? '' : ' text-anchor="middle"'}>${m.s}</text>`
    }
  }
}

function sheet(id, title, score, width, options) {
  const page = engrave(score, { width: width - 2 * MARGIN, ...options })
  const height = width * RATIO
  if (TOP + page.h > height) throw new Error(`${id}: the music is ${page.h + TOP} high, the page ${height}`)
  // what is left over goes between the systems
  const spare = (height - TOP - MARGIN - page.h) / Math.max(1, page.systems.length - 1)
  const used = new Set()
  let body = ''
  page.systems.forEach((s, i) => {
    const plain = [], lit = new Map()
    for (const m of [...s.lines, ...s.marks]) {
      if (m.t === 'glyph') used.add(m.g)
      // a mark several notes share (a beam, a chord's stem) stays in ink
      const own = m.ev?.length === 1 && m.t !== 'line' ? score.events[m.ev[0]] : null
      if (own && !own.rest) {
        const span = `${n(own.onset)} ${n(own.onset + own.lenSteps)}`
        lit.set(span, (lit.get(span) ?? '') + draw(m, id))
      } else plain.push(draw(m, id))
    }
    body += `<g class="system" transform="translate(${MARGIN} ${n(TOP + s.y + i * spare)})">`
    for (const b of s.measures)
      body += `<rect class="bar" data-at="${b.index * page.barSteps}" x="${n(b.x0)}" y="0" width="${n(b.x1 - b.x0)}" height="${n(s.h)}"/>`
    body += plain.join('')
    for (const [span, marks] of lit) body += `<g data-on="${span}">${marks}</g>`
    body += '</g>'
  })
  const defs = [...used].map((g) => `<path id="${id}-${g}" d="${GLYPHS[g].d}"/>`).join('')
  const head = `<text class="title" x="${width / 2}" y="6.6" font-size="4.2" text-anchor="middle">Wedding March</text><text class="by" x="${MARGIN + 1}" y="10.2" font-size="1.7">${title}</text><text class="by" x="${width - MARGIN}" y="10.2" font-size="1.7" text-anchor="end">Felix Mendelssohn, Op. 61</text>`
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${n(height)}"><defs>${defs}</defs>${head}${body}</svg>\n`
  writeFileSync(here(`../public/studio/${id}.svg`), svg)
  console.log(id, page.systems.length, 'systems,', page.systems.map((s) => s.measures.length).join(' '), 'bars;', n(page.h + TOP), 'of', n(height), 'high;', Math.round(svg.length / 1024), 'KB')
}
sheet('score', 'Piano', notation.score, 85, { layout: 'grand', staves: true })
const strings = TUNINGS.guitar
sheet('tab', 'Guitar, melody', notation.tab, 84, {
  layout: 'treble', staves: true, octaveUp: true,
  tab: { strings: strings.length, at: fingerScore(notation.tab, strings) },
})
