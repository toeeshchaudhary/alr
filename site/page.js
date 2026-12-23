{
const $=i=>document.getElementById(i), still=matchMedia('(prefers-reduced-motion:reduce)').matches;
const cmds=[['git clone https://github.com/toeeshchaudhary/alr','Download','The source, from GitHub.'],['cd alr && scripts/setup.sh','Build','Fetches Google\'s public Android 16 image, 0.8 GB, and builds ALR.'],['export PATH="$PWD/alr/target/release:$PATH"','Add to PATH','Now alr works as a command.'],['alr install markor','Install an app','Any name on F-Droid, or an APK file.'],['alr run net.gsantner.markor','Open it','It gets its own window.']];
const rows=cmds.map(([c,word,note])=>{const d=document.createElement('div');d.className='step';d.innerHTML='<button class="word"></button><div class="fold"><div><button class="term"><code></code><i>Copy</i></button><p class="note"></p></div></div>';const q=x=>d.querySelector(x),i=q('i');q('.word').textContent=word;q('code').append(...c.split(/(?<=\/)/).flatMap(t=>[t,document.createElement('wbr')]));q('.note').textContent=note;q('.term').ariaLabel='Copy '+c;
 q('.term').onclick=async()=>{try{await navigator.clipboard.writeText(c);i.textContent='Copied'}catch{i.textContent='Blocked'}setTimeout(()=>i.textContent='Copy',1500)};$('cmd').append(d);return d});
$('all').onclick=async()=>{let t='Copied';try{await navigator.clipboard.writeText(cmds.map(c=>c[0]).join('\n'))}catch{t='Copying is blocked here'}$('all').textContent=t;setTimeout(()=>$('all').textContent='Copy all five commands',1500)};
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
 // setting up: the open word types its command while the phone does what it says
 const go=$('go'),kit=$('kit'),gbs=kit.querySelectorAll('.gb'),count=t=>gbs.forEach(e=>{if(e.textContent!=t)e.textContent=t}),codes=rows.map(r=>r.querySelector('code')),pin=matchMedia('(min-height:600px)');let s=0,open=-1;
 const mode=()=>{go.classList.toggle('run',pin.matches);if(!pin.matches){codes.forEach(c=>c.style.clipPath='');'abceg'.split('').forEach(c=>kit.style.removeProperty('--'+c));count('0.8')}};mode();pin.onchange=mode;
 rows.forEach((r,k)=>r.querySelector('.word').onclick=()=>{if(pin.matches)scrollTo({top:go.getBoundingClientRect().top+scrollY+(go.offsetHeight-innerHeight)*(k+.8)/5,behavior:'smooth'})});
 live(go,()=>{if(!pin.matches)return;const goal=travel(go)*5,come=lim(1-go.getBoundingClientRect().top/innerHeight);s+=(goal-s)*.16;if(Math.abs(goal-s)<.001)s=goal;
  const n=Math.min(4,Math.floor(s));if(n!=open){open=n;rows.forEach((r,k)=>r.classList.toggle('on',k==n))}
  const len=cmds[n][0].length,typed=Math.round(lim(n?(s-n)*3:come*1.6-.6)*len);codes[n].style.clipPath=innerWidth>860?`inset(0 ${100-typed/len*100}% 0 0)`:'';
  kit.style.setProperty('--a',(1-(1-come)**2).toFixed(4));[1,2,3,4].forEach(k=>kit.style.setProperty('--'+'bceg'[k-1],ease(lim((s-k-.15)*1.6)).toFixed(4)));count((lim((s-1.15)*1.6)*.8).toFixed(1))});
}
}
