// The scroll film: apps burst from an empty phone, become a wall, one fills the screen, and lands on the stack.
import * as T from './three.min.js';
const $ = i => document.getElementById(i), still = matchMedia('(prefers-reduced-motion:reduce)').matches;
const names = {mindustry:'Mindustry',osmand:'OsmAnd',anki:'AnkiDroid',pixeldungeon:'Shattered Pixel Dungeon',wikipedia:'Wikipedia',pomodoro:'Tomato',davx5:'DAVx⁵',zzz:'Zenless Zone Zero',librera:'Librera',dots:'Baby Dots',habits:'Loop Habit Tracker',nextcloud:'Nextcloud',luanti:'Luanti',thunderbird:'Thunderbird',keepass:'KeePassDX',adaway:'AdAway',termux:'Termux',feeder:'Feeder',clock:'Fossify Clock',appleflinger:'Apple Flinger',k9:'K-9 Mail',vlc:'VLC',duckduckgo:'DuckDuckGo',tusky:'Tusky',muzei:'Muzei',unciv:'Unciv',calendar:'Fossify Calendar',koreader:'KOReader',tasks:'Tasks.org',antennapod:'AntennaPod'};
const WIDE = {zzz:1,luanti:1,appleflinger:1,unciv:1};
const HOT = 0xff4b1f, INK = 0x120a08, CW = .98, CH = 2.18, GAP = .22;
const clamp = (x,a=0,b=1) => Math.min(b,Math.max(a,x)), ease = x => (x=clamp(x),x*x*(3-2*x)), mix = (a,b,t) => a+(b-a)*t;
const out = x => 1-Math.pow(1-clamp(x),3);

const cv = $('gl'), R = new T.WebGLRenderer({canvas:cv,antialias:true,alpha:true,powerPreference:'high-performance'});
R.shadowMap.enabled = true; R.shadowMap.type = T.PCFShadowMap;
const S = new T.Scene(), C = new T.PerspectiveCamera(35,1,.1,120); C.position.z = 12;
const aniso = R.capabilities.getMaxAnisotropy();

// light: three white panels in a dark room, for the gloss
{ const room = new T.Scene(), panel = (x,y,z,w,h,b) => { const m = new T.Mesh(new T.PlaneGeometry(w,h),new T.MeshBasicMaterial({color:new T.Color(b,b,b),side:T.DoubleSide})); m.position.set(x,y,z); m.lookAt(0,0,0); room.add(m) };
  room.add(new T.Mesh(new T.BoxGeometry(30,30,30),new T.MeshBasicMaterial({color:0x4a3a35,side:T.BackSide})));
  panel(0,12,2,14,5,7); panel(-12,4,4,3,12,5); panel(10,3,-9,8,3,3);
  S.environment = new T.PMREMGenerator(R).fromScene(room,.03).texture; S.environmentIntensity = .55; }
const sun = new T.DirectionalLight(0xffffff,2.3); sun.position.set(-4,10,7); sun.castShadow = true;
sun.shadow.mapSize.set(2048,2048); sun.shadow.radius = 5; sun.shadow.bias = -.0006; sun.shadow.normalBias = .02;
Object.assign(sun.shadow.camera,{left:-8,right:8,top:8,bottom:-8,near:1,far:32}); S.add(sun,sun.target,new T.HemisphereLight(0xffffff,0xff7a55,1.1));

const round = (w,h,r) => { const s = new T.Shape(), x = w/2, y = h/2; s.moveTo(-x+r,-y); s.lineTo(x-r,-y); s.absarc(x-r,-y+r,r,-Math.PI/2,0); s.lineTo(x,y-r); s.absarc(x-r,y-r,r,0,Math.PI/2); s.lineTo(-x+r,y); s.absarc(-x+r,y-r,r,Math.PI/2,Math.PI); s.lineTo(-x,-y+r); s.absarc(-x+r,-y+r,r,Math.PI,Math.PI*1.5); return s };
const face = (w,h,r) => { const g = new T.ShapeGeometry(round(w,h,r),12), p = g.attributes.position, u = g.attributes.uv; for (let i=0;i<p.count;i++) u.setXY(i,p.getX(i)/w+.5,p.getY(i)/h+.5); return g };
const std = (color,roughness=.5,metalness=0) => new T.MeshStandardMaterial({color,roughness,metalness});
const both = m => (m.castShadow = m.receiveShadow = true, m);

