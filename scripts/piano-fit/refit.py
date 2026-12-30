"""Second pass of the modal analysis: every partial's whole life, tail included. The first pass minimised the
error of the waveform, which the loud first half second decides; here each partial's envelope is fitted in
proportion to itself, down to the recording's noise, with up to four damped modes. fit.pkl -> fit2.pkl"""
import os; os.environ['OPENBLAS_NUM_THREADS']='1'
import sys,pickle,time,numpy as np
from scipy.optimize import least_squares
from scipy.signal import firwin,fftconvolve
from multiprocessing import Pool
from fit import load,basis,esprit,SR,name
def dem(x,f,bw,dur):
    D=max(1,int(SR/(5*bw))); M=int(SR/bw*1.6)|1; n=min(len(x),int(dur*SR)); M=min(M,(n//4)|1); h=firwin(M,bw,fs=SR,window='hann'); t=np.arange(n)/SR
    y=np.stack([fftconvolve(x[:n,c]*np.exp(-2j*np.pi*f*t),h,'valid')[::D] for c in(0,1)],1); T=((M-1)//2+np.arange(len(y))*D)/SR; return y,T,h
def gain(p,h): m=(np.arange(len(h))-(len(h)-1)/2)/SR; return (h[None]*np.exp(-np.outer(p,m))).sum(1)
def sm(e,n): n=max(1,min(n,len(e)//4))|1; return np.convolve(np.pad(e,n//2,'edge'),np.ones(n)/n,'valid')
def linear(p,y,T,w,lam=1e-3):
    A=np.exp(np.outer(T,p)); Aw=A*w[:,None]; s=np.sqrt((abs(Aw)**2).sum(0))+1e-12; Q=np.concatenate([Aw/s,np.eye(len(p))*lam*np.sqrt(len(T))*.1]); a=np.linalg.lstsq(Q,np.concatenate([y*w[:,None],np.zeros((len(p),2))]),rcond=None)[0]; return a/s[:,None],A
def one(x,f,bw,dur,J0,tail):
    y,T,h=dem(x,f,bw,dur); 
    if len(T)<14: return None
    e=np.sqrt((abs(y)**2).sum(1)); yn=dem(tail,f+bw*1.5 if f<14000 else f-bw*1.5,bw,1.2)[0]; nf=np.sqrt((abs(yn)**2).sum(1).mean())+1e-9
    s=np.sqrt(sm(e*e,int(.06*len(T)/T[-1])+1)); ok=np.where(s>nf*2.2)[0]
    if len(ok)<14: return None
    b=np.argmax(np.concatenate([s[ok[0]:],[0]])<nf*2.2)+ok[0]; b=max(14,min(b if b>ok[0] else len(T),len(T))); y,T,e,s=y[:b],T[:b],e[:b],s[:b]
    w=1/(s+nf*1.5); w*=np.sqrt(np.minimum(1,.35+T[0]/(T+.02)*2)); fs=1/(T[1]-T[0]) if len(T)>1 else 1; lo=2*np.pi*bw*.9; best=None
    def poles(i,j,n):
        if j-i<12: return []
        z=esprit([y[i:j,0],y[i:j,1]],n,fs); z=z[abs(z)>1e-3]; q=np.log(z)*fs; return [complex(min(-.08,v.real),np.clip(v.imag,-lo,lo)) for v in q]
    third=max(12,b//4); early,late,mid=poles(0,min(b,third*2),2),poles(b//2,b,2),poles(third,b,2)
    for J in range(1,J0+1):
        if b<J*7: break
        starts=[(early+late+mid)[:J],(late[:1]+early+late[1:]+mid)[:J],(mid+early+late)[:J]]
        cand=None
        for st in starts:
            st=list(st)
            while len(st)<J: st.append(complex(-(1+4*len(st)),np.random.uniform(-3,3)))
            q0=np.concatenate([[np.log(-p.real),p.imag] for p in st]); q0[0::2]=np.clip(q0[0::2],np.log(.09),np.log(290))
            def fun(q):
                p=-np.exp(q[0::2])+1j*q[1::2]; a,A=linear(p,y,T,w); r=(A@a-y)*w[:,None]; return np.concatenate([r.real.ravel(),r.imag.ravel()])
            lb=np.tile([np.log(.08),-lo*1.02],J); ub=np.tile([np.log(300),lo*1.02],J)
            try: S=least_squares(fun,np.clip(q0,lb+1e-6,ub-1e-6),bounds=(lb,ub),x_scale=np.tile([.3,2.],J),max_nfev=40)
            except Exception: continue
            if cand is None or S.cost<cand[0]: cand=(S.cost,S.x)
        if cand and (best is None or cand[0]<best[0]*.8): best=(cand[0],cand[1])
    if best is None: return None
    q=best[1]; p=-np.exp(q[0::2])+1j*q[1::2]; r=np.sqrt(2*best[0]/len(T)); return p,h,y,T,w,r
def key(k):
    t0=time.time(); r=pickle.load(open('fit.pkl','rb'))[k]; np.random.seed(k); X={}
    full,on=load(k,14); x=full[on:]; X[14]=x; ref=x[:int(.25*SR)].sum(1)
    for v in(9,4):
        fu,o=load(k,v); lags=range(-60,61,2); cc=[np.dot(ref,fu[o+l:o+l+len(ref)].sum(1)) if o+l>=0 else -1e9 for l in lags]; X[v]=fu[max(0,o+list(lags)[int(np.argmax(cc))]):]
    f0,B=r['f0'],r['B']; M=[];TG=[];FIX=[];C={v:[] for v in X}; err=[]
    for n in range(1,111):
        f=n*f0*np.sqrt(1+B*n*n)
        if f>15000: break
        bw=min(f0*.42,np.interp(f,[50,1000,5000],[18,28,60])*np.interp(k,[72,84,96,108],[1,1.8,3.5,5])); dur=np.interp(k,[21,60,84,108],[11,9,6,2.5])*np.interp(f,[200,1500,5000,12000],[1,.8,.6,.25])
        o=one(x,f,bw,dur,4 if n<=(10 if k<45 else 16) else 3 if k>=45 or n<45 else 2,x[-int(1.3*SR):])
        if o is None: continue
        p,h,y,T,w,e=o; err.append((n,e)); G=gain(p,h); 
        for q in p: M.append((f+q.imag/2/np.pi,-q.real)); TG.append(n); FIX.append(-q.real<9)
        for v in X:
            yv,Tv,hv=dem(X[v],f,bw,dur); m=min(len(yv),len(T)); s=np.sqrt(sm((abs(yv[:m])**2).sum(1),5)); a,_=linear(p,yv[:m],Tv[:m],1/(s+s.max()*1e-3)); a=2*a/G[:,None]; C[v]+=list(a)
    ex=[i for i,t in enumerate(r['tag']) if t==0]; ml=M+[r['modes'][i] for i in ex]; tg=TG+[0]*len(ex); fix=np.array(FIX+[False]*len(ex)); N=min(len(x),int(1.6*SR)); res={}
    for v in X:
        cv=np.zeros((2*len(ml),2)); a=np.array(C[v]); cv[0:2*len(a):2]=a.real; cv[1:2*len(a):2]=a.imag; Nv=min(N,len(X[v])); fast=np.where(~fix)[0]; two=lambda j:np.stack([2*j,2*j+1],1).ravel()
        A=basis(ml,Nv,r['ta']); F=np.where(fix)[0]; R=X[v][:Nv]-A[:,two(F)]@cv[two(F)]; Af=A[:,two(fast)]; Q=(Af.T@Af).astype(float); d=np.diag(Q).copy(); Q[np.diag_indices_from(Q)]+=1e-3*d+1e-9
        # stay near the partial's own fit
        c0=cv[two(fast)]; cv[two(fast)]=c0+np.linalg.solve(Q,Af.T@(R-Af@c0)); rr=X[v][:Nv]-A@cv; nb=[]; W=1024; bands=[60,150,300,600,1200,2400,4800,9600,19200]
        for s0 in range(0,int(.3*SR)-W,W//2):
            S=np.abs(np.fft.rfft(rr[s0:s0+W]*np.hanning(W)[:,None],axis=0))**2; ff=np.arange(len(S))*SR/W; nb.append([S[(ff>=p)&(ff<q)].sum(0) for p,q in zip(bands,bands[1:])])
        rel=lambda p,q:10*np.log10((rr[int(p*SR):int(q*SR)]**2).sum()/(X[v][int(p*SR):int(q*SR)]**2).sum()+1e-12); res[v]=dict(c=cv,noise=np.array(nb),err=(rel(0,.05),rel(.05,.3),rel(.3,1.2)))
    return k,dict(f0=f0,B=B,modes=ml,tag=tg,ta=r['ta'],layers=res),np.median([e for _,e in err]),time.time()-t0
if __name__=='__main__':
    ks=[int(a) for a in sys.argv[2:]] or [21+3*i for i in range(30)]; out={}
    with Pool(8) as p:
        for k,r,e,t in p.imap_unordered(key,ks): out[k]=r; print(k,name(k),'modes',len(r['tag']),'extra',r['tag'].count(0),'rel err %.2f'%e,{v:tuple(round(float(z),1) for z in l['err']) for v,l in r['layers'].items()},'%.0fs'%t,flush=True)
    pickle.dump(out,open(sys.argv[1],'wb'))
