// Every take has the same 34 s timeline. Keep the requested position even if a
// second instrument is picked before the browser has loaded the first one.
const duration = 34
const clock = (s) => '0:' + String(Math.floor(s)).padStart(2, '0')

export function choices(group, initial, select) {
  function choose(button) {
    for (const b of group.children) b.setAttribute('aria-pressed', b === button)
    select(button.value, button.textContent)
  }
  for (const button of group.children) button.onclick = () => choose(button)
  choose(group.querySelector(`[value="${initial}"]`))
}

export function audition(section, initial, display, beforePlay) {
  const group = section.querySelector('.variants')
  const ensemble = section.querySelector('.ensemble input')
  const box = section.querySelector('.transport')
  box.innerHTML = `
    <button class="listen"><span aria-hidden="true"></span></button>
    <div class="roll">
      <input type="range" min="0" max="${duration}" step="0.1" value="0" aria-label="Seek in Prelude in C major">
    </div>
    <small></small>
    <span role="status"></span>`
  const button = box.querySelector('button')
  const slider = box.querySelector('input')
  const time = box.querySelector('small')
  const status = box.querySelector('[role=status]')
  const player = new Audio()
  player.preload = 'none'
  let position = 0
  let selected

  function paint() {
    slider.value = position
    slider.setAttribute('aria-valuetext', clock(position))
    box.style.setProperty('--played', (100 * position) / duration + '%')
    time.textContent = clock(position) + ' / ' + clock(duration)
  }

  player.ontimeupdate = () => {
    if (player.paused || player.readyState < 1) return
    position = Math.min(duration, player.currentTime)
    paint()
  }

  function sync() {
    button.dataset.playing = !player.paused
    button.setAttribute(
      'aria-label',
      (player.paused ? 'Play ' : 'Pause ') + selected,
    )
    paint()
  }

  function failed() {
    player.pause()
    status.textContent = 'Could not play this take. Press play to retry.'
    sync()
  }
  player.onerror = failed

  function play() {
    beforePlay()
    status.textContent = ''
    if (player.error) player.load()
    if (position >= duration) position = 0
    player.currentTime = position
    const take = selected
    player.play().catch((e) => {
      if (e.name !== 'AbortError' && selected === take) failed()
    })
    sync()
  }

  button.onclick = () => (player.paused ? play() : player.pause())
  slider.oninput = () => {
    position = slider.valueAsNumber
    player.currentTime = position
    paint()
  }
  player.onplaying = sync
  player.onpause = () => {
    if (player.paused && player.readyState >= 1 && !player.ended) {
      position = Math.min(duration, player.currentTime)
    }
    sync()
  }
  player.onended = () => {
    position = 0
    sync()
  }
  function select(id, name) {
    const label = ensemble?.checked ? name + ' with ensemble' : name
    if (selected === label) return
    const resume = !player.paused
    if (resume && player.readyState >= 1)
      position = Math.min(duration, player.currentTime)
    selected = label
    player.pause()
    const take = ensemble?.checked ? 'ensemble-' + id : id
    player.src = 'studio/prelude-' + take + '.mp3'
    if (ensemble) {
      const midi = section.querySelector('a[download]')
      midi.href = ensemble.checked
        ? 'studio/prelude-' + take + '.mid'
        : 'studio/prelude.mid'
      midi.textContent = ensemble.checked ? 'Ensemble MIDI ↓' : 'Solo MIDI ↓'
    }
    status.textContent = ''
    display(id, name)
    sync()
    if (resume) play()
  }
  choices(group, initial, select)
  if (ensemble) {
    ensemble.onchange = () => {
      const lead = group.querySelector('[aria-pressed=true]')
      select(lead.value, lead.textContent)
    }
  }
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) player.pause()
  }).observe(section.querySelector('.spread'))
  return player
}
