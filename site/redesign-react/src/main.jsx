import React, {useEffect, useRef, useState} from 'react'
import {createRoot} from 'react-dom/client'
import {ArrowDown, ArrowRight, ArrowUpRight, Keyboard} from 'lucide-react'
import {ToggleGroup, ToggleGroupItem} from '@/components/ui/toggle-group'
import {Carousel, CarouselContent, CarouselItem, CarouselPrevious, CarouselNext} from '@/components/ui/carousel'
import sizes from './sizes.json'
import './styles.css'
import {BeatPlayer} from './BeatPlayer'
import {Annotated} from './Annotated'
import {AISection} from './AISection'
import {repo, docs, download, overview, workflow, plugins, inventory} from './content'

const url = p => import.meta.env.BASE_URL + p
const smooth = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth')

const Guide = ({href, children}) => <a className="guide" href={href}>{children}<ArrowUpRight size={14} /></a>
const Download = ({children = 'Download Synkopa'}) => <a className="download" href={download}>{children}<ArrowDown size={17} /></a>

/** The id of the last listed section whose top has passed the reading line. */
function useCurrentSection(ids, offset = 0.35) {
  const [current, setCurrent] = useState(null)
  useEffect(() => {
    let frame = 0
    const sync = () => {
      frame = 0
      let id = null
      for (const key of ids) {
        const el = document.getElementById(key)
        if (el && el.getBoundingClientRect().top <= innerHeight * offset) id = key
      }
      setCurrent(id)
    }
    const schedule = () => { if (!frame) frame = requestAnimationFrame(sync) }
    addEventListener('scroll', schedule, {passive: true})
    addEventListener('resize', schedule)
    sync()
    return () => { removeEventListener('scroll', schedule); removeEventListener('resize', schedule); cancelAnimationFrame(frame) }
  }, [ids.join(), offset])
  return current
}

const navSections = [['workflow', 'Workflow'], ['ai', 'AI tools'], ['plugins', 'Plugins']]

function Header() {
  const current = useCurrentSection(navSections.map(s => s[0]).concat('finish'))
  const active = current === 'finish' ? 'workflow' : current
  return (
    <header className="top">
      <div className="page nav">
        <a href="#top" className="logo" aria-label="Synkopa, back to top"><img src={url('img/icon.png')} width="28" height="28" alt="" />synkopa<span>.</span></a>
        <nav aria-label="Sections">
          {navSections.map(([id, name]) => (
            <a key={id} href={'#' + id} aria-current={active === id ? 'location' : undefined} className={id === 'ai' ? 'nav-ai' : ''}>{name}</a>
          ))}
          <a href={docs}>Docs</a>
        </nav>
        <a className="nav-download" href={download}>Download</a>
      </div>
    </header>
  )
}

function Hero() {
  return (
    <section className="hero page" id="top">
      <div className="hero-copy">
        <p className="kicker"><i aria-hidden="true" />Free · open source · Windows, macOS, Linux</p>
        <h1>Make a whole song in one free DAW<span>.</span></h1>
        <p className="lead">Program beats, record takes, arrange, mix and master in a workflow that will feel familiar if you know FL Studio. No account, no paid tiers.</p>
        <div className="actions"><Download /><Guide href={repo}>Source on GitHub</Guide></div>
        <a className="ai-teaser" href="#ai">
          <span className="ai-teaser-label">AI tools included</span>
          <span>Stems, audio to MIDI, pitch editing, mix and master assistants</span>
          <ArrowRight size={15} aria-hidden="true" />
        </a>
      </div>
      <div className="hero-art">
        <Annotated variant="tags" priority src="media/arrangement-native.png" alt="Synkopa with the Midnight Groove demo song: browser, playlist, mixer and effects" spots={overview} />
      </div>
    </section>
  )
}

