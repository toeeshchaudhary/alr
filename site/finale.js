// The end of the page: the logo as solid letters, and every app dropped on top of it. Grab one and throw it.
import * as T from './three.min.js';
import * as P from './cannon.min.js';
const cv = document.getElementById('pile'), still = matchMedia('(prefers-reduced-motion:reduce)').matches;
const INK = 0x120a08, K = 2.9/688, CX = 1304, wides = ['zzz','luanti','appleflinger','unciv'];
const tall = 'mindustry osmand anki pixeldungeon wikipedia pomodoro davx5 librera dots termux habits nextcloud thunderbird keepass adaway feeder clock k9 vlc duckduckgo tusky muzei calendar koreader tasks antennapod'.split(' ');
const R = new T.WebGLRenderer({canvas:cv,antialias:true,alpha:true}); R.shadowMap.enabled = true; R.shadowMap.type = T.PCFShadowMap;
const S = new T.Scene(), C = new T.PerspectiveCamera(30,1,.1,200);
{ const room = new T.Scene(), panel = (x,y,z,w,h,b) => { const m = new T.Mesh(new T.PlaneGeometry(w,h),new T.MeshBasicMaterial({color:new T.Color(b,b,b),side:T.DoubleSide})); m.position.set(x,y,z); m.lookAt(0,0,0); room.add(m) };
  room.add(new T.Mesh(new T.BoxGeometry(30,30,30),new T.MeshBasicMaterial({color:0x4a3a35,side:T.BackSide}))); panel(0,12,2,14,5,7); panel(-12,4,4,3,12,5); panel(10,3,9,8,3,3);
  S.environment = new T.PMREMGenerator(R).fromScene(room,.03).texture; S.environmentIntensity = .55 }
const sun = new T.DirectionalLight(0xffffff,2.2); sun.position.set(-6,13,9); sun.castShadow = true; sun.shadow.mapSize.set(2048,2048); sun.shadow.radius = 5; sun.shadow.normalBias = .02; sun.shadow.bias = -.0005;
Object.assign(sun.shadow.camera,{left:-10,right:10,top:10,bottom:-8,near:1,far:40}); S.add(sun,new T.HemisphereLight(0xffffff,0xff7a55,1));
const ground = new T.Mesh(new T.PlaneGeometry(90,90),new T.ShadowMaterial({color:0x5c1000,opacity:.5})); ground.rotation.x = -Math.PI/2; ground.receiveShadow = true; S.add(ground);

// physics
const W = new P.World({gravity:new P.Vec3(0,-15,0)}); W.allowSleep = true; W.broadphase = new P.SAPBroadphase(W); W.solver.iterations = 14;
const mat = new P.Material(); W.addContactMaterial(new P.ContactMaterial(mat,mat,{friction:.42,restitution:.16}));
const fixed = (hx,hy,hz,x,y,z) => { const b = new P.Body({mass:0,material:mat,shape:new P.Box(new P.Vec3(hx,hy,hz))}); b.position.set(x,y,z); W.addBody(b) };
fixed(40,1,40,0,-1,0);
const D = .85, bar = (x0,x1,y0,y1) => fixed((x1-x0)*K/2,(y1-y0)*K/2,D/2,((x0+x1)/2-CX)*K,(y0+y1)/2*K,0);
for (let i=0;i<8;i++) bar(8+333*(i+.6)/8,946-333*(i+.6)/8,i*86,(i+1)*86);
bar(1000,1247,0,688); bar(1247,1693,0,189); bar(1757,2004,0,688); bar(2004,2540,260,688); bar(2330,2575,0,260);
const wall = {l:0,r:0}; for (const k of ['l','r']) { const b = new P.Body({mass:0,material:mat,shape:new P.Box(new P.Vec3(1,40,40))}); W.addBody(b); wall[k] = b } fixed(40,40,1,0,20,-4.2); fixed(40,40,1,0,20,4.7);

