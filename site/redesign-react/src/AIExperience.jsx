import React,{useEffect,useRef,useState} from 'react'
import {ArrowDownRight,ArrowDown,ArrowUpRight,Pause,Play} from 'lucide-react'
import {Button} from '@/components/ui/button'
import {ToggleGroup,ToggleGroupItem} from '@/components/ui/toggle-group'
import sizes from './sizes.json'
const root=import.meta.env.BASE_URL
const docs='https://miskibin.github.io/synkopa/docs/'
const pic=x=>'docs/images/'+x+'.webp'
const groups=[
 {id:'analysis',name:'Understand',color:'#9fe0c6',items:[
 {id:'tempo-key',name:'Tempo & key',title:'Find the pulse and the key',description:'Analyze an audio clip to find its tempo and musical key. Use those results to fit the recording into your project.',visual:'tempo',images:[pic('audio-analysis-tempo')],guide:'audio-analysis.html'},
 {id:'chords',name:'Chords',title:'Find the harmony',description:'Identify chord changes in a recording and send a selected progression to the Piano Roll.',visual:'chords',images:[pic('audio-analysis-sections')],guide:'audio-analysis.html#chords'},
 {id:'structure',name:'Song structure',title:'See the shape of the song',description:'Identify recurring sections and inspect their chord progressions.',visual:'structure',images:[pic('audio-analysis-sections')],guide:'audio-analysis.html'}]},
 {id:'extract',name:'Find & extract',color:'#a7c8f2',items:[
 {id:'similar-samples',name:'Similar samples',title:'Find sounds by how they sound',description:'Search for related sounds in the sample library rather than relying on filenames.',visual:'similar',guide:'patterns.html'},
 {id:'stems',name:'Stem separation',title:'Separate a recording into parts',description:'Isolate vocals, drums, bass and other instruments from a mixed recording and work with the resulting stems.',visual:'stems',images:[pic('audio-analysis-stems'),pic('audio-analysis-stems-result')],guide:'audio-analysis.html#stems'},
 {id:'audio-midi',name:'Audio to MIDI',title:'Turn a melody into editable notes',description:'Transcribe a monophonic melody into MIDI and continue editing it in the Piano Roll.',visual:'midi',images:[pic('audio-analysis-midi'),pic('audio-analysis-midi-result')],guide:'audio-analysis.html'}]},
 {id:'pitch',name:'Correct',color:'#d6b3f0',items:[
 {id:'pitch-edit',name:'Pitch editing',title:'Keep the performance. Fix the notes',description:'Edit the pitch of individual notes while keeping the original performance.',visual:'pitch',gif:'media/vocal-pitch.gif',poster:'media/vocal-pitch-poster.png',images:[pic('vocal-pitch-before'),pic('vocal-pitch-after')],guide:'vocal-production.html'},
 {id:'reference-tuning',name:'Tune to reference',title:'Tune a take to a guide melody',description:'Use a reference melody to guide the pitch correction while preserving the original timing. Listen to the result.',visual:'reference',images:[pic('vocal-pitch-before'),pic('vocal-pitch-after')],audio:true,guide:'vocal-production.html'}]},
 {id:'mixing',name:'Polish',color:'#b8e3a5',items:[
 {id:'masking',name:'Mix assistant',title:'Find frequencies that compete',description:'Detect masking between mixer inserts and create an editable correction.',visual:'masking',images:[pic('mixer-masking-menu'),pic('mixer-masking-result')],guide:'mix.html#masking'},
 {id:'auto-vocal',name:'Auto Vocal',title:'Build a vocal chain',description:'Start with an editable vocal effects chain rather than setting up every effect manually.',visual:'vocal',guide:'vocal-production.html'},
 {id:'smart-master',name:'Smart Master',title:'Set up the final mix',description:'Analyze the song and configure mastering for a chosen loudness target.',visual:'master',images:[pic('plugin-master')],guide:'mastering.html'}]},
 {id:'loops',name:'Generate',color:'#ffc18e',items:[
 {id:'loop-sketchpad',name:'Loop Sketchpad',title:'Explore a new loop',description:'Generate musical material from a prompt using the project tempo and key. Requires the appropriate local runtime and models.',visual:'loop'}]},
 {id:'variations',name:'Reimagine',color:'#ff9d9f',items:[
 {id:'audio-variations',name:'Audio variations',title:'Explore a different take',description:'Use an audio selection and a prompt to generate a variation. Model and runtime availability apply.',visual:'variation'}]}
]
const reduced=()=>matchMedia('(prefers-reduced-motion: reduce)').matches
function Wave({x=8,y=56,w=220,h=45,seed=1,color='currentColor',opacity=1}){
 return <g opacity={opacity}>{Array.from({length:Math.floor(w/4)},(_,i)=>{let a=Math.max(2,Math.abs(Math.sin(i*1.77+seed)*Math.cos(i*.29+seed)*Math.sin(i*.071+1))*h);return <line key={i} x1={x+i*4} x2={x+i*4} y1={y-a/2} y2={y+a/2} stroke={color} strokeWidth="2.1" strokeLinecap="round"/>})}</g>
}
const Label=({x,y,children,fill='currentColor',size=11})=><text x={x} y={y} fill={fill} fontSize={size} fontFamily="system-ui,sans-serif">{children}</text>
const Arrow=({x=120,y=62})=><path d={'M'+(x-10)+' '+y+'h20m-5 -5 5 5 -5 5'} fill="none" stroke="currentColor" opacity=".8" strokeWidth="1.5"/>
function Illustration({kind,color,mini=false,paused=false}){
 const ref=useRef(null),[visible,setVisible]=useState(false)
 useEffect(()=>{const o=new IntersectionObserver(([e])=>setVisible(e.isIntersecting));o.observe(ref.current);return()=>o.disconnect()},[])
 const scan=<line className="scan-line" x1="10" x2="10" y1="22" y2="100" stroke="#f4f4e7" strokeWidth="1.6" opacity=".7"/>
 const notes=(shift=false)=>[[16,78,33],[56,60,31],[94,69,34],[135,40,33],[174,52,39]].map(([x,y,w],i)=><rect key={i} className={shift?'correct-note':''} style={{'--dy':(i%2?7:-8)+'px','--delay':i*80+'ms'}} x={x} y={y} width={w} height="8" rx="2" fill={color}/>)
 const grid=<g stroke="currentColor" opacity=".13">{[23,43,63,83,103].map(y=><path key={y} d={'M8 '+y+'H232'}/>)}{[8,64,120,176,232].map(x=><path key={x} d={'M'+x+' 16V108'}/>)}</g>
 let content;
 if(kind==='tempo')content=<><Wave y={52} h={50} color={color}/>{scan}<g className="appear"><Label x={10} y={104} size={14}>124 BPM</Label><Label x={144} y={104} size={14}>A minor</Label></g>{[20,70,120,170,220].map(x=><path key={x} d={'M'+x+' 80v8'} stroke={color} opacity=".6"/>)}</>
 else if(kind==='chords'||kind==='structure')content=<><Wave y={29} h={32} color={color}/>{kind==='structure'&&<g><rect x="10" y="52" width="109" height="19" rx="3" fill="#6ba99a" opacity=".3"/><rect x="122" y="52" width="109" height="19" rx="3" fill="#c68585" opacity=".32"/><Label x={17} y={65}>Verse</Label><Label x={130} y={65}>Chorus</Label></g>}{['Am','F','C','G'].map((n,i)=><g key={n} className="appear" style={{'--delay':i*140+'ms'}}><rect x={10+i*56} y={kind==='structure'?78:67} width="52" height="22" rx="3" fill={color} opacity=".19"/><Label x={20+i*56} y={kind==='structure'?93:82}>{n}</Label></g>)}{scan}</>
 else if(kind==='stems')content=<><Wave x={6} y={63} w={76} h={49} color="#c1cbd2"/><Arrow x={96} y={63}/>{[['#9fe0c6','Vox'],['#e9b879','Drums'],['#b7a5e8','Bass'],['#9bc7f0','Other']].map(([c,n],i)=><g key={n} className="split-row" style={{'--delay':i*130+'ms'}}><Label x={112} y={22+i*28} fill={c} size={9}>{n}</Label><Wave x={147} w={86} y={19+i*28} h={20} color={c} seed={i+1}/></g>)}</>
 else if(kind==='midi')content=<><Wave y={27} h={28} color="#9ab4c8"/><path d="M120 43v14m-5-5 5 5 5-5" stroke={color} fill="none"/><g transform="translate(0 53) scale(1 .52)">{grid}<g className="appear">{notes()}</g></g></>
 else if(kind==='similar')content=<><Label x={10} y={15} size={9}>Selected sample</Label><Wave y={34} h={28} color={color}/><path d="M120 52v12m-5-5 5 5 5-5" stroke={color} fill="none"/>{[0,1,2].map((n)=><g className="appear" key={n} style={{'--delay':n*180+'ms'}}><rect x={8+n*76} y="72" width="70" height="40" rx="4" fill={color} opacity=".07"/><Wave x={13+n*76} y={89} w={59} h={22} seed={n+1} color={color}/><Label x={14+n*76} y={108} size={8}>Match {n+1}</Label></g>)}</>
 else if(kind==='pitch'||kind==='reference')content=<>{grid}<path d="M12 86Q30 64 50 80T91 66T130 54T169 39T222 47" fill="none" stroke="#9fa6b6" strokeWidth="2" opacity=".8" strokeDasharray="3 3"/>{notes(true)}<Label x={11} y={115} size={9}>{kind==='reference'?'Reference → take':'Detected pitch → edited notes'}</Label></>
 else if(kind==='masking')content=<>{grid}<path d="M9 96Q50 96 75 54T142 33T232 96" fill="none" stroke="#a9c5ef" strokeWidth="2"/><path d="M9 100Q62 100 104 48T168 44T232 100" fill="none" stroke="#efb17f" strokeWidth="2"/><path className="overlap" d="M92 76Q117 30 145 38T177 70L177 96H92Z" fill="#e2bb8a" opacity=".24"/><path className="appear" d="M9 100Q65 100 92 68T131 79T170 47T232 100" fill="none" stroke={color} strokeWidth="2" strokeDasharray="4 3"/></>
 else if(kind==='vocal')content=<><Wave x={8} w={224} y={24} h={28} color={color}/>{['EQ','Comp','De-ess'].map((n,i)=><g key={n} className="appear" style={{'--delay':i*180+'ms'}}><rect x={8+i*78} y="53" width="67" height="35" rx="4" fill={color} opacity=".16" stroke={color}/><Label x={19+i*78} y={74}>{n}</Label>{i<2&&<path d={'M'+(75+i*78)+' 70h11'} stroke={color}/>}</g>)}<Wave y={106} h={15} color={color}/></>
 else if(kind==='master')content=<><Wave x={8} y={42} w={92} h={39} color="#a6b0bb"/><Arrow x={120} y={42}/><Wave x={140} y={42} w={92} h={55} color={color}/><g opacity=".6" stroke={color}>{[0,1,2].map(i=><path key={i} d={'M'+(65+i*50)+' 79v33'}/>)}</g>{[0,1,2].map(i=><rect key={i} className="fader" style={{'--delay':i*120+'ms'}} x={58+i*50} y={85+i*5} width="14" height="9" rx="2" fill={color}/>)}<Label x={8} y={14} size={9}>Mix</Label><Label x={160} y={14} size={9}>Master</Label></>
 else if(kind==='loop')content=<><rect x="10" y="8" width="220" height="27" rx="4" fill={color} opacity=".12" stroke={color}/><Label x={19} y={25} size={11}>Warm keys · 4 bars</Label><path d="M120 42v14m-5-5 5 5 5-5" fill="none" stroke={color}/><g className="appear"><Wave y={84} h={47} color={color} seed={4}/></g><path className="scan-line" d="M10 60v45" stroke={color} opacity=".6"/></>
 else content=<><Wave y={26} h={32} color="#a4abb8" seed={2}/><path d="M120 47v18m-5-5 5 5 5-5" fill="none" stroke={color}/><g className="appear"><Wave y={91} h={45} color={color} seed={8}/></g></>
 return <svg ref={ref} className={'feature-art '+(visible&&!paused?'is-moving':'')} viewBox="0 0 240 122" role={mini?'presentation':'img'} aria-label={mini?undefined:'Illustration of '+kind} style={{color,'--feature-color':color}}>{content}</svg>
}
function Capture({feature,paused,Media}){
 const [step,setStep]=useState('0'), [loop,setLoop]=useState(true), [inView,setInView]=useState(false), ref=useRef(null)
 useEffect(()=>{const el=ref.current;if(!el)return;const obs=new IntersectionObserver(([e])=>setInView(e.isIntersecting));obs.observe(el);return()=>obs.disconnect()},[])
 useEffect(()=>{if(!feature.images||feature.images.length<2||paused||!loop||!inView||reduced())return;const i=setInterval(()=>setStep(s=>s==='0'?'1':'0'),3200);return()=>clearInterval(i)},[feature.id,paused,loop,inView])
 if(feature.gif&&sizes[feature.poster]&&sizes[feature.gif])return <div className="capture" ref={ref}><div className="capture-label">Recorded Synkopa demo · GIF</div><Media src={feature.poster} animate={paused?undefined:feature.gif} alt={feature.name+' in Synkopa'}/></div>
 if(!feature.images?.length)return null
 const multiple=feature.images.length>1,src=feature.images[Number(step)]||feature.images[0]
 return <div className="capture" ref={ref}><div className="capture-label">{multiple?'Actual application · screenshot sequence':'Actual application · screenshot'}</div><div className={multiple?"sequence-stage":""} style={multiple?{aspectRatio:Math.max(...feature.images.map(p=>sizes[p]?.[0]||1))/Math.max(...feature.images.map(p=>sizes[p]?.[1]||1))}:undefined}><Media key={src} src={src} alt={feature.name+' in Synkopa'} maxWidth={1000}/></div>{multiple&&<div className="capture-controls"><ToggleGroup type="single" value={step} onValueChange={v=>{if(v){setStep(v);setLoop(false)}}} variant="outline" aria-label="Screenshot sequence"><ToggleGroupItem value="0">Before / setup</ToggleGroupItem><ToggleGroupItem value="1">Result</ToggleGroupItem></ToggleGroup><Button variant="ghost" size="icon" aria-label={loop?'Pause screenshot sequence':'Play screenshot sequence'} onClick={()=>setLoop(!loop)}>{loop?<Pause size={15}/>:<Play size={15}/>}</Button></div>}</div>
}
export function AIExperience({Media,AB,Link}){
 const [selected,setSelected]=useState(()=>Object.fromEntries(groups.map(g=>[g.id,g.items[0].id]))),[paused,setPaused]=useState(reduced),[jump,setJump]=useState(null)
 function go(id,scroll=true){const g=groups.find(g=>g.id===id||g.items.some(f=>f.id===id));if(!g)return;const f=g.items.find(f=>f.id===id)||g.items[0];setSelected(prev=>({...prev,[g.id]:f.id}));if(scroll){history.replaceState(null,'','#'+f.id);setJump({id:g.id})}}
 useEffect(()=>{if(jump)document.getElementById(jump.id)?.scrollIntoView({behavior:reduced()?'auto':'smooth',block:'start'})},[jump])
 useEffect(()=>{const read=()=>{const id=location.hash.slice(1);if(id)go(id,true)};read();window.addEventListener('hashchange',read);return()=>window.removeEventListener('hashchange',read)},[])
 const click=(e,id)=>{e.preventDefault();go(id)}
 return <div className={'ai-experience '+(paused?'motion-paused':'')}>
 <section className="ai-hero"><div className="ai-intro"><p className="label">Synkopa / AI & smart tools</p><h1>AI in music production<span>.</span></h1><p className="lead">From helping the musician to replacing parts of the creative process.</p></div>
 <div className="axis-labels"><span>Helps the musician</span><span>Replaces parts of the creative process →</span></div>
 <div className="timeline feature-timeline">{groups.map((g,i)=><div key={g.id} style={{'--feature-color':g.color}} className={'milestone '+(i%2?'below ':'')+(i>3?'generate':'')}><div className="milestone-copy"><a className="group-link" href={'#'+g.items[0].id} onClick={e=>click(e,g.items[0].id)}><strong>{g.name}</strong><ArrowDownRight size={14}/></a><div className="feature-links">{g.items.map(f=><a key={f.id} href={'#'+f.id} onClick={e=>click(e,f.id)}>{f.name}<ArrowDownRight size={11}/></a>)}</div></div><a className="art-link" aria-label={'Explore '+g.name} href={'#'+g.items[0].id} onClick={e=>click(e,g.items[0].id)}><Illustration kind={g.id==='analysis'?'chords':g.id==='extract'?'stems':g.id==='mixing'?'masking':g.id==='loops'?'loop':g.id==='variations'?'variation':'pitch'} mini color={g.color} paused={paused}/></a><i className="stem"/><i className="dot"/></div>)}</div>
 <div className="axis-footer"><Button variant="ghost" size="sm" onClick={()=>setPaused(v=>!v)}>{paused?<Play size={13}/>:<Pause size={13}/>} {paused?'Play illustrations':'Pause illustrations'}</Button><p className="boundary">Creator's line / assistive tools · generative tools</p></div>
 <p className="timeline-hint"><ArrowDown size={14}/> Select any feature to jump to its demo.</p>
 <div className="author"><p className="label">Note from the creator<br/>Personal opinion</p><blockquote>“AI should remove obstacles in making music, not replace the creator.”</blockquote></div></section>
 {groups.map((g,i)=>{const f=g.items.find(f=>f.id===selected[g.id])||g.items[0];return <section className="feature-demo" id={g.id} key={g.id} style={{'--feature-color':g.color}}>
 <div className="feature-demo-head"><div><p className="label">{String(i+1).padStart(2,'0')} / {g.name}</p><h2>{f.title}<span>.</span></h2></div><div><p className="lead">{f.description}</p>{f.guide&&<Link href={docs+f.guide}>Read the guide</Link>}</div></div>
 {g.items.length>1&&<div className="feature-tabs"><ToggleGroup type="single" value={f.id} onValueChange={v=>{if(v){go(v,false);history.replaceState(null,'','#'+v)}}} aria-label={g.name+' features'}>{g.items.map(x=><ToggleGroupItem value={x.id} key={x.id}>{x.name}</ToggleGroupItem>)}</ToggleGroup></div>}
 <div className={'feature-demo-content '+(!f.images?.length&&!f.gif?'concept-only':'')} key={f.id}>
 <div className="explanation"><div className="capture-label">How it works · illustration</div><Illustration kind={f.visual} color={g.color} paused={paused}/>{f.audio&&<AB a="pitch-example-take.mp3" b="pitch-example-tuned.mp3" labels={['Original','Tuned']}/>}</div>
 <Capture feature={f} paused={paused} Media={Media}/>{!f.images?.length&&!f.gif&&<p className="demo-unavailable">Application recording not yet available.</p>}
 </div></section>})}
 <section className="chapter agents"><p className="label">Beyond the spectrum</p><h2>Work with agents<span>.</span></h2><p className="lead">The CLI and MCP let external agents and scripts inspect and edit your project. How much they do is up to you.</p><Link href={docs+'cli.html'}>Explore CLI & MCP</Link></section></div>
}

