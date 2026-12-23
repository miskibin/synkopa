// The sheet music on the desk. Two pages lie on the photo; the open one rises to face the
// visitor and its notes light up with the recording. `score/render.mjs` makes the pages.
const BPM = 140
const box = document.querySelector('#sheets')
const pages = {}
for (const name of ['tab', 'score']) {
  const el = document.createElement('div')
  el.className = 'sheet ' + name
  box.append(el)
  pages[name] = { el, notes: [], bars: [], ready: load(name, el) }
}
async function load(name, el) {
  try {
    const reply = await fetch('studio/' + name + '.svg')
    if (!reply.ok) throw new Error(reply.status)
    el.innerHTML = await reply.text()
  } catch {
    el.classList.add('missing')
    return
  }
  pages[name].notes = [...el.querySelectorAll('[data-on]')].map((note) => {
    const [from, to] = note.dataset.on.split(' ').map(Number)
    return { note, from, to, lit: false }
  })
  pages[name].bars = [...el.querySelectorAll('.bar')]
}

export function initSheets({ main, stage, inline, audio, mobile, play }) {
  let open = null,
    frame,
    line
  const step = () => (audio.currentTime * BPM * 4) / 60
  // Where the open page stands: beside the text, and as far up as the music has come.
  function place() {
    if (!open || mobile.matches) return
    const { el } = pages[open],
      top = document.querySelector('header').offsetHeight * 0.85,
      room = main.clientHeight - top - 16,
      height = el.offsetHeight,
      systems = el.querySelectorAll('.system').length
    const down =
      height <= room
        ? top + (room - height) / 2
        : top - (height - room) * (systems > 1 ? (line ?? 0) / (systems - 1) : 0)
    const x = main.clientWidth * 0.045 + el.offsetWidth / 2,
      y = down + height / 2
    // from the window to the stage, which is centred in it
    for (const [name, at, size, full] of [
      ['--x', x, main.clientWidth, stage.clientWidth],
      ['--y', y, main.clientHeight, stage.clientHeight],
    ])
      el.style.setProperty(name, at + (full - size) / 2 + 'px')
  }
  function light(at) {
    for (const n of pages[open].notes) {
      const lit = at >= n.from && at < n.to
      if (lit !== n.lit) n.note.classList.toggle('on', (n.lit = lit))
    }
    const bar = pages[open].bars.findLast((b) => at >= b.dataset.at)
    if (!bar) return
    const system = [...bar.parentNode.parentNode.querySelectorAll('.system')]
    const now = system.indexOf(bar.parentNode)
    if (now !== line) {
      line = now
      place()
    }
  }
  function follow() {
    light(audio.paused ? -1 : step())
    frame = requestAnimationFrame(follow)
  }
  function show(name) {
    if (open && open !== name) {
      light(-1)
      const { el } = pages[open]
      el.classList.remove('open')
      // back to its place on the desk
      el.removeAttribute('style')
      if (el.parentNode !== box) box.append(el)
    }
    cancelAnimationFrame(frame)
    open = name
    line = undefined
    if (!name) return
    const { el } = pages[name]
    el.classList.add('open')
    const parent = mobile.matches ? inline : box
    if (el.parentNode !== parent) parent.append(el)
    place()
    follow()
  }
  for (const { el } of Object.values(pages))
    el.addEventListener('click', (e) => {
      if (!el.classList.contains('open')) return
      e.stopPropagation()
      const bar = e.target.closest('.system')?.querySelectorAll('.bar')
      if (!bar) return
      const hit = [...bar].find((b) => {
        const r = b.getBoundingClientRect()
        return e.clientX >= r.left && e.clientX < r.right
      })
      if (hit) play((hit.dataset.at * 60) / BPM / 4)
    })
  return {
    show,
    place,
    get open() {
      return open
    },
  }
}
