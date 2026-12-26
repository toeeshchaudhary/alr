package alr;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ComponentInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.content.pm.ServiceInfo;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;
import android.util.Log;
import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Services and manifest receivers of the packages that run here: the hosted app, in the processes its manifest asks
 * for, and, when staged, microG in processes of its own. A package reaches all of its own components; another package's only when they are exported
 * and the caller holds the permission they ask for. Isolated services are IsolatedServices' business.
 */
final class ServiceBinding {
    private static final String TAG = "ALRServiceBinding";
    private static final int BIND_AUTO_CREATE = 1, PROCESS_STATE_TOP = 2;

    /** A package's process. Work for it waits until its application is bound. */
    private static final class Proc {
        final String pkg, name;
        final Map<String, List<String>> actions; // "service|receiver action" -> classes
        int pid;
        Object thread, compat;
        List<Work> waiting = new ArrayList<>();

        Proc(Proc main, String name) {
            pkg = main.pkg;
            actions = main.actions;
            this.name = name;
        }

        Proc(String pkg, File table) {
            this.pkg = name = pkg;
            actions = new HashMap<>();
            try (BufferedReader r = new BufferedReader(new FileReader(table))) {
                for (String line; (line = r.readLine()) != null; ) { // kind, action, class
                    String[] f = line.split("\t");
                    if (f.length == 3) actions.computeIfAbsent(f[0] + " " + f[1], k -> new ArrayList<>()).add(f[2]);
                }
            } catch (Exception e) { Log.e(TAG, "no component table for " + pkg, e); }
        }
    }

    private interface Work { void run(Object thread, Object compat) throws Exception; }

    /** One intent a service is bound with: its clients share the binder onBind() returned. */
    private static final class Bound {
        final Intent intent;
        final Set<IBinder> connections = new LinkedHashSet<>();
        IBinder service;
        boolean requested, published, rebind;
        Bound(Intent intent) { this.intent = intent; }
    }

    private static final class Record {
        final String key;
        final Proc proc;
        final ServiceInfo info;
        final ComponentName name;
        final IBinder token = new Binder();
        final Map<Intent.FilterComparison, Bound> bounds = new LinkedHashMap<>();
        boolean created, started;
        int lastStart;
        Record(String key, Proc proc, ServiceInfo info) {
            this.key = key;
            this.proc = proc;
            this.info = info;
            name = new ComponentName(info.packageName, info.name);
        }
        boolean connected() {
            for (Bound b : bounds.values()) if (!b.connections.isEmpty()) return true;
            return false;
        }
    }

    private static final Map<String, Proc> PROCS = new java.util.concurrent.ConcurrentHashMap<>(); // by process name
    private static final Map<String, Record> RECORDS = new LinkedHashMap<>(); // also the lock for all state

    static void init(String app) {
        loadEnabled();
        PROCS.put(app, new Proc(app, new File("/data/alr-framework/components.tsv")));
        if (!MiniRuntime.microgStaged()) return;
        Proc gms = new Proc(MiniRuntime.GMS_PACKAGE, new File(MiniRuntime.GMS_DIR, "components.tsv"));
        gms.pid = Integer.parseInt(System.getenv("ALR_MICROG_PID"));
        PROCS.put(gms.name, gms);
    }

    private static Proc callerProc() {
        int pid = Binder.getCallingPid();
        for (Proc p : PROCS.values()) if (p.pid == pid) return p;
        return null;
    }

    /** The calling process, unless it is the app's main one: a process of microG or another one of the app. */
    static String sideProcess() {
        Proc p = callerProc();
        return p == null ? null : p.name;
    }

    /** Is microG calling? */
    static boolean providerCaller() {
        Proc p = callerProc();
        return p != null && p.pkg.equals(MiniRuntime.GMS_PACKAGE);
    }

    /** Is the app calling, from whichever of its processes? */
    static boolean appCaller() {
        Proc p = callerProc();
        return p == null ? Binder.getCallingPid() == android.os.Process.myPid() : p.pkg.equals(SystemStubs.pkg);
    }

    /** The processes of `pkg` by pid, without the app's main one. */
    static Map<Integer, String> sideProcesses(String pkg) {
        Map<Integer, String> all = new HashMap<>();
        for (Proc p : PROCS.values()) if (p.pid != 0 && p.pkg.equals(pkg)) all.put(p.pid, p.name);
        return all;
    }

