import pickle,struct,numpy as np,sys
d=pickle.load(open('fit2.pkl','rb')); OUT=sys.argv[1]; MAXM=320
keys=sorted(d); SR=48000
cents=np.array([1200*np.log2(d[k]['f0']/(440*2**((k-69)/12))) for k in keys]); x=(np.array(keys)-64.)/44
w=np.where((np.array(keys)>30)&(np.array(keys)<96),1,.4)
pc=np.polyfit(x,np.clip(cents,-20,40),4,w=w); print('stretch',np.round(np.polyval(pc,x),1)); 
print('poly for 88 keys', [float('%.4f'%c) for c in pc])
def cplx(c): return c[0::2]+1j*c[1::2]      # modes x channels
info={}
for k in keys:
    r=d[k]; m=np.array(r['modes']); tag=np.array(r['tag']); C={v:cplx(r['layers'][v]['c']) for v in(14,9,4)}
    E={v:(np.abs(C[v])**2).sum(1)/(2*np.maximum(m[:,1],2)) for v in C}
    pf=np.array([[t,np.average(m[tag==t,0],weights=E[14][tag==t]+1e-20)] for t in np.unique(tag[tag>0])])
    st=np.array([t>0 or abs(pf[:,1]-f).min()<max(4,.12*r['f0']) for f,t in zip(m[:,0],tag)])
    info[k]=dict(m=m,tag=tag,C=C,E=E,lev={v:10*np.log10(E[v][st].sum()) for v in C})
# even the keyboard out: 75 % of the way to a smooth curve
corr={}
for v in(14,9,4):
    y=np.array([info[k]['lev'][v] for k in keys]); p=np.polyfit(x,y,4); s=np.polyval(p,x)
    print('level',v,np.round(y,1),'dev',np.round(y-s,1)); corr[v]=(s-y)*.75
rs=np.random.RandomState(7)
b=bytearray(b'SPN1'+struct.pack('<H',len(keys)))
for i,k in enumerate(keys):
    q=info[k]; r=d[k]; m,tag,C,E=q['m'],q['tag'],q['C'],q['E']; f0=r['f0']
    g=10**(corr[14][i]/20)
    order=np.argsort(-(E[14]+E[9]*4+E[4]*10)*np.where(tag>0,12*np.maximum(1,3/np.maximum(m[:,1],.3)),1)); keep=np.zeros(len(m),bool); keep[order[:MAXM]]=True
    keep&=(E[14]>E[14].max()*1e-7)
    # layer levels: a partial's modes move together; soundboard modes by band of an octave third
    rel={}
    for v in(9,4):
        R=np.zeros(len(m))
        for t in np.unique(tag[tag>0]):
            j=tag==t; R[j]=10*np.log10((E[v][j].sum()+1e-16)/(E[14][j].sum()+1e-16))
        ns=sorted(set(tag[tag>0])); rr=np.array([R[tag==t][0] for t in ns])
        # median-smooth over neighbouring partials (single dips are phase luck, not the hammer)
        sm=np.array([np.median(rr[max(0,a-1):a+2]) for a in range(len(rr))])
        for t,s in zip(ns,sm): R[tag==t]=s
        ex=np.where(tag==0)[0]
        for a in ex:
            j=ex[np.abs(np.log2(m[ex,0]/m[a,0]))<.33]; R[a]=10*np.log10((E[v][j].sum()+1e-16)/(E[14][j].sum()+1e-16))
        rel[v]=np.clip(R+corr[v][i]-corr[14][i],-60,6)
    # an extra mode sitting on a string partial belongs to that string
    pf=np.array([[t,np.average(m[tag==t,0],weights=E[14][tag==t]+1e-20)] for t in np.unique(tag[tag>0])])
    tg=tag.copy()
    for a in np.where(tag==0)[0]:
        j=np.argmin(abs(pf[:,1]-m[a,0]))
        if abs(pf[j,1]-m[a,0])<max(4,.12*f0) : tg[a]=int(pf[j,0]); 
    idx=[a for a in np.lexsort((m[:,0],np.where(tg==0,999,tg))) if keep[a]]
    # a partial left with one long-ringing mode stands still, which no unison does: its strings
    # differ by about a cent, so that mode becomes two (same start, same energy in the mean)
    split={}
    for t in sorted(set(tg[idx])-{0}):
        j=[a for a in idx if tg[a]==t]; late=min(j,key=lambda a:m[a,1])
        amp=lambda a:np.abs(C[14][a]).max()*np.exp(-m[a,1]*.8)
        if t>1 and k>=33 and m[late,0]<6000 and len(idx)+len(split)<MAXM and max([amp(a) for a in j if a!=late] or [0])<.3*amp(late):
            split[late]=rs.uniform(.5,1.3)*m[late,0]*np.log(2)/1200
    print(k,'split',len(split),'of',len(set(tg[idx])))
    idx=[z for a in idx for z in ([(a,-.42*split[a],.58),(a,.58*split[a],.42)] if a in split else [(a,0,1)])]
    # noise: residual band energies -> level and decay
    W=1024; hop=W//2
    N={v:np.maximum(r['layers'][v]['noise'].mean(2),1e-20) for v in(14,9,4)}   # frames x bands, mean of channels
    b+=struct.pack('<BHff',k,len(idx),f0,r['ta']*1000)
    wn=(np.hanning(W)**2).sum()
    for z in range(8):
        e=N[14][:,z]; t=np.arange(len(e))*hop/SR; top=int(np.argmax(e[:4])); fl=np.median(e[-6:])
        j=np.arange(top,len(e)); j=j[e[j]>max(e[top]*1e-4,fl*2)]
        sl=np.polyfit(t[j],10*np.log10(e[j]),1)[0] if len(j)>3 else -150
        dec=np.clip(-sl/8.686,[22,26,34,45,60,80,95,110][z],160)
        # band energy of the frame -> rms of the band signal; the generator: uniform noise through a unit bandpass
        rms=np.sqrt(e[top]*2/(wn*W)); gen=1
        db=20*np.log10(rms/gen*g+1e-9)-[0,0,0,2,5,8,6,5][z]
        s4=np.clip(10*np.log10(N[4][top,z]/e[top]),-50,0)+corr[4][i]-corr[14][i]; s9=np.clip(10*np.log10(N[9][top,z]/e[top]),-40,0)+corr[9][i]-corr[14][i]
        b+=struct.pack('<4f',db,dec,s4,s9)
    KEY=69+12*np.log2(f0/440)
    for a,df,part in idx:
        # voicing: the recorded instrument's microphones sat in a 110 Hz hump; hall recordings have none
        c=C[14][a]*part*g*10**((-4*np.exp(-(np.log2(m[a,0]/112)/.55)**2)+np.interp(np.log2(m[a,0]),np.log2([90,200,500,900,1400,2200,3200,5000,7000,12000]),[-1.4,-.8,0,1.5,3.2,1.8,.9,1.9,3.5,5.2])+np.interp(KEY,[30,56],[1,0])*np.interp(np.log2(m[a,0]),np.log2([60,130,400,900,2500]),[2.5,2,0,-1.5,-3]))/20)
        b+=struct.pack('<ffB6f',(m[a,0]+df)/f0,m[a,1],min(int(tg[a]),255),c[0].real,c[0].imag,c[1].real,c[1].imag,rel[4][a],rel[9][a])
open(OUT,'wb').write(b); print(len(b),'bytes')
