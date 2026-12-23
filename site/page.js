{
const $=i=>document.getElementById(i), still=matchMedia('(prefers-reduced-motion:reduce)').matches;
const cmds=[['git clone https://github.com/toeeshchaudhary/alr.git','Get the source'],['cd alr && scripts/setup.sh','Fetches Google\'s public Android 16 image (0.8 GB) and builds ALR'],['export PATH="$PWD/alr/target/release:$PATH"','Makes alr a command'],['alr install markor','Any name on F-Droid, or an APK file'],['alr run net.gsantner.markor','Opens the app in a window']];
for(const[c,n]of cmds){const b=document.createElement('button');b.innerHTML='<code></code><span></span><i>Copy</i>';const[k,s,i]=b.children;k.textContent=c;s.textContent=n;b.onclick=async()=>{try{await navigator.clipboard.writeText(c);i.textContent='Copied'}catch{i.textContent='Select it'}setTimeout(()=>i.textContent='Copy',1500)};$('cmd').append(b)}
$('all').onclick=async()=>{let t='Copied';try{await navigator.clipboard.writeText(cmds.map(c=>c[0]).join('\n'))}catch{t='Copying is blocked here'}$('all').textContent=t;setTimeout(()=>$('all').textContent='Copy all five',1500)};
const lim=(v,a=0,b=1)=>Math.min(b,Math.max(a,v)), ease=t=>t<.5?4*t*t*t:1-(2-2*t)**3/2;
/* call draw(time) every frame while el is on screen */
const live=(el,draw)=>{let on=false;const f=t=>{if(on){draw(t);requestAnimationFrame(f)}};new IntersectionObserver(e=>{const was=on;on=e.at(-1).isIntersecting;if(on&&!was)requestAnimationFrame(f)}).observe(el)};
const travel=el=>{const b=el.getBoundingClientRect();return lim(-b.top/(b.height-innerHeight))};
if(!still){
 // the loop: scrolling turns two drums that carry its instructions, and runs them
 const arm=$('arm'),code=$('code'),out=[...$('vals').querySelectorAll('dd')],list=[3,1,4,1,5,9,2,6,8],last=list.length*4-1;
 const drums=document.createElement('div');drums.className='drums';drums.setAttribute('aria-hidden','true');
 const wheels=[0,1].map(side=>{const d=document.createElement('div'),w=document.createElement('div');d.className='drum';d.append(w);drums.append(d);
  const faces=[...Array(8)].map((_,k)=>{const f=document.createElement('div');f.className='face';f.append(code.children[k%4].children[side].cloneNode(true));w.append(f);return f});return{w,faces}});
 code.before(drums);code.hidden=true;arm.classList.add('run');
 const keys=list.map((v,k)=>{const b=document.createElement('button');b.onclick=()=>{list[k]=(list[k]+1)%10;b.textContent=list[k];b.ariaLabel='Change '+list[k];shown=-1};b.textContent=v;b.ariaLabel='Change '+v;$('tape').append(b);return b});
 let R=0,at=0,shown=-1;const size=()=>{const h=wheels[0].faces[0].offsetHeight;R=h/2/Math.tan(Math.PI/8);wheels.forEach(({faces})=>faces.forEach((f,k)=>f.style.transform=`rotateX(${-k*45}deg) translateZ(${R}px)`))};
 size();addEventListener('resize',size);
 const turn=({w,faces},s)=>{const n=Math.floor(s),p=n+ease(lim((s-n-.5)*2));w.style.transform=`translateZ(${-R}px) rotateX(${p*45}deg)`;faces.forEach((f,k)=>{const a=Math.cos((p-k)*Math.PI/4);f.style.setProperty('--d',a>0?((1-a)*1.25).toFixed(3):1);f.style.visibility=a>-.05?'':'hidden'})};
 const run=n=>{if(n==shown)return;shown=n;const i=n>>2,pc=n&3,sum=list.slice(0,i+(pc>0)).reduce((a,b)=>a+b,0);[list[i],list.length-i-(pc>1),sum].forEach((v,k)=>{if(out[k].textContent!=v){out[k].textContent=v;out[k].animate([{transform:'translateY(-.09em)'},{transform:'none'}],{duration:260,easing:'cubic-bezier(.2,1.6,.4,1)'})}});
  keys.forEach((b,k)=>b.className=k<i||k==i&&pc>0?'gone':k==i?'now':'')};
 live(arm,()=>{const goal=lim(travel(arm)*1.05-.02)*last;at+=(goal-at)*.16;if(Math.abs(goal-at)<.002)at=goal;turn(wheels[0],at);turn(wheels[1],Math.max(0,at-.14*(1-lim((at-last+.3)/.3))));run(Math.min(last,Math.floor(at+.25)))});
 // setting up: every command does its part of the phone
 const go=$('go'),kit=$('kit'),rows=[...$('cmd').children],gb=kit.querySelector('.gb'),pin=matchMedia('(min-width:861px) and (min-height:640px)');let s=0,t0=0;
 const mode=()=>go.classList.toggle('run',pin.matches);mode();pin.onchange=mode;
 live(kit,t=>{let goal;if(pin.matches)goal=lim(travel(go)*1.12)*5;else{t0||=t;goal=lim((t-t0-300)/1300,0,5)}
  s+=(goal-s)*(pin.matches?.14:1);if(Math.abs(goal-s)<.001)s=goal;
  rows.forEach((r,k)=>{const p=lim(s-k);r.style.setProperty('--p',p.toFixed(3));r.style.setProperty('--o',k<4?lim(1.6-Math.max(0,s-k-1)*4).toFixed(2):1)});
  'abceg'.split('').forEach((c,k)=>kit.style.setProperty('--'+c,ease(lim(s-k)).toFixed(4)));gb.textContent=(lim(s-1)*.8).toFixed(1)});
}
}