// ---- the phone, gutted. It lies on the ground (y up); every part is painted the colour of the page.
const set = new T.Group(), phone = new T.Group(); S.add(set); set.add(phone);
{ const shell = round(2.7,5.5,.46); shell.holes.push(round(2.42,5.22,.34));
  const lie = m => (m.rotation.x = -Math.PI/2, m), black = std(0x15100f,.28,.35), paint = std(HOT,.5), dark = std(0xc92f0c,.6), deep = std(0x8a1d04,.7);
  const P = (g,m,x,y,z) => { const o = both(new T.Mesh(g,m)); o.position.set(x,y,z); phone.add(o); return o };
  phone.add(lie(both(new T.Mesh(new T.ExtrudeGeometry(shell,{depth:.42,bevelEnabled:true,bevelSize:.06,bevelThickness:.06,bevelSegments:6,curveSegments:28}),black))));
  phone.add(lie(both(new T.Mesh(new T.ExtrudeGeometry(round(2.5,5.3,.36),{depth:.05,bevelEnabled:false}),deep))));
  const slab = (w,h,d,r,m,x,z) => { const o = lie(both(new T.Mesh(new T.ExtrudeGeometry(round(w,h,r),{depth:d,bevelEnabled:true,bevelSize:.015,bevelThickness:.015,bevelSegments:2}),m))); o.position.set(x,.06,z); phone.add(o); return o };
  slab(1.42,2.5,.16,.08,paint,-.4,.35);                              // battery
  slab(.68,3.9,.07,.05,dark,.78,-.25); slab(1.42,1.15,.07,.05,dark,-.4,-1.75);  // boards
  slab(2.1,.55,.14,.06,paint,0,2.2);                                  // speaker
  for (const [r,y] of [[.5,.25],[.4,.25],[.3,.25]]) { const t = P(new T.TorusGeometry(r,.026,10,60),dark,-.4,y,.35); t.rotation.x = Math.PI/2 }
  for (const [x,z,r] of [[-.75,-2,.25],[-.1,-2,.25],[-.75,-1.48,.17]]) { P(new T.CylinderGeometry(r,r,.2,40),paint,x,.2,z); P(new T.CylinderGeometry(r*.6,r*.6,.03,40),deep,x,.31,z) }
  for (const [x,z,w,h] of [[.78,-1.7,.42,.42],[.7,-1.05,.3,.3],[.86,-.5,.36,.5],[.72,.15,.26,.3],[.92,.7,.24,.3],[-.05,-1.5,.3,.22]]) P(new T.BoxGeometry(w,.1,h),paint,x,.18,z);
  for (let i=0;i<9;i++) P(new T.BoxGeometry(.05,.05,.09),paint,.56+(i%3)*.12,.16,1.1+(i/3|0)*.17);
  for (let i=0;i<12;i++) P(new T.CylinderGeometry(.035,.035,.03,14),deep,-.7+i*.127,.22,2.2);
  for (const [x,z] of [[-1.08,-2.42],[1.08,-2.42],[-1.08,2.5],[1.08,2.5],[-1.12,1.75],[1.08,1.75]]) P(new T.CylinderGeometry(.06,.06,.08,20),black,x,.12,z);
  for (const [z,l] of [[-1.1,.45],[-.2,.8]]) P(new T.BoxGeometry(.08,.13,l),black,1.43,.22,z);
  const ground = lie(new T.Mesh(new T.PlaneGeometry(60,60),new T.ShadowMaterial({color:0x5c1000,opacity:.5}))); ground.position.y = -.07; ground.receiveShadow = true; set.add(ground); set.userData.ground = ground; }