function Inventory() {
  return (
    <section className="inventory page" aria-labelledby="inventory-title">
      <h2 id="inventory-title" className="inventory-title">Everything you need is in the box</h2>
      <ul>
        {inventory.map(([count, title, detail]) => <li key={title}><strong>{count}</strong><span><b>{title}</b>{detail}</span></li>)}
      </ul>
    </section>
  )
}

function WorkflowNav() {
  const ids = workflow.map(w => w.id).concat('plugins', 'finish')
  const current = useCurrentSection(ids, 0.45)
  const steps = workflow.map(w => [w.id, w.step]).concat([['plugins', 'Sound'], ['finish', 'Master']])
  const idx = steps.findIndex(s => s[0] === current)
  const list = useRef(null)
  useEffect(() => {
    // On narrow screens the steps scroll sideways; keep the current one in sight.
    const ol = list.current, li = ol?.children[idx]
    if (li && ol.scrollWidth > ol.clientWidth) ol.scrollTo({left: li.offsetLeft - ol.clientWidth / 2 + li.offsetWidth / 2, behavior: smooth()})
  }, [idx])
  return (
    <nav className="workflow-nav" aria-label="Production workflow">
      <ol ref={list} className="page" style={{'--p': Math.max(0, idx) / (steps.length - 1)}}>
        {steps.map(([id, name], i) => (
          <li key={id} className={(i < idx ? 'done ' : '') + (i === idx ? 'now' : '')}>
            <a href={'#' + id} aria-current={i === idx ? 'step' : undefined}><span>{String(i + 1).padStart(2, '0')}</span>{name}</a>
          </li>
        ))}
      </ol>
    </nav>
  )
}

function Chapter({c, n}) {
  return (
    <section id={c.id} className="chapter page">
      <header className="chapter-head">
        <p className="kicker"><i aria-hidden="true" />{String(n).padStart(2, '0')} · {c.step}</p>
        <h2>{c.title}</h2>
        <div className="chapter-side">
          <p className="lead">{c.lead}</p>
          <p className="chapter-meta"><Keyboard size={15} aria-hidden="true" /><span>{c.how}</span></p>
          <Guide href={docs + c.guide}>Read the guide</Guide>
        </div>
      </header>
      <Annotated src={c.src} gif={c.gif} alt={c.alt} spots={c.spots} maxWidth={c.maxWidth} />
    </section>
  )
}

function Plugins() {
  const [api, setApi] = useState(), [index, setIndex] = useState(1), [count, setCount] = useState(0)
  useEffect(() => {
    if (!api) return
    const sync = () => { setIndex(api.selectedScrollSnap() + 1); setCount(api.scrollSnapList().length) }
    sync(); api.on('select', sync); api.on('reInit', sync)
    return () => { api.off('select', sync); api.off('reInit', sync) }
  }, [api])
  return (
    <section className="chapter page plugins" id="plugins">
      <header className="chapter-head">
        <p className="kicker"><i aria-hidden="true" />06 · Sound</p>
        <h2>Instruments and effects that ship with it</h2>
        <div className="chapter-side">
          <p className="lead">Synths, samplers and the effects for a finished mix. Your own VST3 plugins load next to them.</p>
          <Guide href={docs + 'plugins.html'}>All plugins</Guide>
        </div>
      </header>
      <Carousel setApi={setApi} opts={{align: 'start', containScroll: 'trimSnaps'}} className="plugin-carousel">
        <CarouselContent className="-ml-6">
          {plugins.map(([name, key, desc]) => {
            const p = 'docs/images/plugin-' + key + '.webp', [w, h] = sizes[p]
            return (
              <CarouselItem key={key} className="basis-auto pl-6">
                <figure>
                  <div className="plugin-image" style={{width: 'min(' + Math.round(w * Math.min(1, 320 / h)) + 'px, 82vw)'}}>
                    <img src={url(p)} alt={name + ' plugin window'} width={w} height={h} loading="lazy" />
                  </div>
                  <figcaption><b>{name}</b>{desc}</figcaption>
                </figure>
              </CarouselItem>
            )
          })}
        </CarouselContent>
        <div className="rail-footer"><span>{index} / {count}</span><div className="rail-arrows"><CarouselPrevious /><CarouselNext /></div></div>
      </Carousel>
    </section>
  )
}

