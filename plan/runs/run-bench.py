#!/usr/bin/env python3
import os, sys, json, time, struct, shutil, subprocess, signal, pathlib
P = pathlib.Path
ALR = '/home/toeesh/documents/droidcompat/alr/target/release/alr'
TEMPLATE = '/tmp/alr-bench-template'
PKG = 'com.torchclient.game'
APPDATA = 'apps/com.torchclient.game/data/external/Android/data/com.torchclient.game/files'

def percentile(values, pct):
    if not values: return None
    v = sorted(values)
    if len(v) == 1: return float(v[0])
    pos = (len(v)-1)*pct/100.0
    lo = int(pos); hi = min(lo+1, len(v)-1)
    return v[lo] + (v[hi]-v[lo])*(pos-lo)

def summarize(data):
    n = len(data)//8
    ts = [x[0] for x in struct.iter_unpack('>Q', data[:n*8])]
    deltas = [b-a for a,b in zip(ts, ts[1:]) if b > a]
    ms = [d/1e6 for d in deltas]
    return {
        'samples': len(ts),
        'duration_s': (ts[-1]-ts[0])/1e9 if len(ts) > 1 else 0,
        'fps': len(deltas)*1e9/sum(deltas) if deltas else 0,
        'frame_ms_p50': percentile(ms,50), 'frame_ms_p95': percentile(ms,95), 'frame_ms_p99': percentile(ms,99),
    }

def thread_cpu():
    out = {}
    for p in P('/proc').glob('[0-9]*'):
        try:
            cmd = p.joinpath('cmdline').read_bytes().replace(b'\0', b' ').decode(errors='replace')
            if 'qemu-aarch64' not in cmd and 'alr-vk-host' not in cmd:
                continue
            for t in p.glob('task/*'):
                try:
                    st = t.joinpath('stat').read_text().rsplit(')',1)[1].split()
                    name = t.joinpath('comm').read_text().strip()
                    out[t.name] = (name, int(st[11])+int(st[12]))
                except OSError: pass
        except OSError: pass
    return out