// ---- the apps
const narrow0 = innerWidth < 861, dir = narrow0 ? 'img/' : 'img/l/';
const load = async n => { const t = await new T.TextureLoader().loadAsync(dir+n+'.webp'); t.colorSpace = T.SRGBColorSpace; t.minFilter = T.LinearMipmapLinearFilter; t.anisotropy = aniso; return t };
const keys = Object.keys(names), tex = await Promise.all(keys.map(load));
const side = std(0x1b1210,.35,.3), N = keys.length;
const geo = [0,1].map(w => { const a = w?CH:CW, b = w?CW:CH, r = .085; return [new T.ExtrudeGeometry(round(a,b,r),{depth:.045,bevelEnabled:true,bevelSize:.012,bevelThickness:.012,bevelSegments:3,curveSegments:10}),face(a,b,r)] });
// wall places: two rows of fifteen columns; two wide apps stacked are exactly as big as two tall ones side by side
const slot = {}; { const tall = keys.filter(k => !WIDE[k]), free = []; for (let c=0;c<15;c++) for (let r=0;r<2;r++) if (!(r==0&&(c==5||c==6)) && !(r==1&&(c==10||c==11))) free.push([c,r]);
  tall.forEach((k,i) => slot[k] = [free[i][0],free[i][1]?-1:1,0]); slot.zzz=[5.5,1,1]; slot.luanti=[5.5,1,-1]; slot.appleflinger=[10.5,-1,1]; slot.unciv=[10.5,-1,-1]; }
const cards = keys.map((k,i) => { const w = WIDE[k]?1:0, g = new T.Group(), f = new T.Mesh(geo[w][1],new T.MeshBasicMaterial({map:tex[i]})); f.position.z = .059;
  g.add(both(new T.Mesh(geo[w][0],side)),f); g.userData = {k,i,w,face:f,a:i*2.39996,hov:0,sel:0,slot:slot[k],r1:Math.sin(i*12.9)*.5,r2:Math.sin(i*78.2)*.5}; S.add(g); return g });
const zzz = cards[keys.indexOf('zzz')];

// ---- the stack
const SW = 4.9, SH = SW*CW/CH, stack = new T.Group(), slabs = []; S.add(stack);
const paintSlab = fn => { const c = document.createElement('canvas'); c.width = 1780; c.height = 800; const g = c.getContext('2d'); fn(g); const t = new T.CanvasTexture(c); t.colorSpace = T.SRGBColorSpace; t.anisotropy = aniso; return t };
await Promise.all(['800 60px Archivo','600 40px "JetBrains Mono"'].map(f => document.fonts.load(f).catch(()=>{})));
const box = (g,x,y,w,h,r,f,s,l=7) => { g.beginPath(); g.roundRect(x,y,w,h,r); if (f) { g.fillStyle = f; g.fill() } if (s) { g.strokeStyle = s; g.lineWidth = l; g.stroke() } };
const say = (g,t,x,y,z,f='#120a08',w=800,fam='Archivo',al='left') => { g.font = `${w} ${z}px ${fam=='Archivo'?'Archivo':'"JetBrains Mono"'}`; g.fillStyle = f; g.textAlign = al; g.fillText(t,x,y) };
const art = [ g => { g.fillStyle = '#120a08'; g.fillRect(0,0,1780,800) },
 g => { g.fillStyle = '#fff'; g.fillRect(0,0,1780,800); const I = '#120a08', H = '#ff4b1f';           // Android: the widgets
  box(g,60,60,760,120,60,null,I); say(g,'Search settings',120,140,54,I,600); ['Wi-Fi','Dark theme','Auto-rotate'].forEach((t,i) => { say(g,t,70,300+i*120,60); box(g,650,246+i*120,170,76,38,i==1?'#d9cdc8':H); g.beginPath(); g.arc(i==1?690:780,284+i*120,27,0,7); g.fillStyle = i==1?I:'#fff'; g.fill() });
  box(g,60,620,360,120,60,I); say(g,'Install',240,700,54,'#fff',750,'Archivo','center'); box(g,460,620,360,120,60,null,I); say(g,'Cancel',640,700,54,I,750,'Archivo','center');
  box(g,900,60,820,680,44,I); ['qwertyuiop','asdfghjkl','zxcvbnm'].forEach((r,j) => [...r].forEach((c,i) => { const x = 930+j*38+i*77; box(g,x,130+j*150,66,120,14,'#fff'); say(g,c,x+33,210+j*150,52,I,650,'Archivo','center') })); box(g,1130,585,370,100,50,H) },
 g => { g.fillStyle = '#fff'; g.fillRect(0,0,1780,800);                                                 // runtime: the loop as machine code, and its libraries
  const h = 'a9bf7bfd 910003fd b8404409 0b090108 f1000673 54ffffa1 a8c17bfd d65f03c0 f9400008 b4000068 d61f0100 d503201f aa0003f3 94000412'.split(' ');
  for (let r=0;r<9;r++) for (let c=0;c<5;c++) say(g,h[(r*5+c*3)%h.length],56+c*226,102+r*84,43,(r*5+c)%11==4?'#ff4b1f':'#120a08',600,'m');
  ['libart.so','libc.so','libm.so','libdl.so'].forEach((t,i) => { box(g,1230,56+i*176,490,150,20,i?'#120a08':'#ff4b1f'); say(g,t,1270,152+i*176,60,i?'#fff':'#120a08',600,'m') }) },
 g => { g.fillStyle = '#ff4b1f'; g.fillRect(0,0,1780,800); ['window','GPU','sound','touch','keyboard','gamepad','network','files'].forEach((t,i) => { const x = 60+(i%4)*424, y = 56+(i/4|0)*356;  // ALR: one chip for each thing a phone would answer
  g.fillStyle = '#120a08'; for (let k=0;k<7;k++) { g.fillRect(x+38+k*46,y-22,20,376) } box(g,x,y,388,332,22,'#120a08'); g.beginPath(); g.arc(x+46,y+46,14,0,7); g.fillStyle='#ff4b1f'; g.fill(); say(g,t,x+34,y+292,66,'#fff') }) },
 g => { g.fillStyle = '#1d1412'; g.fillRect(0,0,1780,800); g.lineWidth = 12; for (let i=0;i<13;i++) { g.strokeStyle = i%4==1?'#ff4b1f':'#5b4740'; const y = 40+i*60; g.beginPath(); g.moveTo(0,y); g.lineTo(300+i*22,y); g.lineTo(620,400+(i-6)*26); g.lineTo(700,400+(i-6)*26); g.stroke(); g.beginPath(); g.moveTo(1780,y); g.lineTo(1500-i*18,y); g.lineTo(1200,400+(i-6)*26); g.lineTo(1080,400+(i-6)*26); g.stroke() }
  box(g,660,170,460,460,30,'#120a08','#fff',10); say(g,'Linux',890,395,120,'#fff',850,'Archivo','center'); say(g,'kernel',890,490,70,'#ff4b1f',750,'Archivo','center') } ];
