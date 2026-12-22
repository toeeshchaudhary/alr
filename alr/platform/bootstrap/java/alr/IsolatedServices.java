package alr;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.ServiceInfo;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.util.Log;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Services declared with isolatedProcess="true" (WebView's renderer, sandboxed media/font parsers).
 * Each bound instance gets a framework process of its own, started the way this one was, which attaches
 * to our activity manager and hosts exactly that service. It ends with its last connection.
 */
final class IsolatedServices {
    private static final String TAG = "ALRIsolated";
    private static final String AM = "android.app.IActivityManager";
    static final String ARG = "--isolated-service";
    /** Process.FIRST_ISOLATED_UID. */
    private static final int FIRST_UID = 99000;

    /** This process's command line up to and including the main class. */
    private static List<String> command;
    private static final Map<String, Instance> INSTANCES = new HashMap<>();
    private static int started;

    static final class Instance {
        final String key;
        final ServiceInfo info;
        final Intent intent;
        final int uid;
        final IBinder token = new Binder();
        final Set<IBinder> connections = new LinkedHashSet<>();
        Process process;
        int pid;
        Object thread;
        IBinder service;
        boolean published;

        Instance(String key, ServiceInfo info, Intent intent, int uid) {
            this.key = key;
            this.info = info;
            this.intent = intent;
            this.uid = uid;
        }

        ApplicationInfo appInfo() {
            ApplicationInfo ai = new ApplicationInfo(info.applicationInfo);
            ai.uid = uid;
            ai.processName = info.processName;
            return ai;
        }

        /** bindApplication was sent: create the service and ask for its binder. */
        void attached(Object proxy, Object compat, IBinder remote) throws Exception {
            remote.linkToDeath(() -> ended(this), 0);
            synchronized (INSTANCES) { thread = proxy; }
            ServiceInfo si = new ServiceInfo(info);
            si.applicationInfo = appInfo();
            Class<?> api = Class.forName("android.app.IApplicationThread");
            api.getMethod("scheduleCreateService", IBinder.class, ServiceInfo.class,
                    Class.forName("android.content.res.CompatibilityInfo"), int.class)
                    .invoke(proxy, token, si, compat, 2);
            api.getMethod("scheduleBindService", IBinder.class, Intent.class, boolean.class, int.class, long.class)
                    .invoke(proxy, token, intent, false, 2, 0L);
        }
    }

    /** Remember how this process was started; call before ActivityThread renames it. */
    static void init(String mainClass) {
        try {
            String[] argv = new String(java.nio.file.Files.readAllBytes(java.nio.file.Paths.get("/proc/self/cmdline")))
                    .split("\0");
            List<String> cmd = new ArrayList<>();
            for (String a : argv) {
                cmd.add(a);
                if (a.equals(mainClass)) { command = cmd; return; }
            }
        } catch (Exception e) { Log.w(TAG, "command line unavailable: " + e); }
    }

    /** Another framework process like this one, to be told apart by `arg`. */
    static ProcessBuilder sibling(String arg) {
        List<String> cmd = new ArrayList<>(command);
        cmd.add(arg);
        return new ProcessBuilder(cmd).inheritIO();
    }

    static int pid(Process process) throws ReflectiveOperationException {
        java.lang.reflect.Field f = process.getClass().getDeclaredField("pid");
        f.setAccessible(true);
        return f.getInt(process);
    }

    /** The isolated service `cn` names, or null. */
    static ServiceInfo lookup(ComponentName cn) {
        if (cn == null) return null;
        ServiceInfo si = MiniRuntime.isWebViewPackage(cn.getPackageName())
                ? MiniRuntime.webViewService(cn.getClassName())
                : cn.getPackageName().equals(System.getenv("ALR_APP_PKG"))
                        ? MiniRuntime.hostedServices.get(cn.getClassName()) : null;
        if (si == null || (si.flags & ServiceInfo.FLAG_ISOLATED_PROCESS) == 0) return null;
        if (!MiniRuntime.isWebViewPackage(cn.getPackageName())) {
            si = new ServiceInfo(si);
            si.applicationInfo = MiniRuntime.applicationInfoFor(cn.getPackageName(), cn.getPackageName(),
                    System.getenv("ALR_APP_APK"));
        }
        return si;
    }

    /** The instance whose process is calling, or null. */
    static Instance caller() {
        int pid = Binder.getCallingPid();
        synchronized (INSTANCES) {
            for (Instance i : INSTANCES.values()) if (i.pid == pid) return i;
        }
        return null;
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

    private static boolean bind(Intent intent, String instance, IBinder connection) {
        ServiceInfo info = intent == null ? null : lookup(intent.getComponent());
        if (info == null || connection == null) return false;
        String key = intent.getComponent().flattenToString() + "#" + instance;
        IBinder ready = null;
        synchronized (INSTANCES) {
            Instance i = INSTANCES.get(key);
            if (i == null) {
                if (command == null) return false;
                i = new Instance(key, info, new Intent(intent), FIRST_UID + started++ % 1000);
                ProcessBuilder pb = sibling(ARG);
                pb.environment().put("ALR_PROCESS_UID", Integer.toString(i.uid));
                try {
                    i.process = pb.start();
                    i.pid = pid(i.process);
                } catch (Exception e) {
                    Log.e(TAG, "cannot start a process for " + key, e);
                    if (i.process != null) i.process.destroy();
                    return false;
                }
                Log.i(TAG, "process " + i.pid + " for " + key);
                INSTANCES.put(key, i);
                reap(i);
            }
            i.connections.add(connection);
            if (i.published) ready = i.service;
        }
        if (ready != null) connected(connection, intent.getComponent(), ready, false);
        return true;
    }

    /** Collect the process's exit even if it never attached. */
    private static void reap(Instance i) {
        Thread t = new Thread(() -> {
            try {
                int status = i.process.waitFor();
                Log.i(TAG, "process " + i.pid + " ended with " + status);
            } catch (InterruptedException ignored) {}
            ended(i);
        }, "alr-isolated-" + i.pid);
        t.setDaemon(true);
        t.start();
    }

    private static void ended(Instance i) {
        List<IBinder> lost;
        synchronized (INSTANCES) {
            if (!INSTANCES.remove(i.key, i)) return;
            lost = new ArrayList<>(i.connections);
        }
        i.process.destroy();
        for (IBinder c : lost) connected(c, i.intent.getComponent(), null, true);
    }

    private static boolean unbind(IBinder connection) {
        List<Instance> idle = new ArrayList<>();
        boolean found = false;
        synchronized (INSTANCES) {
            for (Instance i : INSTANCES.values())
                if (i.connections.remove(connection)) {
                    found = true;
                    if (i.connections.isEmpty()) idle.add(i);
                }
            for (Instance i : idle) INSTANCES.remove(i.key);
        }
        for (Instance i : idle) i.process.destroy(); // an isolated process has no state to save
        return found;
    }

    /** Activity manager calls about isolated services; false (parcel untouched) for anything else. */
    static boolean activityTransaction(int code, Parcel data, Parcel reply) {
        String method = SystemStubs.methodName(AM, code);
        if (method == null) return false;
        int start = data.dataPosition();
        switch (method) {
            case "bindService":
            case "bindServiceInstance": {
                data.enforceInterface(AM);
                data.readStrongBinder();
                data.readStrongBinder();
                Intent intent = data.readTypedObject(Intent.CREATOR);
                data.readString();
                IBinder connection = data.readStrongBinder();
                data.readLong();
                String instance = method.equals("bindServiceInstance") ? data.readString() : null;
                if (intent != null && lookup(intent.getComponent()) != null) {
                    boolean ok = bind(intent, instance, connection);
                    reply.writeNoException();
                    reply.writeInt(ok ? 1 : 0);
                    return true;
                }
                break;
            }
            case "unbindService": {
                data.enforceInterface(AM);
                if (unbind(data.readStrongBinder())) {
                    reply.writeNoException();
                    reply.writeBoolean(true);
                    return true;
                }
                break;
            }
            case "publishService": {
                Instance i = caller();
                if (i == null) break;
                data.enforceInterface(AM);
                data.readStrongBinder();
                data.readTypedObject(Intent.CREATOR);
                IBinder service = data.readStrongBinder();
                List<IBinder> waiting;
                synchronized (INSTANCES) {
                    i.service = service;
                    i.published = true;
                    waiting = new ArrayList<>(i.connections);
                }
                for (IBinder c : waiting) connected(c, i.intent.getComponent(), service, false);
                reply.writeNoException();
                return true;
            }
            default:
                return false;
        }
        data.setDataPosition(start);
        return false;
    }
}