def main():
    out = P(sys.argv[1]).resolve()
    sets = dict(a.split('=',1) for a in sys.argv[2:] if '=' in a and not a.startswith('--'))
    flags = [a for a in sys.argv[2:] if a.startswith('--')]
    window = '--window' in flags or ('window' in sets and sets['window'] != '0')
    if 'window' in sets: del sets['window']
    seconds = int(sets.pop('seconds', '90'))
    warmup = float(sets.pop('warmup', '12'))
    fullscreen = sets.pop('fullscreen', '0') == '1'
    if out.exists(): sys.exit(f'{out} exists')
    out.mkdir(parents=True)
    shutil.copytree(TEMPLATE, out/'registry')
    latest_log = out/'registry'/APPDATA/'logs'/'latest.log'
    latest_log_size0 = latest_log.stat().st_size if latest_log.exists() else -1
    latest_log_mtime0 = latest_log.stat().st_mtime_ns if latest_log.exists() else 0
    env = dict(os.environ)
    env.update({'ALR_ROOT': str(out/'registry'), 'ALR_HOST_VULKAN':'1', 'ALR_MEMORY_MIB':'3072',
                'ALR_FRAME_SIZE':'1920x1080', 'ALR_FRAME_TRACE':'1', 'ALR_VK_PROFILE':'1',
                'ALR_DISPLAY_REFRESH':'240'})
    if window: env['ALR_PRESENT_STATS'] = '1'
    env.update(sets)
    cmd = [ALR, 'run', PKG, '--engine', 'framework', '--activity', 'android.app.NativeActivity', '--window' if window else '--no-window', '--seconds', str(seconds)]
    started = time.monotonic()
    with open(out/'run.log','wb') as log:
        proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd='/home/toeesh/documents/droidcompat')
        try:
            fd = None
            for _ in range(1200):
                time.sleep(.1)
                txt = (out/'run.log').read_text(errors='replace')
                if 'alr: frame directory ' in txt:
                    d = P(txt.split('alr: frame directory ')[1].splitlines()[0].strip())
                    break
                if proc.poll() is not None: raise SystemExit(f'exited {proc.returncode}: {txt[-500:]}')
            else: raise SystemExit('no frame dir')
            trace = d/'frame.trace'
            t0 = time.monotonic()
            while time.monotonic()-t0 < 120:
                if trace.exists() and trace.stat().st_size > 8*240: break
                time.sleep(.2)
            else: raise SystemExit('trace too short')
            t_trace = time.monotonic()
            f = open(d/'input.events','ab', buffering=0)
            def event(action,x,y): f.write(struct.pack('>BBHH', 2, action, x, y))
            def tap(x,y):
                event(0,x,y); time.sleep(.09); event(1,x,y); time.sleep(1)
            tap(960,328); tap(840,66)
            latest = latest_log
            t0 = time.monotonic()
            while time.monotonic()-t0 < 90:
                try:
                    if latest.exists() and latest.stat().st_mtime_ns != latest_log_mtime0 and 'PlayerLoaded sent' in latest.read_text(errors='replace'): break
                except OSError: pass
                time.sleep(.2)
            else: raise SystemExit('no PlayerLoaded')
            print('entered world after', round(time.monotonic()-started,1), 's', flush=True)
            if fullscreen:
                for _ in range(20):
                    r = subprocess.run(['hyprctl','clients'], capture_output=True, text=True).stdout
                    if 'class: alr' in r: break
                    time.sleep(.2)
                subprocess.run(['hyprctl','dispatch','focuswindow','class:alr'], capture_output=True)
                time.sleep(.3)
                subprocess.run(['hyprctl','dispatch','fullscreen','0'], capture_output=True)
                time.sleep(1.0)
                print('fullscreen dispatched', flush=True)
            time.sleep(warmup)
            res = {}
            for phase in ['still','motion']:
                before = thread_cpu()
                off = trace.stat().st_size; t_start = time.monotonic()
                if phase == 'still':
                    time.sleep(12)
                else:
                    for j in range(12):
                        x = 1300 if j%2==0 else 1600
                        event(0, x, 515)
                        for i in range(1,51):
                            time.sleep(.018)
                            event(2, x + (6 if j%2==0 else -6)*i, 515)
                        event(1, 1600 if j%2==0 else 1300, 515)
                        time.sleep(.09)
                el = time.monotonic()-t_start
                data = trace.read_bytes()[off:]
                (out/(phase+'.trace')).write_bytes(data)
                s = summarize(data)
                after = thread_cpu()
                top = sorted([(round((t-before[k][1])*100/os.sysconf('SC_CLK_TCK')/el,1), n) for k,(n,t) in after.items() if k in before], reverse=True)[:12]
                s['elapsed_s'] = el
                s['threads'] = top
                res[phase] = s
                print(phase, json.dumps(s), flush=True)
            # final wait for clean exit
            try: proc.wait(timeout=seconds+30)
            except subprocess.TimeoutExpired: proc.terminate(); proc.wait(timeout=10)
            res['exit'] = proc.returncode
            res['total_s'] = time.monotonic()-started
            res['env'] = {k:v for k,v in env.items() if k.startswith('ALR_') or k in ('LD_PRELOAD',)}
            (out/'metrics.json').write_text(json.dumps(res, indent=2))
            if latest.exists(): shutil.copyfile(latest, out/'latest.log')
            (out/'git.txt').write_text(subprocess.run(['git','-C','/home/toeesh/documents/droidcompat','status','--short'], capture_output=True, text=True).stdout)
            (out/'load.txt').write_text(subprocess.run(['bash','-c','uptime; nvidia-smi --query-gpu=clocks.sm,clocks.mem,utilization.gpu --format=csv'], capture_output=True, text=True).stdout)
        finally:
            if proc.poll() is None:
                proc.terminate()
                try: proc.wait(timeout=10)
                except subprocess.TimeoutExpired: proc.kill()
main()
