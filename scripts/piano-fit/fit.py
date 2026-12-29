"""Modal analysis of the 30 recorded grand-piano keys: strings -> damped modes."""
import numpy as np, soundfile as sf, sys, os, pickle
from multiprocessing import Pool
from scipy.signal import firwin, fftconvolve
SR=48000
NN={'C':0,'D#':3,'F#':6,'A':9}
KEYS=[21+3*i for i in range(30)]
def name(k):
    o=k//12-1; return {0:'C',3:'D#',6:'F#',9:'A'}[k%12]+str(o)
def load(k,v):
    x,sr=sf.read(f'sal/{name(k)}v{v}.flac'); assert sr==SR
    x=x-x[:60].mean(0)*0
    e=np.abs(x).max(1); pk=e.max(); on=np.argmax(e>pk*10**(-30/20))
    return x, on
def peak(X,df,f,w):
    a=max(1,int((f-w)/df)); b=min(len(X)-2,int((f+w)/df)+1)
    if b<=a: return f,0
    i=a+np.argmax(X[a:b]); y0,y1,y2=np.log(X[i-1:i+2]+1e-20); d=0.5*(y0-y2)/(y0-2*y1+y2+1e-20)
    return (i+np.clip(d,-.5,.5))*df, X[i]
def f0B(x,k):
    n=min(len(x),int(SR*(2.0 if k<60 else 1.0))); w=np.hanning(n)[:,None]
    N=1<<19; X=np.abs(np.fft.rfft(x[:n]*w,N,axis=0)).sum(1); df=SR/N
    f0=440*2**((k-69)/12); B={21:3e-4}.get(k, 1e-4*np.exp((k-45)*0.085) if k>45 else 3e-4*np.exp(-(k-21)*0.045))
    ps=[]; 
    nmax=int(min(60,12000/f0))
    fl=np.median(X[int(50/df):int(15000/df)])
    for it in range(3):
        ps=[]
        for n_ in range(1,nmax+1):
            fp=n_*f0*np.sqrt(1+B*n_*n_)
            f,a=peak(X,df,fp,min(f0*.3,fp*0.012+2))
            if a>fl*6: ps.append((n_,f,a))
            if len(ps)>=4 and n_%4==0:
                q=np.array(ps); A=np.c_[q[:,0]**2,q[:,0]**4]; y=q[:,1]**2; W=1/q[:,0]**2
                s,*_=np.linalg.lstsq(A*W[:,None],y*W,rcond=None)
                if s[0]>0 and 0<=s[1]/s[0]<0.05: f0,B=np.sqrt(s[0]),s[1]/s[0]
        if len(ps)<4 and ps: f0=ps[0][1]/np.sqrt(1+B)
    return f0,B