// letters
const ink = new T.MeshStandardMaterial({color:INK,roughness:.26,metalness:.3}), solid = (s,x) => { const m = new T.Mesh(new T.ExtrudeGeometry(s,{depth:D/K-24,bevelEnabled:true,bevelSize:9,bevelThickness:12,bevelSegments:5,bevelOffset:-9,curveSegments:24}),ink); m.scale.setScalar(K); m.position.set((x-CX)*K,0,-D/2+12*K); m.castShadow = m.receiveShadow = true; S.add(m) };
const poly = a => { const s = new T.Shape(); a.forEach(([x,y],i) => i?s.lineTo(x,y):s.moveTo(x,y)); s.closePath(); return s };
solid(poly([[8,0],[341,688],[613,688],[946,0],[681,0],[629,126],[315,126],[263,0]]),0);
solid(poly([[0,0],[0,688],[247,688],[247,189],[693,189],[693,0]]),1000);
{ const s = new T.Shape(); s.moveTo(0,0); s.lineTo(0,688); s.lineTo(596,688); s.quadraticCurveTo(828,688,828,460); s.quadraticCurveTo(828,300,708,252); s.lineTo(844,0); s.lineTo(565,0); s.lineTo(461,215); s.lineTo(247,215); s.lineTo(247,0); s.closePath();
  const h = new T.Shape(); h.moveTo(247,386); h.lineTo(509,386); h.quadraticCurveTo(575,390,575,452); h.quadraticCurveTo(575,517,509,517); h.lineTo(247,517); h.closePath(); s.holes.push(h); solid(s,1757) }

// apps
const round = (w,h,r) => { const s = new T.Shape(), x = w/2, y = h/2; s.moveTo(-x+r,-y); s.lineTo(x-r,-y); s.absarc(x-r,-y+r,r,-Math.PI/2,0); s.lineTo(x,y-r); s.absarc(x-r,y-r,r,0,Math.PI/2); s.lineTo(-x+r,y); s.absarc(-x+r,y-r,r,Math.PI/2,Math.PI); s.lineTo(-x,-y+r); s.absarc(-x+r,-y+r,r,Math.PI,Math.PI*1.5); return s };
const face = (w,h,r) => { const g = new T.ShapeGeometry(round(w,h,r),10), p = g.attributes.position, u = g.attributes.uv; for (let i=0;i<p.count;i++) u.setXY(i,p.getX(i)/w+.5,p.getY(i)/h+.5); return g };
const loader = new T.TextureLoader(), tex = n => { const t = loader.load(`img/${n}.webp`); t.colorSpace = T.SRGBColorSpace; t.anisotropy = 8; return t }, edge = new T.MeshStandardMaterial({color:0x1b1210,roughness:.35,metalness:.3});
const TH = .13, geo = [[.8,1.78],[1.78,.8]].map(([w,h]) => { const e = new T.ExtrudeGeometry(round(w,h,.075),{depth:TH-.03,bevelEnabled:true,bevelSize:.012,bevelThickness:.015,bevelSegments:2,curveSegments:8}); e.translate(0,0,-TH/2+.015); return [e,face(w,h,.075),w,h] });
const apps = [...tall,...wides].map((n,i) => { const [e,f,w,h] = geo[wides.includes(n)?1:0], g = new T.Group(), m = new T.MeshBasicMaterial({map:tex(n)});
  const a = new T.Mesh(e,edge), b = new T.Mesh(f,m), c = new T.Mesh(f,m); a.castShadow = a.receiveShadow = true; b.position.z = TH/2+.002; c.position.z = -TH/2-.002; c.rotation.y = Math.PI; g.add(a,b,c); S.add(g);
  const body = new P.Body({mass:1,material:mat,shape:new P.Box(new P.Vec3(w/2,h/2,TH/2)),linearDamping:.04,angularDamping:.12,sleepSpeedLimit:.25,sleepTimeLimit:.6}); W.addBody(body); g.userData = {body,i}; return g });
let half = 6, look = 2; const rnd = i => { const x = Math.sin(i*127.1+3.7)*43758.5453; return x-Math.floor(x) };
const drop = () => apps.forEach((g,i) => { const b = g.userData.body; b.position.set((rnd(i)*2-1)*Math.min(half-1,5),look+6.5+i*.62,-.5+rnd(i+50)*1.9); b.quaternion.setFromEuler(rnd(i+9)*6,rnd(i+19)*6,rnd(i+29)*6); b.velocity.set(0,-3,0); b.angularVelocity.set(rnd(i+3)*5-2.5,rnd(i+4)*5-2.5,rnd(i+5)*5-2.5); b.wakeUp() });

// the logo's own screen: always one of the apps, changing
const A = new T.Mesh(face(206*K,350*K,34*K),new T.MeshBasicMaterial({color:0xffffff})); A.position.set((477-CX)*K,397*K,D/2+.012); A.rotation.z = -14*Math.PI/180; S.add(A);
let shown = -1; const swap = () => { shown = (shown+1)%tall.length; A.material.map = apps[shown].children[1].material.map; A.material.needsUpdate = true };

