import React,{useEffect,useRef,useState} from 'react'
import {createRoot} from 'react-dom/client'
import {ArrowDown,ArrowUpRight,Play,Pause} from 'lucide-react'
import {Button} from '@/components/ui/button'
import {ToggleGroup,ToggleGroupItem} from '@/components/ui/toggle-group'
import {Carousel,CarouselContent,CarouselItem,CarouselPrevious,CarouselNext} from '@/components/ui/carousel'
import sizes from './sizes.json'
import './styles.css'
import {BeatPlayer} from './BeatPlayer'
import {flushSync} from 'react-dom'
import {AIExperience} from './AIExperience'
const repo='https://github.com/miskibin/synkopa',docs='https://miskibin.github.io/synkopa/docs/',download=repo+'/releases/latest'
const url=p=>import.meta.env.BASE_URL+p
const pic=p=>'docs/images/'+p+'.webp'
const Link=({href,children})=><a className="guide" href={href}>{children}<ArrowUpRight size={14}/></a>
const Download=({children='Download Synkopa'})=><Button asChild className="download"><a href={download}>{children}<ArrowDown size={17}/></a></Button>
function Media({src,alt,animate,priority=false,caption,maxWidth}){
 const ref=useRef(null),[visible,setVisible]=useState(false),[playing,setPlaying]=useState(()=>!matchMedia('(prefers-reduced-motion: reduce)').matches)
 const [w,h]=sizes[src]??[1100,620]
 useEffect(()=>{if(!animate)return;const obs=new IntersectionObserver(([e])=>setVisible(e.isIntersecting),{rootMargin:'100px'});if(ref.current)obs.observe(ref.current);return()=>obs.disconnect()},[animate])
 return <figure className="media" ref={ref} style={{maxWidth:Math.min(w,maxWidth??w)}}>
 <div className="media-inner"><img src={url(animate&&visible&&playing?animate:src)} width={w} height={h} alt={alt} loading={priority?'eager':'lazy'} decoding="async" fetchPriority={priority?'high':'auto'}/>
 {animate&&<Button size="icon" variant="secondary" className="motion-button" aria-label={playing?'Pause animation':'Play animation'} onClick={()=>setPlaying(v=>!v)}>{playing?<Pause size={15}/>:<Play size={15}/>}</Button>}</div>
 {caption&&<figcaption>{caption}</figcaption>}</figure>
}
function AB({a,b,labels=['Original','Processed']}){
 const [active,setActive]=useState('a'),ref=useRef(null),pending=useRef(null)
 const sources={a,b}
 function change(value){
  if(!value||value===active)return
  const el=ref.current,previous=pending.current,t=previous?.time??el.currentTime,wasPlaying=previous?.playing??!el.paused
  if(previous)el.removeEventListener('loadedmetadata',previous.handler)
  el.pause();setActive(value)
  const handler=()=>{pending.current=null;if(Number.isFinite(el.duration))el.currentTime=Math.min(t,Math.max(0,el.duration-.05));if(wasPlaying)el.play().catch(()=>{})}
  pending.current={handler,time:t,playing:wasPlaying};el.addEventListener('loadedmetadata',handler,{once:true});el.src=url('docs/audio/'+sources[value]);el.load()
 }
 useEffect(()=>()=>{const el=ref.current;if(el&&pending.current)el.removeEventListener('loadedmetadata',pending.current.handler);pending.current=null},[])
 return <div className="ab"><ToggleGroup type="single" value={active} onValueChange={change} variant="outline" aria-label="Audio comparison"><ToggleGroupItem value="a">{labels[0]}</ToggleGroupItem><ToggleGroupItem value="b">{labels[1]}</ToggleGroupItem></ToggleGroup><audio ref={ref} controls preload="none" src={url('docs/audio/'+a)} aria-label="Audio comparison"/></div>
}
function Chapter({id,label,title,description,src,alt,caption,animate,layout='',guide,children,maxWidth}){
 return <section id={id} className={'chapter '+layout}><div className="chapter-copy"><p className="label">{label}</p><h2>{title}<span>.</span></h2><p className="lead">{description}</p>{guide&&<Link href={docs+guide}>Read the guide</Link>}{children}</div><Media src={src} alt={alt} animate={animate} caption={caption} maxWidth={maxWidth}/></section>
}
const traditional=[
{id:'compose',label:'01 / Compose',title:'Write the next melody',description:'Draw chords, shape melodies and edit velocity. Build ideas in the Piano Roll with scale guides and precise note editing.',src:'media/piano-roll.png',animate:'media/piano-roll.gif',alt:'Piano Roll showing a four-bar chord progression, melody and velocities',caption:'Midnight Groove · recorded in Synkopa at 150% UI scale',layout:'wide',guide:'patterns.html#piano-roll'},
{id:'beatmaking',label:'02 / Beatmaking',title:'Find your groove',description:'Layer drums, program rhythms and build patterns. The Channel Rack will feel familiar to FL Studio users.',src:'media/channel-rack.png',animate:'media/channel-rack.gif',alt:'Channel Rack with a layered drum beat and melodic instruments',caption:'Midnight Groove · actual application animation',layout:'reverse',guide:'patterns.html'},
{id:'record',label:'03 / Record',title:'Keep the best take',description:'Record multiple passes and select the best parts of each take. Synkopa builds a single comp while preserving your original recordings.',src:'media/comping-native.png',animate:'media/comping-native.gif',alt:'Three vocal takes being combined by dragging across take lanes in Synkopa',caption:'Comping · select ranges from three takes · actual application recording',layout:'wide',guide:'record.html#comp'},
{id:'arrange',label:'04 / Arrange',title:'Give the track its shape',description:'Arrange patterns, recordings and automation. Edit timing and build the complete track in the Playlist.',src:'media/arrangement-native.png',alt:'Midnight Groove Playlist and Mixer',caption:'Actual Synkopa project',layout:'wide',guide:'arrangement.html'},
{id:'mix',label:'05 / Mix',title:'Mix the whole track',description:'Balance instruments, route mixer channels and build effects chains. See each channel’s signal and routing while your project plays.',src:'media/mixer-native.png',animate:'media/mixer-native.gif',alt:'Synkopa mixer during playback with active meters, routing and effects chain',caption:'Midnight Groove · live meters, channel routing and effects',layout:'wide',guide:'mix.html'}
]
const pluginData=[['Synthesizer','synth','Wavetable synthesis'],['Bloom','bloom','Granular textures'],['Pump','pump','Rhythmic ducking'],['Parametric EQ','eq','Dynamic frequency shaping'],['Hybrid','hybrid','Layer samples and synthesis'],['Patina','patina','Tape and vinyl textures'],['Master','master','Song-aware mastering'],['Sampler','sampler','Sample editing and slicing'],['Reverb','reverb','Space and depth']]
function PluginRail(){const [api,setApi]=useState(),[index,setIndex]=useState(0),[count,setCount]=useState(0);useEffect(()=>{if(!api)return;const sync=()=>{setIndex(api.selectedScrollSnap()+1);setCount(api.scrollSnapList().length)};sync();api.on('select',sync);api.on('reInit',sync);return()=>{api.off('select',sync);api.off('reInit',sync)}},[api]);return <section className="chapter plugins" id="plugins"><div className="section-head"><div><p className="label">06 / Built-in plugins</p><h2>Shape your sound<span>.</span></h2></div><div><p className="lead">Explore the instruments and effects that ship with Synkopa. You can also load your own plugins.</p><Link href={docs+'plugins.html'}>Explore all plugins</Link></div></div><Carousel setApi={setApi} opts={{align:'start',containScroll:'trimSnaps',dragFree:false}} className="plugin-carousel"><CarouselContent className="-ml-6">{pluginData.map(([n,k,d])=>{const p=pic('plugin-'+k),[w,h]=sizes[p];return <CarouselItem key={k} className="basis-auto pl-6"><figure><div className="plugin-image" style={{width:'min('+Math.round(w*Math.min(1,320/h))+'px, 82vw)'}}><img src={url(p)} alt={n+' interface'} width={w} height={h} loading="lazy"/></div><figcaption>{n}<small>{d}</small></figcaption></figure></CarouselItem>})}</CarouselContent><div className="rail-footer"><span>{index} / {count}</span><div className="rail-arrows"><CarouselPrevious/><CarouselNext/></div></div></Carousel></section>}
function WorkflowNav(){
 const steps=[['compose','Compose'],['record','Record'],['arrange','Arrange'],['mix','Mix'],['master','Master']]
 const [active,setActive]=useState('compose')
 useEffect(()=>{let frame=0;const sync=()=>{frame=0;const header=document.querySelector('.top')?.offsetHeight||74;let id='compose';for(const [key] of steps){if((document.getElementById(key)?.getBoundingClientRect().top??Infinity)<=header+innerHeight*.32)id=key}setActive(id)};const schedule=()=>{if(!frame)frame=requestAnimationFrame(sync)};window.addEventListener('scroll',schedule,{passive:true});window.addEventListener('resize',schedule);sync();return()=>{window.removeEventListener('scroll',schedule);window.removeEventListener('resize',schedule);cancelAnimationFrame(frame)}},[])
 return <div className="workflow-nav"><p className="label">The workflow</p><nav aria-label="Production workflow">{steps.map(([id,name])=><a href={'#'+id} key={id} aria-current={active===id?'location':undefined}>{name}</a>)}</nav></div>
}
function ReadyToCreate(){
 const inventory=[
  ['304','Hand-picked samples','Drums, 808s, percussion & melodic one-shots'],
  ['35','Audio loops','Melodic and percussion loops with tempo labels'],
  ['284','Factory presets','70 synth patches · 214 effect presets'],
  ['5','Built-in instruments','Synth, Sampler, Instruments, Music Box & Hybrid'],
  ['25','Built-in effects','Mixing, creative effects & mastering']
 ]
 return <section className="ready-section" aria-labelledby="ready-title">
  <div className="ready-heading"><div><p className="label">Included with Synkopa</p><h2 id="ready-title">Ready out of the box<span>.</span></h2></div><p>Make music from the first launch. A curated library, playable instruments and the effects you need to finish a track. No extra purchases required.</p></div>
  <div className="ready-inventory">{inventory.map(([count,title,detail])=><div key={title}><strong>{count}</strong><h3>{title}</h3><p>{detail}</p></div>)}</div>
  <div className="ready-footer"><p><strong>17 sampled instrument sounds</strong> in Synkopa Instruments: grand piano included, 16 more free to download.</p><Link href={docs+'plugins.html'}>Explore instruments &amp; effects</Link></div>
 </section>
}
function Traditional(){return <><section className="hero traditional-hero" id="home"><div><p className="label">Music production software / open source</p><h1>Free, open-source<br/>DAW<span>.</span></h1><p className="lead">A full-featured digital audio workstation for composing, recording, arranging, mixing and mastering. Everything you need to start making music.</p><div className="actions"><Download/><Link href={repo}>View source</Link></div><p className="platform">Windows · macOS · Linux</p></div><div className="hero-art"><Media src="media/arrangement-native.png" alt="Midnight Groove in Synkopa" priority caption="Midnight Groove · Synkopa 0.9.48"/></div></section><ReadyToCreate/><BeatPlayer/><WorkflowNav/>{traditional.map(x=><Chapter key={x.id} {...x}/>)}<PluginRail/><Chapter id="master" label="07 / Master & export" title="Finish the track" description="Measure the mix, choose a loudness target and export audio or separate stems." src={pic('plugin-master')} alt="Master plugin" guide="mastering.html"/></>}
function useReveal(mode){
 useEffect(()=>{if(matchMedia('(prefers-reduced-motion: reduce)').matches||!('IntersectionObserver' in window))return;
 const observer=new IntersectionObserver(entries=>entries.forEach(e=>{if(e.isIntersecting){e.target.animate([{transform:'translateY(12px)',opacity:.78},{transform:'translateY(0)',opacity:1}],{duration:420,easing:'cubic-bezier(.22,1,.36,1)'});observer.unobserve(e.target)}}),{threshold:.12});
 document.querySelectorAll('.chapter,.feature-demo,.value-strip,.author,.final-cta').forEach(el=>{if(el.getBoundingClientRect().top>innerHeight*.9)observer.observe(el)});
 return()=>observer.disconnect();
 },[mode]);
}
function App(){const [mode,setMode]=useState(()=>new URL(location.href).searchParams.get('mode')==='ai'?'ai':'traditional');useReveal(mode);useEffect(()=>{const stop=e=>{if(e.target instanceof HTMLMediaElement)document.querySelectorAll('audio,video').forEach(x=>{if(x!==e.target)x.pause()})};document.addEventListener('play',stop,true);return()=>document.removeEventListener('play',stop,true)},[]);useEffect(()=>{document.documentElement.dataset.mode=mode;document.documentElement.classList.toggle('dark',mode==='ai')},[mode]);function switchMode(v){if(!v||v===mode)return;const commitMode=()=>flushSync(()=>setMode(v));if(document.startViewTransition&&!matchMedia("(prefers-reduced-motion: reduce)").matches){document.startViewTransition(commitMode)}else{commitMode()}const u=new URL(location.href);if(v==='ai')u.searchParams.set('mode','ai');else u.searchParams.delete('mode');u.hash='';history.replaceState(null,'',u);window.scrollTo(0,0)}return <><header className="top"><div className="page nav full-nav"><a href="#" className="logo" onClick={e=>{e.preventDefault();window.scrollTo({top:0,behavior:"smooth"})}}><img src={url("img/icon.png")} width="28" height="28" alt=""/>synkopa<span>.</span></a><div className="nav-left"><a href={mode==='ai'?'#analysis':'#compose'}>Features</a><a href="#plugins" onClick={e=>{if(mode==='ai'){e.preventDefault();flushSync(()=>setMode('traditional'));const u=new URL(location.href);u.searchParams.delete('mode');u.hash='plugins';history.replaceState(null,'',u);document.getElementById('plugins')?.scrollIntoView({behavior:matchMedia('(prefers-reduced-motion: reduce)').matches?'auto':'smooth'})}}}>Plugins</a></div><ToggleGroup type="single" value={mode} onValueChange={switchMode} className={"mode-toggle "+(mode==="traditional"?"invite-ai":"")} aria-label="Website mode"><ToggleGroupItem value="traditional">Traditional</ToggleGroupItem><ToggleGroupItem value="ai"><span className="ai-mode-dot" aria-hidden="true"/>AI</ToggleGroupItem></ToggleGroup><div className="nav-right"><a href={docs}>Docs</a></div><a className="nav-download" href={download}>Download</a></div></header><main className="page">{mode==='traditional'?<Traditional/>:<AIExperience Media={Media} AB={AB} Link={Link}/>}<section className="final-cta" id="about"><div><p className="label">Free & open source</p><h2>Make something<span>.</span></h2><p className="lead">Windows · macOS · Linux</p></div><Download/></section><footer><div><strong>synkopa.</strong><p>Free and open source · AGPL-3.0</p></div><Link href={repo}>GitHub</Link></footer></main></>}
createRoot(document.getElementById('root')).render(<App/>)