art.forEach((fn,i) => { const g = new T.Group(), m = new T.MeshStandardMaterial({map:paintSlab(fn),roughness:.55}), edge = std([INK,0xf1e8e4,0xf1e8e4,0xd8360f,0x1d1412][i],.4);
  g.add(both(new T.Mesh(new T.ExtrudeGeometry(round(SW,SH,.2),{depth:.17,bevelEnabled:true,bevelSize:.02,bevelThickness:.02,bevelSegments:3,curveSegments:16}),edge)));
  const f = new T.Mesh(face(SW,SH,.2),m); f.position.z = .192; f.receiveShadow = true; g.add(f); g.rotation.x = -Math.PI/2; const h = new T.Group(); h.add(g); h.userData = {on:0}; stack.add(h); slabs.push(h) });

// ---- the timeline
let W = 1, H = 1, narrow = false, at = {}, sy = scrollY, clock = 0, mx = 0, my = 0, px = 0, py = 0, sel = null, hov = null, live = true, held = 0;
const size = () => { W = innerWidth; H = cv.clientHeight; narrow = W < 861; R.setPixelRatio(Math.min(devicePixelRatio,narrow?2:1.75)); R.setSize(W,H,false); C.aspect = W/H; C.updateProjectionMatrix();
  for (const n of ['wall','game','how','arm']) { const b = $(n).getBoundingClientRect(); at[n] = b.top+scrollY } at.steps = [...document.querySelectorAll('#how li')].map(e => { const b = e.getBoundingClientRect(); return b.top+scrollY+b.height/2 }) };
const span = d => 2*d*Math.tan(17.5*Math.PI/180), v = new T.Vector3(), q = new T.Quaternion(), e = new T.Euler(), v2 = new T.Vector3(), q2 = new T.Quaternion(), flat = new T.Quaternion().setFromEuler(new T.Euler(-Math.PI/2,0,0)), hot = new T.Color(HOT), ink = new T.Color(INK), bg = new T.Color(), id = new T.Quaternion();
const words = [document.querySelector('#wall .pin'),document.querySelector('#game .pin'),document.querySelector('#how h2')];
const film = document.querySelector('.film');

