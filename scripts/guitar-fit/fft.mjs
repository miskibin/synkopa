const {PI,cos,sin}=Math; export function fft(x,y=new Float64Array(x.length),inv=false) {
  const N=x.length;
  for(let i=1,j=0;i<N;i++){
    let b=N>>1;for(;j&b;b>>=1)j^=b;j^=b;
    if(i<j){[x[i],x[j]]=[x[j],x[i]];[y[i],y[j]]=[y[j],y[i]]}
  }
  for(let h=1;h<N;h*=2)for(let k=0;k<h;k++){
    const a=(inv?1:-1)*PI*k/h,c=cos(a),s=sin(a);
    for(let i=k;i<N;i+=2*h){
      const j=i+h,r=c*x[j]-s*y[j],t=s*x[j]+c*y[j];
      x[j]=x[i]-r;y[j]=y[i]-t;x[i]+=r;y[i]+=t;
    }
  }
  if(inv)for(let i=0;i<N;i++){x[i]/=N;y[i]/=N}
  return [x,y]
}