def esprit(ys,J,fs):
    """ys: list of complex sequences (channels) sharing poles."""
    L=min(len(ys[0])//3,80)
    H=np.concatenate([np.lib.stride_tricks.sliding_window_view(y,L) for y in ys])
    R=H.conj().T@H
    w,V=np.linalg.eigh(R); U=V[:,::-1][:,:J].conj()
    Phi=np.linalg.lstsq(U[:-1],U[1:],rcond=None)[0]
    z=np.linalg.eigvals(Phi)
    return z
def demod(x,f,bw,t0,dur):
    """complex envelope around f, bandwidth bw, sampled at ~4 bw"""
    D=max(1,int(SR/(4*bw))); M=int(SR/bw*1.6)|1
    h=firwin(M,bw,fs=SR,window='hann')
    a=int(t0*SR); n=min(len(x)-a,int(dur*SR))
    if n<M+20*D: M=max(9,(n-20*D)|1); 
    if M<9: return None,None,None
    t=np.arange(a,a+n)/SR
    y=[fftconvolve(x[a:a+n,c]*np.exp(-2j*np.pi*f*t),h,'valid')[::D] for c in(0,1)]
    return y,SR/D,(a+(M-1)//2)/SR
def partial_modes(x,f,bw,dur,J,smin):
    y,fs,t1=demod(x,f,bw,0.004,dur)
    if y is None or len(y[0])<24: return []
    # stop at the noise floor
    e=np.abs(y[0])**2+np.abs(y[1])**2; fl=np.median(e[-max(4,len(e)//10):])*4
    last=len(e)-np.argmax(e[::-1]>max(fl,e.max()*1e-7)); last=max(24,last)
    y=[c[:last] for c in y]
    out=[]
    z=esprit(y,J,fs)
    for p in z:
        s=-np.log(abs(p)+1e-12)*fs; w=np.angle(p)*fs/2/np.pi
        if abs(w)<bw and s<bw*6: out.append((f+w,max(s,smin)))
    return out
def ramp(n,ta):
    m=max(1,int(ta*SR)); r=np.ones(n); r[:m]=0.5-0.5*np.cos(np.pi*(np.arange(m)+.5)/m); return r
def basis(modes,n,ta):
    t=np.arange(n)/SR; r=ramp(n,ta).astype(np.float32)
    A=np.empty((n,2*len(modes)),np.float32)
    for i,(f,s) in enumerate(modes):
        e=np.exp(-s*t)*r; ph=2*np.pi*f*t
        A[:,2*i]=e*np.cos(ph); A[:,2*i+1]=-e*np.sin(ph)
    return A
def solve(modes,x,ta,n,lam=1e-4):
    A=basis(modes,n,ta); G=(A.T@A).astype(np.float64); b=A.T@x[:n].astype(np.float32)
    d=np.diag(G).copy(); G[np.diag_indices_from(G)]+=lam*d+1e-9
    c=np.linalg.solve(G,b); return c, x[:n]-A@c
def contact(k): return 1e-3*np.interp(k,[21,60,84,108],[3.0,1.8,1.0,0.5])
def prune(modes,mind):
    modes=sorted(modes); out=[]
    for m in modes:
        if out and abs(m[0]-out[-1][0])<mind and abs(np.log(m[1]/out[-1][1]))<0.25: continue
        out.append(m)
    return out
def fit(k):
    x,on=load(k,14); x=x[on:]
    f0,B=f0B(x,k)
    ta=contact(k); modes=[];tag=[]
    n=1
    dur=np.interp(k,[21,60,84,108],[8.5,7,4,1.2])
    while True:
        f=n*f0*np.sqrt(1+B*n*n)
        if f>15000 or n>110: break
        bw=min(f0*0.42,np.interp(f,[50,1000,5000],[18,28,60])*np.interp(k,[72,84,96,108],[1,1.8,3.5,5]));
        # high partials die sooner: analyse a shorter stretch
        d=dur*np.interp(f,[200,1500,5000,12000],[1,.7,.35,.12])
        ms=partial_modes(x,f,bw,d,3 if f<6000 else 2,0.12)
        for m in ms: modes.append((m[0],m[1],n))
        n+=1
    ml=[(a,b) for a,b,_ in modes]; tg=[c for *_,c in modes]
    N=min(len(x),int(SR*min(dur,1.6)))
    c,r=solve(ml,x,ta,N)
    # prune modes that carry nothing (energy over the fit)
    def en(c,ml): return np.array([(c[2*i]**2+c[2*i+1]**2).sum()/ (2*s)*(1-np.exp(-2*s*1.6)) for i,(f,s) in enumerate(ml)])
    e=en(c,ml); keep=e>e.max()*10**(-8.0); ml=[m for m,q in zip(ml,keep) if q]; tg=[m for m,q in zip(tg,keep) if q]
    # what is left: soundboard, longitudinal and duplex modes
    for rnd in range(4):
        c,r=solve(ml,x,ta,N)
        n2=min(N,int(.35*SR)); X=np.abs(np.fft.rfft(r[:n2]*np.exp(-np.arange(n2)/SR*8)[:,None],1<<17,axis=0)).sum(1)
        df=SR/(1<<17); fr=np.arange(len(X))*df; X[fr<35]=0; X[fr>9000]=0
        for _ in range(16):
            i=int(np.argmax(X)); f=i*df; bw=np.interp(f,[50,500,4000],[18,40,90])
            ms=partial_modes(r,f,bw,0.5,2,1.5)
            for m in ms:
                if m[0]>30: ml.append(m); tg.append(0)
            X[max(0,int((f-bw)/df)):int((f+bw)/df)]=0
    c,r=solve(ml,x,ta,N)
    e=en(c,ml); keep=e>e.max()*10**(-7.5); ml=[m for m,q in zip(ml,keep) if q]; tg=[m for m,q in zip(tg,keep) if q]
    res={}
    for v in(14,9,4):
        xv,onv=load(k,v); xv=xv[onv:]
        # align layers on the strongest correlation with the loud one
        best=(1e9,0)
        n3=int(.25*SR); ref=x[:n3].sum(1); 
        full=load(k,v)[0]; 
        lags=range(-60,61,2)
        cc=[np.dot(ref,full[max(0,onv+l):max(0,onv+l)+n3].sum(1)) if onv+l>=0 else -1e9 for l in lags]
        l=list(lags)[int(np.argmax(cc))]; xv=full[max(0,onv+l):]
        Nv=min(N,len(xv)); c,r=solve(ml,xv,ta,Nv)
        rel=lambda a,b:10*np.log10((r[int(a*SR):int(b*SR)]**2).sum()/(xv[int(a*SR):int(b*SR)]**2).sum()+1e-12)
        # band energies of the residual (noise model): attack noise over time
        bands=[60,150,300,600,1200,2400,4800,9600,19200]; nb=[]
        W=1024
        for t0 in range(0,int(.3*SR)-W,W//2):
            S=np.abs(np.fft.rfft(r[t0:t0+W]*np.hanning(W)[:,None],axis=0))**2; ff=np.arange(len(S))*SR/W
            nb.append([S[(ff>=a)&(ff<b)].sum(0) for a,b in zip(bands,bands[1:])])
        res[v]=dict(c=c,noise=np.array(nb),err=(rel(0,.05),rel(.05,.3),rel(.3,1.2) if Nv>1.2*SR else 0))
    return k,dict(f0=f0,B=B,modes=ml,tag=tg,ta=ta,layers=res)
if __name__=='__main__':
    ks=[int(a) for a in sys.argv[1:]] or KEYS
    os.environ['OPENBLAS_NUM_THREADS']='1'
    with Pool(6) as p:
        out={}
        for k,r in p.imap_unordered(fit,ks):
            out[k]=r
            print(k,name(k),'f0 %.3f (%.1fc) B %.2e'%(r['f0'],1200*np.log2(r['f0']/(440*2**((k-69)/12))),r['B']),'modes',len(r['tag']),'extra',sum(t==0 for t in r['tag']),{v:tuple(round(float(e),1) for e in l['err']) for v,l in r['layers'].items()},flush=True)
    pickle.dump(out,open('fit.pkl','wb'))
