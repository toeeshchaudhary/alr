{
const $=i=>document.getElementById(i), still=matchMedia('(prefers-reduced-motion:reduce)').matches;
const cmds=[['git clone https://github.com/toeeshchaudhary/alr.git','Get the source'],['cd alr && scripts/setup.sh','Fetches Google\'s public Android 16 image (0.8 GB) and builds ALR'],['export PATH="$PWD/alr/target/release:$PATH"','Makes alr a command'],['alr install markor','Any name on F-Droid, or an APK file'],['alr run net.gsantner.markor','Opens the app in a window']];
for(const[c,n]of cmds){const b=document.createElement('button');b.innerHTML='<code></code><span></span><i>Copy</i>';const[k,s,i]=b.children;k.textContent=c;s.textContent=n;b.onclick=async()=>{try{await navigator.clipboard.writeText(c);i.textContent='Copied'}catch{i.textContent='Select it'}setTimeout(()=>i.textContent='Copy',1500)};$('cmd').append(b)}
// the loop above, really counting
const rows=[...$('code').children],out=[...$('vals').querySelectorAll('dd')],list=[3,1,4,1,5,9,2,6,8];let pc=0,i=0,x9=0,x8=0,x19=list.length,seen=false;
const step=()=>{if(!seen||document.hidden)return;if(pc==0&&x19==0){i=x9=x8=0;x19=list.length}
 rows.forEach((r,k)=>r.classList.toggle('on',k==pc));if(pc==0)x9=list[i++];if(pc==1)x8+=x9;if(pc==2)x19--;pc=(pc+1)%4;[x9,x8,x19].forEach((v,k)=>{if(out[k].textContent!=v)out[k].textContent=v})};
if(!still){new IntersectionObserver(e=>seen=e[0].isIntersecting).observe($('arm'));setInterval(step,360)}
}