const draw = dt => {
  const L = {toWall:(sy-H*.12)/(at.wall-H*.12), wall:(sy-at.wall)/(at.game-at.wall-H), toGame:(sy-(at.game-H*1.05))/(H*.95), toStack:(sy-(at.how-H))/(H*.95)};
  if (still) for (const k in L) L[k] = L[k] < .55 ? 0 : 1;
  const tw = clamp(L.toWall), tg = ease(L.toGame), ts = ease(L.toStack);
  bg.copy(hot).lerp(ink,ease(tw*1.7-.35)).lerp(hot,ease(ts*1.6-.5)); film.style.backgroundColor = '#'+bg.getHexString();
  px += (mx-px)*(1-Math.exp(-dt*5)); py += (my-py)*(1-Math.exp(-dt*5));

  // phone: sinks out of the picture while its apps leave
  const gone = ease(tw*1.35); set.visible = gone < 1;
  set.position.set(narrow?0:Math.min(3.1,C.aspect*1.9),(narrow?-3.05:-2.8)-gone*7,-.6); set.scale.setScalar(narrow?.62:.9); set.rotation.set(.46+py*.05,px*.1,0); phone.rotation.y = -.62+gone*.9; set.userData.ground.material.opacity = .5*(1-gone); set.updateMatrixWorld();
  sun.position.set(set.position.x-4,8,6); sun.target.position.set(narrow?0:1.8,-1,0);

  // stack: rises to meet the game, then opens
  let on = 0; const mid = sy+H*.5; at.steps.forEach((y,i) => { if (mid > y-H*.36) on = i });
  const open = still?1:ease((sy-(at.how-H*.25))/(H*.7)); stack.visible = ts > 0;
  stack.position.set(narrow?0:Math.min(2.5,C.aspect*1.5),(narrow?1.35:-.15)-(1-ts)*6,narrow?-1:0); stack.scale.setScalar(narrow?.57:.97); stack.rotation.set(.6+py*.06,-.62+px*.12+(still?0:(sy-at.how)/H*.07),0);
  slabs.forEach((h,i) => { h.userData.on += ((i==on&&open>.5?1:0)-h.userData.on)*(1-Math.exp(-dt*7)); const o = h.userData.on; h.position.set(o*.55,(2-i)*mix(.24,1.34,open),o*.55); h.children[0].children[1].material.color.setScalar(mix(.8+.2*(1-open),1,o)) });
  stack.updateMatrixWorld();
  document.querySelectorAll('#how li').forEach((l,i) => l.classList.toggle('on',i==on));
  held += ((sel?1:0)-held)*(1-Math.exp(-dt*9)); words[0].style.opacity = (1-ease(tg*2.4))*(1-held); words[1].style.opacity = ease(tg*2.5-1.5)*(1-ease(ts*2.6)); words[2].style.opacity = ease(ts*2.4-1.4);

  const rd = 11, zc = (narrow?1.5:.5)+rd, pan = mix(narrow?11.5:10.2,5.5,ease(clamp(L.wall)));
  for (const m of cards) { const d = m.userData;
    // burst
    const born = still?1:out(clock*.55-d.i*.006), k = ((d.i/N+clock*.02)%1)*born, r = .1+Math.pow(k,1.05)*(narrow?2.7:3.3), a = d.a+k*1.9;
    v.set(Math.cos(a)*r,.15+Math.pow(k,.8)*6.1,Math.sin(a)*r*.7+k*1.1).applyMatrix4(set.matrixWorld); v.y += gone*7*set.scale.x;
    const up = ease(k*2.6); e.set(mix(-1.1,-.06,up)+d.r1*.25,mix(-.6,Math.cos(a)*.3,up),mix(.5,d.r2*.38,up)); q.setFromEuler(e);
    let s = mix(.2,1.02,ease(k*2.2))*ease(k*22)*ease((1-k)*8)*(narrow?.62:1);
    if (!narrow) { const min = .3+(d.w?CH:CW)*.62*s, x = v.x-min; v.x = min+(x+Math.sqrt(x*x+.12))/2 }   // stay off the headline
    // wall
    const t = ease(tw*1.55-.12-(d.i*11%N)/N*.42); let dim = 1;
    if (t > 0) { const [c,row,half] = d.slot, th = (c-pan)*(CW+GAP)/rd; v2.set(Math.sin(th)*rd,(narrow?1.15:1)+row*(CH+GAP)/2+half*(CW+GAP)/2,zc-Math.cos(th)*rd-tg*(m===zzz?0:5)); q2.setFromEuler(e.set(0,-th,0));
      v.lerp(v2,t); v.z += Math.sin(t*Math.PI)*2.2; q.slerp(q2,t); s = mix(s,1,t); dim = m===zzz?1:1-tg }
    // the game fills the screen, then lands on the stack
    if (m === zzz && tg > 0) { const dist = 7, h = span(dist), cover = Math.max(h*C.aspect/CH,h/CW)*1.13; v.lerp(v2.set(narrow?-h*.52*0:0,0,12-dist),tg); q.slerp(id,tg); s = mix(s,cover,tg);
      if (ts > 0) { slabs[0].updateMatrixWorld(); v2.set(0,.2,0).applyMatrix4(slabs[0].matrixWorld); stack.getWorldQuaternion(q2).multiply(flat); v.lerp(v2,ts); q.slerp(q2,ts); s = mix(s,SW/CH*.955*stack.scale.x,ts) } }
    // hovered and chosen
    const h = 1-Math.exp(-dt*9); d.hov += ((m===hov&&!sel?1:0)-d.hov)*h; d.sel += ((m===sel?1:0)-d.sel)*h;
    if (d.hov > .002) { v.lerp(v2.copy(C.position),d.hov*.1); s *= 1+d.hov*.06 }
    if (d.sel > .002) { const dist = 5.4, fit = Math.min(span(dist)*.86/(d.w?CW:CH),span(dist)*C.aspect*.8/(d.w?CH:CW)); v.lerp(v2.set(0,0,12-dist),d.sel); q.slerp(q2.setFromEuler(e.set(-py*.12,px*.2,0)),d.sel); s = mix(s,fit,d.sel) } else if (sel) dim *= .35;
    d.face.material.color.setScalar(dim*(m===zzz?mix(1,.8,tg*(1-ts)):1)); m.visible = s > .004 && dim > .01; m.position.copy(v); m.quaternion.copy(q); m.scale.setScalar(Math.max(s,.001)) }
  R.render(S,C) };