const size = () => { const w = cv.clientWidth, h = cv.clientHeight; R.setPixelRatio(Math.min(devicePixelRatio,1.75)); R.setSize(w,h,false); C.aspect = w/h; const d = Math.max(15.5,11.7/C.aspect/2/Math.tan(15*Math.PI/180)+1); look = Math.max(1.9,d*Math.tan(15*Math.PI/180)*.98-1.5); C.position.set(0,look+d*.2,d*.96); C.lookAt(0,look,0); C.updateProjectionMatrix();
  half = Math.max(5.7,Math.tan(15*Math.PI/180)*d*C.aspect*.88); wall.l.position.set(-half-1,20,0); wall.r.position.set(half+1,20,0) };

// hands
const ray = new T.Raycaster(), at = new T.Vector2(), v = new T.Vector3(); let held = null, dist = 0, off = new T.Vector3(), moved = 0, mx = 0, start = null;
const aim = e => { const b = cv.getBoundingClientRect(); at.set((e.clientX-b.left)/b.width*2-1,1-(e.clientY-b.top)/b.height*2); ray.setFromCamera(at,C); mx = at.x }, pick = () => { const o = ray.intersectObjects(apps,true)[0]; return o?{g:o.object.parent,o}:null };
const goal = new T.Vector3();
cv.addEventListener('pointerdown',e => { aim(e); const h = pick(); start = [e.clientX,e.clientY]; moved = 0; if (!h) return; held = h.g; dist = h.o.distance; off.copy(held.position).sub(h.o.point); goal.copy(held.position); if (e.pointerType!='touch') cv.setPointerCapture(e.pointerId) });
cv.addEventListener('pointermove',e => { aim(e); if (held) { moved = Math.max(moved,Math.hypot(e.clientX-start[0],e.clientY-start[1])); goal.copy(ray.ray.direction).multiplyScalar(dist-.8).add(ray.ray.origin).add(off); goal.y = Math.max(goal.y,.5) } else cv.style.cursor = pick()?'grab':'' ; if (held) cv.style.cursor = 'grabbing' });
const let_go = () => { if (!held) return; const b = held.userData.body; if (moved < 6) { b.wakeUp(); b.velocity.set((rnd(performance.now())-.5)*3,9.5,1); b.angularVelocity.set(rnd(moved+performance.now())*10-5,4,3) } held = null; cv.style.cursor = '' };
cv.addEventListener('pointerup',let_go); cv.addEventListener('pointercancel',() => held = null);

const step = dt => { if (held) { const b = held.userData.body; b.wakeUp(); v.copy(goal).sub(b.position).multiplyScalar(11).clampLength(0,26); b.velocity.set(v.x,v.y,v.z); b.angularVelocity.scale(.9,b.angularVelocity) } W.step(1/60,dt,3);
  for (const g of apps) { const b = g.userData.body; if (b.position.y < -3) b.position.set(0,8,1); g.position.copy(b.position); g.quaternion.copy(b.quaternion) } };
let cam = 0; const draw = dt => { cam += (mx*.7-cam)*(1-Math.exp(-dt*4)); const x = C.position.x; C.position.x = cam; C.rotation.y = 0; C.lookAt(0,look,0); R.render(S,C) };
let live = false, last = 0, begun = false, tick = 0;
const run = n => { const dt = Math.min(.05,(n-last)/1000); last = n; if (live && !document.hidden) { tick += dt; if (tick > 1.3) { tick = 0; swap() } step(dt); draw(dt) } requestAnimationFrame(run) };
size(); drop(); swap(); document.documentElement.classList.add('pile'); cv.dataset.ready = 1;
new ResizeObserver(() => { size(); draw(0) }).observe(cv);
if (still) { for (let i=0;i<700;i++) W.step(1/60); step(0); draw(1); loader.manager.onLoad = () => draw(1); setTimeout(() => draw(1),1200) }
else { new IntersectionObserver(x => { live = x[0].isIntersecting; if (live && x[0].intersectionRatio > .3 && !begun) { begun = true; drop() } },{threshold:[0,.35]}).observe(cv); for (const g of apps) g.position.set(0,99,0); requestAnimationFrame(n => { last = n; run(n) }) }
