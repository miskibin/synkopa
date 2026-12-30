"""How strong each frequency leaves the mouth, per singer, vowel, register and loudness: an/*.npz -> table.bin."""
import sys,os,re,glob,numpy as np
S=os.path.dirname(os.path.abspath(__file__))
mel=lambda f:2595*np.log10(1+np.asarray(f)/700.); imel=lambda m:700*(10**(np.asarray(m)/2595.)-1)
NB=64; FMAX=16000.; M=np.linspace(mel(60),mel(FMAX),NB); FC=imel(M)
REG={'f':[61,66,71,76],'m':[48,53,58,64]}
VOW='aeiou'
# four sopranos, altos, tenors, basses: the singer of VocalSet each voice was measured on
CAST='f5,f9,f7,f1,f3,f7,f2,f9,m9,m4,m7,m3,m8,m2,m5,m11'.split(',')
def load():
    d={}
    for p in glob.glob(os.path.join(S,'an','*.npz')):
        n=os.path.basename(p)[:-4]; m=re.search(r'_([fm]\d+)_.*_([aeiou])$','_'+n.split('__')[-1])
        if not m: continue
        kind='loud' if 'forte' in n and 'long' in n or 'slow_forte' in n or 'vibrato' in n else 'soft' if '_pp_' in n or 'slow_piano' in n else 'messa' if 'messa' in n else 'mid'
        z=np.load(p); d.setdefault((m[1],m[2]),[]).append((kind,z['f0'],z['H'],z['N']))
    return d
def pool(items,kinds,centre,half=4.0):
    F=[];H=[];N=[]
    for k,f0,h,n in items:
        if k not in kinds: continue
        st=69+12*np.log2(f0/440); s=np.abs(st-centre)<=half
        # leave the quiet ends out
        lv=10*np.log10(np.nansum(10**(h/10),1)); s&=lv>np.nanpercentile(lv,95)-14
        F.append(f0[s]);H.append(h[s]);N.append(n[s])
    return (np.concatenate(F),np.concatenate(H),np.concatenate(N)) if F else (np.zeros(0),)*3
def fit(f0,H,lam=0.6,maxf=400):
    """envelope dB at FC, level-free (frame gains removed), points used"""
    if len(f0)<8: return None
    if len(f0)>maxf: q=np.linspace(0,len(f0)-1,maxf).astype(int); f0=f0[q];H=H[q]
    k=np.arange(1,H.shape[1]+1)[None]; f=f0[:,None]*k; ok=np.isfinite(H)&(f<FMAX)&(f>60)
    fr=np.repeat(np.arange(len(f0))[:,None],H.shape[1],1)[ok]; x=(mel(f[ok])-M[0])/(M[1]-M[0]); i=np.clip(x.astype(int),0,NB-2); a=x-i; y=H[ok]
    g=np.nanmax(H,1); D=np.diff(np.eye(NB),2,axis=0)
    e=None
    for it in range(8):
        r=y-g[fr]; w=np.ones(len(y))
        if e is not None:
            rr=r-(e[i]*(1-a)+e[i+1]*a); w=1/(1+(rr/8)**2)
        A=np.zeros((NB,NB)); b=np.zeros(NB)
        np.add.at(A,(i,i),w*(1-a)**2);np.add.at(A,(i+1,i+1),w*a*a);np.add.at(A,(i,i+1),w*a*(1-a));np.add.at(A,(i+1,i),w*a*(1-a))
        np.add.at(b,i,w*(1-a)*r);np.add.at(b,i+1,w*a*r)
        s=len(y)/NB; e=np.linalg.solve(A+lam*s*0.05*D.T@D+1e-6*s*np.eye(NB),b)
        rr=y-(e[i]*(1-a)+e[i+1]*a); g=np.bincount(fr,w*rr,len(f0))/np.maximum(np.bincount(fr,w,len(f0)),1e-9)
    # power, not log, average: what the ear and a band level add up
    rr=y-g[fr]-(e[i]*(1-a)+e[i+1]*a); j=np.clip(np.round(x).astype(int),0,NB-1); pw=np.bincount(j,10**(np.clip(rr,-40,15)/10),NB); cn=np.bincount(j,minlength=NB)
    ex=np.where(cn>8,10*np.log10(pw/np.maximum(cn,1)+1e-6),2.5); ex=np.convolve(np.pad(ex,2,'edge'),np.ones(5)/5,'valid'); e=e+ex
    return e,float(np.std(y-g[fr]-(e[i]*(1-a)+e[i+1]*a))),g
def rowsfor(d,s):
    out=[]
    for v in VOW:
        it=d.get((s,v),[]); env=[]
        for ks in [('soft',),('loud',)]:
            es=[]
            for ce in REG[s[0]]:
                e=None
                for half in (4,6,9,14):
                    f0,H,N=pool(it,ks,ce,half)
                    if len(f0)>=40:
                        e=fit(f0,H)
                        if e: break
                es.append(None if e is None else (e[0],f0.min()))
            env.append(es)
        f0,H,N=pool(it,('mid','loud','soft'),REG[s[0]][1],14)
        # air: noise against the note's level, in bands of 200 Hz
        lv=10*np.log10(np.nansum(10**(H/10),1)); k=np.arange(1,H.shape[1]+1)[None]; f=f0[:,None]*k; ok=np.isfinite(N)&(f<FMAX)
        y=(N-lv[:,None]-10*np.log10(f0[:,None]/200))[ok]; m=np.clip(((mel(f[ok])-M[0])/(M[1]-M[0])).round().astype(int),0,NB-1)
        n=np.array([np.percentile(y[m==b],45) if (m==b).sum()>5 else np.nan for b in range(NB)]); q=np.isfinite(n); n=np.interp(np.arange(NB),np.where(q)[0],n[q])
        n=np.convolve(np.pad(n,2,'edge'),np.ones(5)/5,'valid')
        for es in env:
            have=[e for e in es if e is not None]
            es2=[e if e is not None else min(((abs(i-j),es[j]) for j in range(4) if es[j] is not None),key=lambda q:q[0])[1] if have else None for i,e in enumerate(es)]
            for e in es2:
                if e is None: out.append(None); continue
                c,lo=e; c=c.copy(); b=np.searchsorted(FC,lo*0.95); c[:b]=c[min(b,NB-1)]-np.arange(b,0,-1)*0.8   # nothing was sung below
                out.append(c-c.max())
        out.append(n)
    # soft missing -> loud and vice versa
    for v in range(5):
        for r in range(4):
            a,b=v*9+r,v*9+4+r
            if out[a] is None: out[a]=out[b]
            if out[b] is None: out[b]=out[a]
    return out
if __name__=='__main__':
    d=load(); rows={s:rowsfor(d,s) for s in set(CAST)}
    b=b''.join(bytes(np.clip(np.round(-np.asarray(r)/0.4),0,255).astype(np.uint8)) for s in CAST for r in rows[s])
    assert len(b)==16*5*9*NB; open(sys.argv[1],'wb').write(b)
