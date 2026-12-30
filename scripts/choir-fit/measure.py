"""Level of every harmonic, and of the air between them, 50 times a second: vocalset/*.wav -> an/*.npz."""
import sys,os,re,glob,numpy as np,soundfile as sf
import parselmouth
from concurrent.futures import ProcessPoolExecutor
S=os.path.dirname(os.path.abspath(__file__))
KMAX=160;NP=4
def f0track(x,sr,lo=70,hi=1200):
    p=parselmouth.Sound(x.astype(np.float64),sr).to_pitch_ac(time_step=0.005,pitch_floor=lo,pitch_ceiling=hi,octave_cost=0.02,octave_jump_cost=0.6)
    return p.xs(),p.selected_array['frequency']
def analyse(x,sr,t,f,hop=0.02):
    """returns rows (time,f0,H[k] dB,N[k] dB) on voiced frames"""
    good=f>0; out=[]
    n=len(x); 
    # segments of continuous voicing
    i=0
    while i<len(f):
        if not good[i]: i+=1; continue
        j=i
        while j+1<len(f) and good[j+1] and abs(np.log2(f[j+1]/f[j]))<0.06: j+=1
        if j-i>30:
            ts,fs=t[i:j+1],f[i:j+1]
            k=np.ones(3)/3; lf=np.convolve(np.pad(np.log2(fs),1,'edge'),k,'valid'); 
            tt=np.arange(int(ts[0]*sr),int(ts[-1]*sr)); ff=2**np.interp(tt/sr,ts,lf)
            ph=np.concatenate([[0],np.cumsum(ff[:-1]/sr)])
            P=int(2**np.ceil(np.log2(sr/ff.min()))) # samples per period
            P=max(P,64)
            u=np.arange(0,ph[-1],1/P); ti=np.interp(u,ph,tt.astype(float))
            i0=ti.astype(int); fr=ti-i0; ok=(i0>3)&(i0<n-5)
            # 6-point lagrange
            y=np.zeros(len(u)); 
            for a in range(-2,4):
                w=np.ones(len(u))
                for b in range(-2,4):
                    if b!=a: w*=(fr-b)/(a-b)
                y+=w*x[np.clip(i0+a,0,n-1)]
            W=NP*P; w=np.hanning(W+1)[:-1]; st=ts[0]
            while st<ts[-1]:
                q=np.searchsorted(ti,st*sr); 
                if q+W>=len(y): break
                X=np.fft.rfft(y[q:q+W]*w)*4/W   # amplitude of partials
                f0=np.interp(st+0.5*W/P/ff.mean(),ts,fs); K=min(KMAX,P//2-1,int(17000/f0))
                h=np.abs(X[NP*np.arange(1,K+1)]); nn=np.abs(X[NP*np.arange(1,K+1)+NP//2])
                H=np.full(KMAX,np.nan);N=H.copy()
                H[:K]=20*np.log10(h+1e-9); N[:K]=20*np.log10(nn/np.sqrt(1.5)+1e-9) # rms of a noise bin -> per harmonic slot (4 bins)
                out.append((st,f0,H,N)); st+=hop
        i=j+1
    return out
def one(p):
    n=os.path.basename(p)[:-4]; o=os.path.join(S,'an',n+'.npz')
    if os.path.exists(o): return 0
    try:
        x,sr=sf.read(p); x=x.mean(1) if x.ndim>1 else x
        m=re.search(r'(fe)?male',p); hi=1200 if 'female' in p else 700
        t,f=f0track(x,sr,90 if 'female' not in p else 170,hi)
        r=analyse(x,sr,t,f)
        if not r: return 0
        np.savez_compressed(o,t=[a[0] for a in r],f0=[a[1] for a in r],H=np.array([a[2] for a in r],np.float32),N=np.array([a[3] for a in r],np.float32),pt=t,pf=f)
        return 1
    except Exception as e: return str(e)+p
if __name__=='__main__':
    fs=glob.glob(os.path.join(S,'vocalset','*.wav'))
    os.makedirs(os.path.join(S,'an'),exist_ok=True)
    with ProcessPoolExecutor(6) as ex: r=list(ex.map(one,fs,chunksize=8))
    print(len(fs),sum(a for a in r if isinstance(a,int)),[a for a in r if not isinstance(a,int)][:3])