function Finish() {
  return (
    <section id="finish" className="chapter page finish">
      <header className="chapter-head">
        <p className="kicker"><i aria-hidden="true" />07 · Master</p>
        <h2>Master it and export</h2>
        <div className="chapter-side">
          <p className="lead">Pick a loudness target, let Master measure the whole song, then export a WAV or MP3, a seamless loop, or one stem per mixer insert.</p>
          <p className="chapter-meta"><Keyboard size={15} aria-hidden="true" /><span>File → Export audio… · Ctrl+Shift+R</span></p>
          <div className="finish-links"><a className="guide" href="#smart-master">See Master in action<ArrowDown size={14} /></a><Guide href={docs + 'export.html'}>Export guide</Guide></div>
        </div>
      </header>
    </section>
  )
}

/** A/B player that keeps the playhead when switching versions. */
function AB({a, b, labels}) {
  const [active, setActive] = useState('a'), ref = useRef(null)
  function change(value) {
    if (!value || value === active) return
    const el = ref.current, t = el.currentTime, wasPlaying = !el.paused
    el.pause(); setActive(value)
    el.addEventListener('loadedmetadata', () => {
      if (Number.isFinite(el.duration)) el.currentTime = Math.min(t, Math.max(0, el.duration - 0.05))
      if (wasPlaying) el.play().catch(() => {})
    }, {once: true})
    el.src = url('docs/audio/' + (value === 'a' ? a : b)); el.load()
  }
  return (
    <div className="ab">
      <ToggleGroup type="single" value={active} onValueChange={change} variant="outline" aria-label="Version">
        <ToggleGroupItem value="a">{labels[0]}</ToggleGroupItem>
        <ToggleGroupItem value="b">{labels[1]}</ToggleGroupItem>
      </ToggleGroup>
      <audio ref={ref} controls preload="none" src={url('docs/audio/' + a)} aria-label="Audio comparison" />
    </div>
  )
}

function App() {
  useEffect(() => {
    // Old links used ?mode=ai for the separate AI page; it is now a section.
    const u = new URL(location.href)
    if (u.searchParams.get('mode') === 'ai') {
      u.searchParams.delete('mode'); if (!u.hash) u.hash = 'ai'
      history.replaceState(null, '', u)
      requestAnimationFrame(() => document.getElementById(u.hash.slice(1))?.scrollIntoView())
    }
    // Only one audio element plays at a time.
    const stop = e => { if (e.target instanceof HTMLMediaElement) document.querySelectorAll('audio,video').forEach(x => { if (x !== e.target) x.pause() }) }
    document.addEventListener('play', stop, true)
    return () => document.removeEventListener('play', stop, true)
  }, [])
  return (
    <>
      <a className="skip" href="#workflow">Skip to the workflow</a>
      <Header />
      <main>
        <Hero />
        <Inventory />
        <div className="page"><BeatPlayer /></div>
        <div id="workflow" className="workflow">
          <WorkflowNav />
          {workflow.map((c, i) => <Chapter key={c.id} c={c} n={i + 1} />)}
          <Plugins />
          <Finish />
        </div>
        <AISection AB={AB} />
        <section className="final page">
          <h2>Start your next track tonight<span>.</span></h2>
          <div><Download /><p>Windows · macOS · Linux · AGPL-3.0</p></div>
        </section>
      </main>
      <footer className="page">
        <span className="logo small">synkopa<span>.</span></span>
        <nav aria-label="Footer"><a href={docs}>Docs</a><a href={repo}>GitHub</a><a href={repo + '/releases'}>Releases</a></nav>
      </footer>
    </>
  )
}

createRoot(document.getElementById('root')).render(<App />)