    /** Which process hosts a component. The app's are where its manifest puts them (activities aside: there is one
     *  window, in the main process). Of microG's, DroidGuard's ("unstable") has to be a separate one: its main thread
     *  waits for replies that come in on the main process's. The others live in microG's main process. */
    static String processOf(ComponentInfo info) {
        if (info.packageName.equals(SystemStubs.pkg)) {
            String name = info.processName;
            if (name == null || name.equals(info.packageName) || name.equals(MiniRuntime.hostedProcess)) return info.packageName;
            return name.startsWith(info.packageName + ":") ? name : info.packageName + ":" + name;
        }
        return info.packageName.equals(MiniRuntime.GMS_PACKAGE) && info.processName != null
                && info.processName.endsWith(".unstable") ? info.processName : info.packageName;
    }

    /** The process for a component; started when it is not there yet. */
    private static Proc proc(ComponentInfo info) {
        return PROCS.computeIfAbsent(processOf(info), name -> {
            Proc p = new Proc(PROCS.get(info.packageName), name);
            boolean gms = p.pkg.equals(MiniRuntime.GMS_PACKAGE);
            ProcessBuilder pb = IsolatedServices.sibling(gms ? "--microg-service" : "--app-process");
            if (gms) pb.environment().keySet().removeAll(List.of("ALR_PROCESS_UID", "ALR_PRIVATE_DATA", "ALR_SPLIT_NAMES"));
            try {
                Process process = pb.start();
                p.pid = IsolatedServices.pid(process);
                Log.i(TAG, "process " + p.pid + " for " + name);
                Thread reaper = new Thread(() -> {
                    try { Log.i(TAG, name + " ended with " + process.waitFor()); } catch (InterruptedException ignored) {}
                    died(p);
                }, "alr-process-" + p.pid);
                reaper.setDaemon(true);
                reaper.start();
            } catch (Exception e) {
                Log.e(TAG, "cannot start " + name, e);
                p.waiting = null; // as if it had died: calls to it go nowhere
            }
            return p;
        });
    }

    /** Have the process of a component running, for what it publishes. */
    static void start(ComponentInfo info) { proc(info); }

    static String callerPackage() { return providerCaller() ? MiniRuntime.GMS_PACKAGE : SystemStubs.pkg; }

    /** The application of the named process was bound: what waited for it goes out, in order. */
    static void attached(String process, Object thread, Object compat, IBinder remote) throws Exception {
        Proc p = PROCS.get(process);
        if (p == null) return;
        remote.linkToDeath(() -> died(p), 0);
        synchronized (RECORDS) {
            p.thread = thread;
            p.compat = compat;
            List<Work> work = p.waiting;
            p.waiting = null;
            for (Work w : work) run(p, w);
        }
    }

    private static void died(Proc p) {
        List<Record> lost = new ArrayList<>();
        synchronized (RECORDS) {
            p.thread = null;
            p.waiting = null;
            if (!p.name.equals(p.pkg)) PROCS.remove(p.name, p); // starts again when needed
            RECORDS.values().removeIf(r -> r.proc == p && lost.add(r));
        }
        for (Record r : lost) for (Bound b : r.bounds.values())
            for (IBinder c : b.connections) connected(c, r.name, null, true);
    }

    private static void run(Proc p, Work w) {
        if (p.waiting != null) { p.waiting.add(w); return; }
        if (p.thread == null) return; // died
        try { w.run(p.thread, p.compat); } catch (Exception e) { Log.w(TAG, "call to " + p.pkg + " failed", e); }
    }

    private static Method api(String method, Class<?>... types) throws Exception {
        return Class.forName("android.app.IApplicationThread").getMethod(method, types);
    }

    // ------------------------------------------------------------------ components

    private static ComponentInfo component(String kind, String pkg, String cls) {
        boolean service = kind.equals("service");
        if (pkg.equals(SystemStubs.pkg)) {
            ComponentInfo base = service ? MiniRuntime.hostedServices.get(cls) : MiniRuntime.hostedReceivers.get(cls);
            if (base == null) return null;
            ComponentInfo info = service ? new ServiceInfo((ServiceInfo) base) : new ActivityInfo((ActivityInfo) base);
            info.applicationInfo = MiniRuntime.makeAppInfo(pkg, SystemStubs.apk);
            return info;
        }
        PackageInfo gms = pkg.equals(MiniRuntime.GMS_PACKAGE) ? MiniRuntime.gmsPackageInfo() : null;
        ComponentInfo[] all = gms == null ? null : service ? gms.services : gms.receivers;
        if (all != null) for (ComponentInfo c : all) if (c.name.equals(cls)) return c;
        return null;
    }

