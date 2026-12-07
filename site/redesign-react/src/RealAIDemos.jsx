import React,{useEffect,useRef,useState} from 'react'
import {Play,Pause,AudioLines} from 'lucide-react'
import {Button} from '@/components/ui/button'
import analysis from './real-ai/analysis.json'
import chords from './real-ai/chords.json'
import midi from './real-ai/midi.json'
import peaks from './real-ai/peaks.json'
const root=import.meta.env.BASE_URL
const names=['C','C♯','D','E♭','E','F','F♯','G','A♭','A','B♭','B']
const parts=[['original','Original mix','#fdb400'],['drums','Drums','#e9b879'],['bass','Bass','#b7a5e8'],['other','Other','#8ad3c5'],['vocals','Vocals','#d98baa']]
export function RealStemDemo({Media}){
 const ref=useRef(null),[selected,setSelected]=useState('original'),[playing,setPlaying]=useState(false),[time,setTime]=useState(0),[duration,setDuration]=useState(12),resume=useRef(null),frame=useRef(0)
 const current=parts.find(p=>p[0]===selected)
 useEffect(()=>()=>{cancelAnimationFrame(frame.current);resume.current=null},[])
 function update(){const a=ref.current;if(!a)return;setTime(a.currentTime);if(!a.paused)frame.current=requestAnimationFrame(update)}
 function choose(id){if(id===selected)return;const a=ref.current;resume.current={time:resume.current?.time??a.currentTime,playing:resume.current?.playing??!a.paused};a.pause();setSelected(id)}
 function toggle(){const a=ref.current;if(a.paused)a.play().catch(()=>{});else a.pause()}
 return <div className="real-stems"><Media src="media/real-ai/stems-native.png" alt="Five actual Synkopa playlist lanes: original mix and four extracted stems" maxWidth={1580}/><div className="real-stem-player"><div className="stem-player-heading"><div><p className="capture-label">Listen to the actual model output</p><h4>Original mix → four extracted stems</h4></div><span className="story-note">12 seconds · HTDemucs</span></div><audio ref={ref} preload="metadata" src={root+'media/real-ai/'+selected+'.mp3'} onLoadedMetadata={()=>{const a=ref.current;if(Number.isFinite(a.duration))setDuration(a.duration);const r=resume.current;resume.current=null;if(r){a.currentTime=Math.min(r.time,Math.max(0,a.duration-.05));if(r.playing)a.play().catch(()=>{})}}} onPlay={()=>{setPlaying(true);cancelAnimationFrame(frame.current);update()}} onPause={()=>{setPlaying(false);cancelAnimationFrame(frame.current)}} onEnded={()=>{setPlaying(false);cancelAnimationFrame(frame.current)}} onTimeUpdate={()=>setTime(ref.current?.currentTime||0)}/>
 <div className="stem-rows">{parts.map(([id,name,color])=><button type="button" className={'stem-row '+(selected===id?'selected':'')} key={id} onClick={()=>choose(id)} aria-pressed={selected===id} style={{'--stem-color':color}}><span>{name}</span><svg viewBox="0 0 384 44" preserveAspectRatio="none" aria-hidden="true">{peaks[id].map((p,i)=><rect key={i} x={i*4} y={22-Math.max(.45,p*20)} width="2.4" height={Math.max(.9,p*40)} rx=".5" fill={color} opacity={selected===id&&i/96<=time/duration?1:.5}/>)}</svg>{selected===id?<AudioLines size={17}/>:<span className="stem-choice"/>}</button>)}</div>
 <div className="stem-transport"><Button size="icon" className="stem-play" aria-label={playing?'Pause stem':'Play stem'} onClick={toggle}>{playing?<Pause size={17}/>:<Play size={17}/>}</Button><span>{current[1]}</span><input aria-label="Seek stem audio" type="range" min="0" max={duration} step=".05" value={Math.min(time,duration)} onChange={e=>{ref.current.currentTime=Number(e.target.value);setTime(Number(e.target.value))}}/><span>{time.toFixed(1)} / {duration.toFixed(1)}s</span></div></div><p className="visual-note">Real extraction by Synkopa 0.9.48 from a 12-second excerpt of the existing demo beat (0:20–0:32). The source is instrumental, so the vocals output is almost silent. No stem has been boosted or substituted.</p></div>
}
export function RealAnalysis(){
 const key=names[analysis.key.root]+' '+(analysis.key.minor?'minor':'major')
 return <div className="real-analysis"><p className="capture-label">Measured with Synkopa · existing demo beat</p><div className="analysis-numbers"><div><strong>{analysis.tempo.bpm}</strong><span>Detected BPM</span></div><div><strong>{key}</strong><span>Estimated key</span></div></div><div className="real-chords"><p className="capture-label">Detected chords · ChordMini</p><div className="real-chord-track">{chords.segments.map((c,i)=><div key={i} style={{flex:c.end-c.start}} title={'Model confidence '+Math.round(c.confidence*100)+'%'}><strong>{c.name}</strong></div>)}</div><p className="story-note">These are model estimates, not ground-truth labels. Section detection is available separately; this short excerpt does not demonstrate song structure.</p></div><audio controls preload="none" src={root+'media/real-ai/original.mp3'}/></div>
}
export function RealMidi(){
 const lo=Math.min(...midi.notes.map(n=>n.p)),hi=Math.max(...midi.notes.map(n=>n.p)),end=Math.max(...midi.notes.map(n=>n.step+n.len))
 return <div className="real-midi"><p className="capture-label">Real note extraction · Synkopa CLI</p><svg viewBox="0 0 420 150" role="img" aria-label={'Detected notes: '+midi.notes.map(n=>names[n.p%12]+(Math.floor(n.p/12)-1)).join(', ')}>{Array.from({length:hi-lo+1},(_,i)=><g key={i}><line x1="38" x2="412" y1={16+i*20} y2={16+i*20} stroke="#ffffff18"/><text x="0" y={26+i*20} fill="#b6b8bf" fontSize="11">{names[(hi-i)%12]+(Math.floor((hi-i)/12)-1)}</text></g>)}{midi.notes.map((n,i)=><rect key={i} x={38+n.step/end*374} y={18+(hi-n.p)*20} width={n.len/end*374-2} height="15" rx="2" fill="#a7c8f2"/>)}</svg><audio controls preload="none" src={root+'docs/audio/pitch-example-take.mp3'}/><p className="visual-note">{midi.count} detected notes, generated from the existing vocal example with Synkopa. Graph drawn from the actual returned MIDI data, not a screenshot of the app.</p></div>
}
