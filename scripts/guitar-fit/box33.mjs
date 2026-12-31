// Run in this directory: node --input-type=module -e "import {create} from './box33.mjs'; create(0,'g0.bin')"
// Robert Mores, qualified_selected_impulses, March 2021, CC BY 4.0.
// Input: MATLAB v5 compressed double matrix [65,144000,6].
// Output: parallel resonator poles and stereo residues, never samples.
import {inflateSync} from "node:zlib"
import {read,write,F,arr} from "./util.mjs"
import {fft} from "./fft.mjs"
const {PI,sin,cos,hypot,sqrt,min,max,exp,abs}=Math
const mat=inflateSync(read("refs/mores_ir/qualified_selected_impulses.mat").subarray(136))
const sr=48000,N=8192,w=2*PI/sr
function response(g){
  // The hammer maximum is near sample 102. Allow ~25 ms after
  // impact, then half a raised cosine through 30 ms (archive .m).
  function channel(c) {
    return fft(F(N,i=>i>=1540?0:mat.readDoubleLE(96+8*(g+65*(i+144000*c))) *
      (i<1300?1:.5+.5*cos(PI*(i-1300)/240))))
  }
  let [h,k]=channel(0)
  return [3,4,5].map(c=>{
    let [x,y]=channel(c)
    for(let i=0;i<N;i++){
      const hz=min(i,N-i)*sr/N
      const taper=.5+.5*cos(PI*min(1,max(0,(hz-9200)/3300)))
      const den=h[i]**2+k[i]**2+.00012*(h[0]**2+k[0]**2)
      const scale=taper * (hz*hz/(hz*hz+48**2)) / den
      ;[x[i],y[i]]=[(x[i]*h[i]+y[i]*k[i])*scale,(y[i]*h[i]-x[i]*k[i])*scale]
    }
    return [x,y]
  })
}
function mix(m,weights) {
  return [0,1].map(c=>F(N,i=>weights.reduce((sum,a,j)=>sum+m[j][c][i]*a,0)))
}
const left=[.47,.085,.445],right=[.04,.43,.53]
const levels=(ch,f)=>ch.reduce((sum,[x,y])=>{let i=Math.round(f*N/sr);return sum+x[i]**2+y[i]**2},0)/2
function profile(g) {
  const m=response(g),ch=[mix(m,left),mix(m,right)]
  let norm=sqrt(arr(110,i=>levels(ch,100+i*8)).reduce((x,y)=>x+y)/110)
  return {norm,ch}
}
// Least squares in time with a ridge penalty on large cancelling residues.
// Denser poles for air and top, wider and more heavily damped up high.
const freqs=[...arr(32,i=>68+i*18),...arr(64,i=>650+35*i),...arr(64,i=>2900+62*i),...arr(32,i=>6900+i*175)]
const decay=f=>f<640?56:f<2900?96:f<6900?133:320
const D=freqs.length*2
const poles=freqs.map(f=>[f,PI*f/decay(f)])
function gram(){
  // Exact inner product of two exponentially decaying complex rotations
  const l=arr(D,()=>F(D))
  function sum(a,f){
    let r=exp(-a/sr),x=1-r*cos(w*f),y=r*sin(w*f),den=x*x+y*y
    return [x/den,y/den]
  }
  for(const [i,f] of freqs.entries())for(const [j,g] of freqs.entries()){
    let a=decay(f)+decay(g),[p,q]=sum(a,f+g),[u,v]=sum(a,f-g)
    l[2*i][2*j]=(u+p)/2;l[2*i+1][2*j+1]=(u-p)/2
    l[2*i+1][2*j]=-(q+v)/2;l[2*i][2*j+1]=(v-q)/2
  }
  for(let i=0;i<D;i++)for(let j=0;j<=i;j++){
    let t=l[i][j]
    for(let k=0;k<j;k++)t-=l[i][k]*l[j][k]
    l[i][j]=i==j?sqrt(t+.08):t/l[j][j]
  }
  return l
}
const L=gram()
function solve([x,y],norm) {
  let signal=fft(x,y,true)[0],b=F(D)
  for(const [i,f] of freqs.entries()){
    let r=exp(-decay(f)/sr),c=r*cos(w*f),s=r*sin(w*f),a=1,d=0
    for(let j=0;j<1750;j++){
      b[i*2]+=signal[j]*a/norm;b[i*2+1]-=signal[j]*d/norm
      let u=a*c-d*s;d=a*s+d*c;a=u
    }
  }
  for(let i=0;i<D;i++){
    for(let j=0;j<i;j++)b[i]-=L[i][j]*b[j]
    b[i]/=L[i][i]
  }
  for(let i=D-1;i>=0;i--){
    for(let j=i+1;j<D;j++)b[i]-=L[j][i]*b[j]
    b[i]/=L[i][i]
  }
  return b
}
export function fit(g,path,eq=()=>1){
  let {norm,ch}=profile(g)
  // Compress narrow peaks before fitting to limit wolf notes.
  const gains=F(N,i=>{
    const f=min(i,N-i)*sr/N
    const a=levels(ch,f)/(norm*norm)
    return eq(f) / (.15+a)**.305
  })
  let [l,r]=ch.map(([x,y])=>{
    for(let i=0;i<N;i++){let gain=gains[i];x[i]*=gain;y[i]*=gain}
    return solve([x,y],norm)
  })
  let table=poles.flatMap(([f,q],i)=>[f,q,l[i*2],l[i*2+1],r[i*2],r[i*2+1]])
  write(path,Buffer.from(Float32Array.from(table).buffer))
}


function qualities(g){
 const {norm,ch}=profile(g)
 const tone=(f)=>10*Math.log10(levels(ch,f)/norm**2)
 const bands=[320,640,1050,1580,2100,2800,3800,5400,8500]
 const shape=bands.slice(1).map((b,j)=>{
 const values=arr(40,i=>tone(bands[j]+(b-bands[j])*i/40)).sort((a,b)=>a-b)
 return [values[20],values[36]-values[4]]
 })
 return {g,y:shape.map(x=>Math.round(x[0])),spread:shape.map(x=>Math.round(x[1])),quality:shape.slice(2,7).reduce((a,[x,y])=>a+x-.83*y,0)-abs(shape[0][0])}
}
export const boxes=()=>arr(65,qualities).sort((a,b)=>b.quality-a.quality)

export function create(g,dest) {
  fit(g,dest,f=>.73+.40/(1+(f/282)**4)+1.4/(1+(1250/f)**6)+1.52/(1+(2180/f)**6)+1.37/(1+(3150/f)**6))
}