    /** What packages switched on or off of their own components; the app's choices last. */
    private static final Map<String, Integer> ENABLED = new java.util.concurrent.ConcurrentHashMap<>();

    private static File enabledFile() {
        String dir = System.getenv("ALR_PRIVATE_DATA");
        return dir == null ? null : new File(dir, ".alr-components");
    }

    private static void loadEnabled() {
        File file = enabledFile();
        if (file == null || !file.isFile()) return;
        try {
            for (String line : java.nio.file.Files.readAllLines(file.toPath())) {
                int at = line.lastIndexOf(' ');
                if (at > 0) ENABLED.put(line.substring(0, at), Integer.parseInt(line.substring(at + 1)));
            }
        } catch (Exception e) { Log.w(TAG, "cannot read which components are on: " + e); }
    }

    static int enabledSetting(ComponentName c) {
        return c == null ? 0 : ENABLED.getOrDefault(c.flattenToString(), 0);
    }

    static synchronized void setEnabled(ComponentName c, int state) {
        if (c == null || !c.getPackageName().equals(callerPackage())) throw new SecurityException("not the caller's: " + c);
        Integer old = state == 0 ? ENABLED.remove(c.flattenToString()) : ENABLED.put(c.flattenToString(), state);
        File file = enabledFile();
        if (file == null || (old == null ? 0 : old) == state || !c.getPackageName().equals(SystemStubs.pkg)) return;
        StringBuilder all = new StringBuilder();
        ENABLED.forEach((name, on) -> {
            if (name.startsWith(SystemStubs.pkg + "/")) all.append(name).append(' ').append(on).append('\n');
        });
        try {
            java.nio.file.Path draft = new File(file + ".new").toPath();
            java.nio.file.Files.write(draft, all.toString().getBytes());
            java.nio.file.Files.move(draft, file.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        } catch (Exception e) { Log.w(TAG, "cannot keep which components are on: " + e); }
    }

    /** The components an intent names or, within the package it names, matches by action. */
    private static List<ComponentInfo> find(String kind, Intent intent, String caller) {
        List<ComponentInfo> found = new ArrayList<>();
        if (intent == null) return found;
        ComponentName cn = intent.getComponent();
        String pkg = cn != null ? cn.getPackageName() : intent.getPackage();
        Proc p = pkg == null ? null : PROCS.get(pkg);
        if (p == null) return found;
        List<String> classes = cn != null ? List.of(cn.getClassName())
                : p.actions.getOrDefault(kind + " " + intent.getAction(), List.of());
        for (String cls : classes) {
            ComponentInfo info = component(kind, pkg, cls);
            if (info == null || !info.applicationInfo.enabled) continue;
            int setting = enabledSetting(new ComponentName(pkg, cls));
            if (setting == 0 ? !info.enabled : setting != PackageManager.COMPONENT_ENABLED_STATE_ENABLED) continue;
            boolean service = info instanceof ServiceInfo;
            if (service && (((ServiceInfo) info).flags & ServiceInfo.FLAG_ISOLATED_PROCESS) != 0) continue;
            String permission = service ? ((ServiceInfo) info).permission : ((ActivityInfo) info).permission;
            if (!pkg.equals(caller) && (!info.exported || permission != null && SystemStubs.permission(permission, caller) != 0)) {
                Log.i(TAG, caller + " may not use " + pkg + "/" + cls);
                continue;
            }
            found.add(info);
        }
        return found;
    }

    /** The service for an intent. Of several Android takes the first: microG has a stand-in for what it lacks, listed
     *  after its real services, that also names some of those. */
    private static ServiceInfo lookup(Intent intent, String caller) {
        List<ComponentInfo> found = find("service", intent, caller);
        return found.isEmpty() ? null : (ServiceInfo) found.get(0);
    }

    static ServiceInfo service(ComponentName cn) {
        return cn == null ? null : lookup(new Intent().setComponent(cn), callerPackage());
    }

    /** For PackageManager: with MATCH_DISABLED_COMPONENTS also what is switched off. CameraX keeps its settings there. */
    static ServiceInfo service(ComponentName cn, long flags) {
        ServiceInfo found = service(cn);
        return found != null || !disabledToo(cn, flags) ? found : (ServiceInfo) component("service", cn.getPackageName(), cn.getClassName());
    }

    static ActivityInfo receiver(ComponentName cn, long flags) {
        ActivityInfo found = receiver(cn);
        return found != null || !disabledToo(cn, flags) ? found : (ActivityInfo) component("receiver", cn.getPackageName(), cn.getClassName());
    }

    private static boolean disabledToo(ComponentName cn, long flags) {
        return cn != null && (flags & PackageManager.MATCH_DISABLED_COMPONENTS) != 0 && cn.getPackageName().equals(callerPackage());
    }

    static ActivityInfo receiver(ComponentName cn) {
        List<ComponentInfo> found = cn == null ? List.of()
                : find("receiver", new Intent().setComponent(cn), callerPackage());
        return found.isEmpty() ? null : (ActivityInfo) found.get(0);
    }

    /** IPackageManager calls about components; false for anything else. */
    static boolean packageTransaction(int code, Parcel data, Parcel reply) throws android.os.RemoteException {
        String m = SystemStubs.methodName(SystemStubs.PM, code);
        if (m == null) return false;
        boolean services = m.equals("queryIntentServices");
        if (!services && !m.equals("queryIntentReceivers") && !m.equals("resolveService")) return false;
        Intent intent = data.readTypedObject(Intent.CREATOR); // (intent, resolvedType, flags, userId)
        List<ResolveInfo> result = new ArrayList<>();
        for (ComponentInfo c : find(m.equals("queryIntentReceivers") ? "receiver" : "service", intent, callerPackage())) {
            ResolveInfo r = new ResolveInfo();
            if (c instanceof ServiceInfo) r.serviceInfo = (ServiceInfo) c; else r.activityInfo = (ActivityInfo) c;
            result.add(r);
        }
        reply.writeNoException();
        if (m.equals("resolveService")) {
            reply.writeTypedObject(result.isEmpty() ? null : result.get(0), 0);
            return true;
        }
        try {
            reply.writeTypedObject((Parcelable) Class.forName("android.content.pm.ParceledListSlice")
                    .getConstructor(List.class).newInstance(result), Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
        } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
        return true;
    }

    // ------------------------------------------------------------------ services

    private static Record record(ServiceInfo info, String instance) {
        String key = info.packageName + "/" + info.name + "#" + instance;
        return RECORDS.computeIfAbsent(key, k -> new Record(k, proc(info), info));
    }

    private static void create(Record r) {
        if (r.created) return;
        r.created = true;
        run(r.proc, (thread, compat) -> api("scheduleCreateService", IBinder.class, ServiceInfo.class,
                Class.forName("android.content.res.CompatibilityInfo"), int.class)
                .invoke(thread, r.token, r.info, compat, PROCESS_STATE_TOP));
    }

    private static void ask(Record r, Bound b, boolean rebind) {
        run(r.proc, (thread, compat) -> api("scheduleBindService", IBinder.class, Intent.class, boolean.class, int.class,
                long.class).invoke(thread, r.token, b.intent, rebind, PROCESS_STATE_TOP, 0L));
    }

    /** onBind() for every intent that has a client and was not asked yet. */
    private static void request(Record r) {
        if (r.created) for (Bound b : r.bounds.values()) if (!b.requested && !b.connections.isEmpty()) {
            b.requested = true;
            ask(r, b, false);
        }
    }

    /** Destroy a service nobody started or is connected to. */
    private static void release(Record r) {
        if (r.started || r.connected()) return;
        RECORDS.remove(r.key);
        if (r.created) run(r.proc, (thread, compat) -> api("scheduleStopService", IBinder.class).invoke(thread, r.token));
    }

    private static void connected(IBinder connection, ComponentName name, IBinder service, boolean dead) {
        try {
            Object callback = Class.forName("android.app.IServiceConnection$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, connection);
            Class.forName("android.app.IServiceConnection")
                    .getMethod("connected", ComponentName.class, IBinder.class, boolean.class)
                    .invoke(callback, name, service, dead);
        } catch (Exception e) { Log.w(TAG, "service callback failed", e); }
    }

    private static boolean bind(Intent intent, IBinder connection, long flags, String instance, String caller) {
        ServiceInfo info = lookup(intent, caller);
        if (info == null || connection == null) {
            Log.i(TAG, "bind from " + caller + ": no service for " + intent);
            return false;
        }
        IBinder service = null;
        boolean ready;
        Record r;
        synchronized (RECORDS) {
            r = record(info, instance);
            // Under the resolved name: that is how the service reports back.
            Intent resolved = new Intent(intent).setComponent(r.name);
            Bound b = r.bounds.computeIfAbsent(new Intent.FilterComparison(resolved), k -> new Bound(resolved));
            boolean first = b.connections.isEmpty();
            b.connections.add(connection);
            if ((flags & BIND_AUTO_CREATE) != 0) create(r);
            request(r);
            ready = b.published;
            if (ready) {
                service = b.service;
                if (first && b.rebind) { b.rebind = false; ask(r, b, true); }
            }
        }
        if (ready) connected(connection, r.name, service, false);
        return true;
    }

    /** Bind to a service of the hosted app, for ALR itself. */
    static boolean bindOwn(Intent intent, IBinder connection) {
        return bind(intent, connection, BIND_AUTO_CREATE, null, SystemStubs.pkg);
    }

    /** Bind to a service of microG, for ALR itself. */
    static boolean bindGoogle(Intent intent, IBinder connection) {
        return PROCS.containsKey(MiniRuntime.GMS_PACKAGE) && bind(intent, connection, BIND_AUTO_CREATE, null, MiniRuntime.GMS_PACKAGE);
    }

    /** The hosted app's own activity for an intent that names only an action, or null. Not for what other
     *  apps answer too: which of them fits depends on more than the action. */
    static String ownActivity(Intent i) {
        if (i == null || i.getAction() == null || i.getComponent() != null) return null;
        boolean own = SystemStubs.pkg.equals(i.getPackage());
        if (!own && (i.getPackage() != null || i.getAction().startsWith("android."))) return null;
        List<String> found = PROCS.get(SystemStubs.pkg).actions.get("activity " + i.getAction());
        return found == null ? null : found.get(0);
    }

    static boolean unbind(IBinder connection) {
        boolean found = false;
        synchronized (RECORDS) {
            for (Record r : new ArrayList<>(RECORDS.values())) {
                boolean here = false;
                for (Bound b : r.bounds.values()) {
                    if (!b.connections.remove(connection)) continue;
                    here = true;
                    if (b.connections.isEmpty() && b.requested) run(r.proc, (thread, compat) ->
                            api("scheduleUnbindService", IBinder.class, Intent.class).invoke(thread, r.token, b.intent));
                }
                if (here) release(r);
                found |= here;
            }
        }
        return found;
    }

    /** Null when there is no such service, or it is not the caller's to start. */
    static ComponentName start(Intent intent, String caller) {
        ServiceInfo info = lookup(intent, caller);
        if (info == null) {
            Log.w(TAG, "start from " + caller + ": no service for " + intent);
            return null;
        }
        synchronized (RECORDS) {
            Record r = record(info, null);
            create(r);
            request(r); // clients that did not want to create it
            r.started = true;
            int id = ++r.lastStart;
            Intent copy = new Intent(intent).setComponent(r.name);
            run(r.proc, (thread, compat) -> {
                Object args = Class.forName("android.app.ServiceStartArgs")
                        .getConstructor(boolean.class, int.class, int.class, Intent.class).newInstance(false, id, 0, copy);
                List<Object> list = new ArrayList<>();
                list.add(args);
                Class<?> slice = Class.forName("android.content.pm.ParceledListSlice");
                api("scheduleServiceArgs", IBinder.class, slice)
                        .invoke(thread, r.token, slice.getConstructor(List.class).newInstance(list));
            });
            return r.name;
        }
    }

    /** Whether a service of the app runs on its own: the app has something to do without a window. */
    static boolean working() {
        synchronized (RECORDS) {
            for (Record r : RECORDS.values()) if (r.started && SystemStubs.pkg.equals(r.info.packageName)) return true;
        }
        return false;
    }

    /** stopService(), or stopSelf(startId): then only the latest start stops the service. */
    private static boolean stop(ServiceInfo info, int startId) {
        if (info == null) return false;
        synchronized (RECORDS) {
            Record r = RECORDS.get(info.packageName + "/" + info.name + "#" + null);
            if (r == null || !r.started || startId >= 0 && startId != r.lastStart) return false;
            r.started = false;
            release(r);
            return true;
        }
    }

    /** What an intent sent by `caller` starts in the manifests. Like Android since 8, only for broadcasts
     *  that name their package. */
    static void broadcast(Intent intent, String caller, int code, String resultData, Bundle extras) {
        for (ComponentInfo c : find("receiver", intent, caller)) {
            Intent copy = new Intent(intent).setComponent(new ComponentName(c.packageName, c.name));
            synchronized (RECORDS) {
                run(proc(c), (thread, compat) -> api("scheduleReceiver", Intent.class, ActivityInfo.class,
                        Class.forName("android.content.res.CompatibilityInfo"), int.class, String.class, Bundle.class,
                        boolean.class, boolean.class, int.class, int.class, int.class, String.class)
                        .invoke(thread, copy, c, compat, code, resultData, extras, false, true, 0, PROCESS_STATE_TOP,
                                -1, null));
            }
        }
    }

    private static Bound bound(IBinder token, Intent intent) {
        for (Record r : RECORDS.values())
            if (r.token == token && r.proc.pkg.equals(callerPackage())) return r.bounds.get(new Intent.FilterComparison(intent));
        return null;
    }

    /** IActivityManager calls about services; false for anything else. */
    static boolean activityCall(String m, Parcel data, Parcel reply) {
        switch (m) {
            case "bindService": case "bindServiceInstance": {
                data.readStrongBinder();                 // caller
                data.readStrongBinder();                 // activity token
                Intent intent = data.readTypedObject(Intent.CREATOR);
                data.readString();                       // resolvedType
                IBinder connection = data.readStrongBinder();
                long flags = data.readLong();
                String instance = m.equals("bindServiceInstance") ? data.readString() : null;
                boolean ok = bind(intent, connection, flags, instance, callerPackage());
                reply.writeNoException();
                reply.writeInt(ok ? 1 : 0);
                return true;
            }
            case "unbindService": {
                boolean found = unbind(data.readStrongBinder());
                reply.writeNoException();
                reply.writeBoolean(found);
                return true;
            }
            case "publishService": {                     // (token, intent, service)
                IBinder token = data.readStrongBinder();
                Intent intent = data.readTypedObject(Intent.CREATOR);
                IBinder service = data.readStrongBinder();
                List<IBinder> waiting = new ArrayList<>();
                synchronized (RECORDS) {
                    Bound b = bound(token, intent);
                    if (b != null && !b.published) {
                        b.service = service;
                        b.published = true;
                        waiting.addAll(b.connections);
                    }
                }
                for (IBinder c : waiting) connected(c, intent.getComponent(), service, false);
                reply.writeNoException();
                return true;
            }
            case "unbindFinished": {                     // onUnbind() asked for onRebind()
                IBinder token = data.readStrongBinder();
                Intent intent = data.readTypedObject(Intent.CREATOR);
                synchronized (RECORDS) {
                    Bound b = bound(token, intent);
                    if (b != null) b.rebind = true;
                }
                reply.writeNoException();
                return true;
            }
            case "peekService": {
                Intent intent = data.readTypedObject(Intent.CREATOR);
                ServiceInfo info = lookup(intent, callerPackage());
                IBinder service = null;
                synchronized (RECORDS) {
                    Record r = info == null ? null : RECORDS.get(info.packageName + "/" + info.name + "#" + null);
                    Bound b = r == null ? null
                            : r.bounds.get(new Intent.FilterComparison(new Intent(intent).setComponent(r.name)));
                    if (b != null) service = b.service;
                }
                reply.writeNoException();
                reply.writeStrongBinder(service);
                return true;
            }
            case "startService": {
                data.readStrongBinder();
                ComponentName cn = start(data.readTypedObject(Intent.CREATOR), callerPackage());
                reply.writeNoException();
                reply.writeTypedObject(cn, 0);
                return true;
            }
            case "stopService": {
                data.readStrongBinder();
                boolean stopped = stop(lookup(data.readTypedObject(Intent.CREATOR), callerPackage()), -1);
                reply.writeNoException();
                reply.writeInt(stopped ? 1 : 0);
                return true;
            }
            case "stopServiceToken": {
                ComponentName cn = data.readTypedObject(ComponentName.CREATOR);
                data.readStrongBinder();
                boolean stopped = stop(service(cn), data.readInt());
                reply.writeNoException();
                reply.writeBoolean(stopped);
                return true;
            }
            default:
                return false;
        }
    }
}