// ---- pointer
const ray = new T.Raycaster(), hit = ev => { if (ev.target.closest('a,button') || sy > at.game-H*.6) return null; ray.setFromCamera(new T.Vector2(ev.clientX/W*2-1,1-ev.clientY/H*2),C); const o = ray.intersectObjects(cards.filter(c => c.visible),true)[0]; return o ? o.object.parent : null };
const tag = $('tag'), label = () => { const c = sel||hov; tag.hidden = !c; if (c) tag.textContent = names[c.userData.k]; document.documentElement.style.cursor = c?'pointer':'' };
const choose = m => { sel = m===sel?null:m; hov = null; label(); if (still) for (let i=0;i<40;i++) draw(.05) };
let down = null;
addEventListener('pointermove',ev => { if (ev.pointerType=='touch') return; mx = ev.clientX/W*2-1; my = ev.clientY/H*2-1; if (!live) return; hov = hit(ev); label(); tag.style.transform = `translate(${Math.min(ev.clientX+18,W-tag.offsetWidth-12)}px,${ev.clientY+20}px)` });
addEventListener('pointerdown',ev => down = [ev.clientX,ev.clientY]);
addEventListener('click',ev => { if (!live || down && Math.hypot(ev.clientX-down[0],ev.clientY-down[1])>8) return; if (sel) return choose(sel); const m = (ev.pointerType!='touch'&&hov)||hit(ev); if (m) { choose(m); if (narrow) tag.style.transform = `translate(20px,${H-70}px)` } });
addEventListener('keydown',ev => { if (ev.key=='Escape' && sel) choose(sel) });
addEventListener('scroll',() => { if (sel) choose(sel); if (hov) { hov = null; label() } if (still) { sy = scrollY; draw(1) } },{passive:true});

let last = 0; const tick = n => { const dt = Math.min(.05,(n-last)/1000); last = n; if (live && !document.hidden) { sy += (scrollY-sy)*(1-Math.exp(-dt*11)); if (!sel) clock += dt; draw(dt) } requestAnimationFrame(tick) };
new IntersectionObserver(x => live = x[0].isIntersecting).observe(film);
new ResizeObserver(() => { size(); sy = scrollY; draw(0) }).observe(document.body);
const p = new URLSearchParams(location.search); clock = still?9:+(p.get('t')||0); size(); draw(.05); document.documentElement.dataset.ready = 1;
if (!still) requestAnimationFrame(n => { last = n; tick(n) });
