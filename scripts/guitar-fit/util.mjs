import fs from 'node:fs'
import {fft} from './fft.mjs'
const {cos,sin,PI,hypot,sqrt,exp,abs,log10}=Math,sr=48000,T=2*PI
export const read=p=>fs.readFileSync(p),txt=p=>read(p).toString(),write=(p,x)=>fs.writeFileSync(p,x),src=p=>'src/guitar/'+p+'.rs',arr=(n,f)=>Array.from({length:n},(_,i)=>f(i)),F=(n,f)=>{let a=new Float64Array(n);if(f)for(let i=0;i<n;i++)a[i]=f(i);return a},peak=a=>a.reduce((p,x,i)=>abs(x)>abs(a[p])?i:p,0),db=x=>Math.round(20*log10(abs(x)+1e-10)),rms=a=>sqrt(a.reduce((s,x)=>s+x*x,0)/a.length)
export function wave(path,ch=0){
let b=read(path+'.wav'),d=b.indexOf('data')+8,w=b.readUInt16LE(34)/8,c=b.readUInt16LE(22)
return F(Math.floor((b.length-d)/(w*c)),i=>w==2?b.readInt16LE(d+(i*c+ch)*w)/32768:b.readFloatLE(d+(i*c+ch)*w))}
export function clip(path,start=0,len=5,rate=24000){
let b=read(path+'.wav'),s=b.readUInt32LE(24),d=b.indexOf('data')+8,w=b.readUInt16LE(34)/8,c=b.readUInt16LE(22),n=Math.round(len*rate),a=new Float32Array(n*2),pk=0,ss=0
for(let i=0;i<2*n;i++){let p=d+(Math.floor((start+Math.floor(i/2)/rate)*s+.0001)*c+i%2)*w;let x=0;for(let j=0;j<Math.round(s/rate);j++,p+=w*c)if(p+w<=b.length)x+=w==2?b.readInt16LE(p)/32768:b.readFloatLE(p);a[i]=x;ss+=x*x;pk=Math.max(pk,Math.abs(x))}
let gain=Math.min(.91/pk,.132/Math.sqrt(ss/(2*n)));let out=Buffer.alloc(n*4+44); read("refs/ref_lag.wav").copy(out,0,0,44);for(let [o,v] of [[4,out.length-8],[24,rate],[28,rate*4],[40,n*4]])out.writeUInt32LE(v,o);for(let i=0;i<2*n;i++)out.writeInt16LE(a[i]*gain*32767,44+2*i);return out}
export const spec=(a,t,d=.16,n=16384)=>{let l=Math.min(Math.floor(d*sr),n),s=Math.round(t*sr),[x,y]=fft(F(n,i=>i<l?(a[s+i]||0)*(1-cos(T*i/l))/l:0));return x.slice(0,n/2).map((u,i)=>hypot(u,y[i]))},peaks=(a,n=10)=>Array.from(a.keys()).filter(i=>a[i]>a[i-1]&&a[i]>a[i+1]).sort((i,j)=>a[j]-a[i]).slice(0,n).map(i=>Math.round(i*sr/2/a.length)+'/'+db(a[i])).join(' '),bands=(a,b=[40,130,200,270,330,430,560,730,960,1300,1800,2500,3500,5000,7500,11000,16000])=>b.slice(1).map((v,i)=>{let p=a.slice(Math.round(b[i]*2*a.length/sr),Math.round(v*2*a.length/sr));return db(rms(p)*sqrt(p.length))}),summ=(a,ts)=>ts.map(t=>t+' '+peaks(spec(a,t),8)).join('\n')
export function avgSpec(a,d=19,n=8192){let power=F(n/2),j=0;for(let t=.2;t<d;t+=n/sr*.5){let s=spec(a,t,n/sr,n);for(let i=0;i<s.length;i++)power[i]+=s[i]**2;j++}return power.map(x=>sqrt(x/j))}
export function comp(...paths){return paths.map(p=>{let l=wave(p),r=wave(p,1),pwr=avgSpec(l),q=avgSpec(r),gain=rms(l);return p+' '+bands(pwr.map((v,i)=>hypot(v,q[i])/gain/1.73)).join(' ')}).join('\n')}

