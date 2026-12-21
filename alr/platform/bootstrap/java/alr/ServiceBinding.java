package alr;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.ResolveInfo;
import android.content.pm.ServiceInfo;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.util.Log;
import java.io.BufferedReader;
import java.io.FileReader;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Android 16 service dispatch for the per-launch GmsCore process. */
final class ServiceBinding {
    private static final String AM = "android.app.IActivityManager";
    private static final String PM = "android.content.pm.IPackageManager";
    private static final String TAG = "ALRServiceBinding";
    private static int transaction(String iface, String method) {
        try {
            return (Integer) MiniRuntime.getStatic(Class.forName(iface+"$Stub"), "TRANSACTION_"+method);
        } catch (Exception e) { return -1; }
    }
    private final int bind = transaction(AM,"bindService");
    private final int bindInstance = transaction(AM,"bindServiceInstance");
    private final int publish = transaction(AM,"publishService");
    private final int unbind = transaction(AM,"unbindService");
    private final int resolve = transaction(PM,"resolveService");
    private final int getInfo = transaction(PM,"getServiceInfo");
    private final CountDownLatch ready = new CountDownLatch(1);
    private final Map<IBinder,Binding> bindings = new HashMap<>();
    private final Map<String,String> actions = new HashMap<>();
    private volatile Object thread;
    private volatile Object compat;

    ServiceBinding() {
        if (!MiniRuntime.microgStaged()) return;
        try (BufferedReader r = new BufferedReader(new FileReader(MiniRuntime.GMS_DIR+"/actions.tsv"))) {
            String line;
            while ((line = r.readLine()) != null) {
                String[] pair = line.split("\t",2);
                if (pair.length == 2) actions.merge(pair[0], pair[1], (a,b) -> a.equals(b) ? a : "");
            }
        } catch (Exception e) { Log.e(TAG,"Cannot read provider actions",e); }
    }

    boolean providerCaller() {
        return MiniRuntime.microgStaged() && Integer.toString(Binder.getCallingPid())
                .equals(System.getenv("ALR_MICROG_PID"));
    }

    void attached(Object proxy, Object compatibility, IBinder remote) throws Exception {
        remote.linkToDeath(() -> {
            synchronized (bindings) {
                thread = null;
                for (Binding b : bindings.values()) b.connect(null,true);
                bindings.clear();
            }
        },0);
        compat = compatibility;
        thread = proxy;
        ready.countDown();
    }

    private ServiceInfo lookup(Intent intent) {
        if (intent == null || !MiniRuntime.microgStaged()) return null;
        ComponentName component = intent.getComponent();
        String pkg = component == null ? intent.getPackage() : component.getPackageName();
        if (!MiniRuntime.GMS_PACKAGE.equals(pkg)) return null;
        String name = component == null ? actions.get(intent.getAction()) : component.getClassName();
        if (name == null || name.isEmpty()) return null;
        PackageInfo archive = MiniRuntime.gmsPackageInfo();
        if (archive == null || archive.services == null) return null;
        for (ServiceInfo info : archive.services) {
            // Until permission grants are brokered, refuse protected services.
            if (name.equals(info.name) && info.exported && info.enabled && info.permission == null
                    && info.applicationInfo.enabled && pkg.equals(info.packageName)
                    && (info.flags & ServiceInfo.FLAG_ISOLATED_PROCESS) == 0) return info;
        }
        return null;
    }

    boolean packageTransaction(int code, Parcel data, Parcel reply) {
        if (code != resolve && code != getInfo) return false;
        Intent intent = code == resolve ? data.readTypedObject(Intent.CREATOR)
                : new Intent().setComponent(data.readTypedObject(ComponentName.CREATOR));
        if (code == resolve) data.readString();
        data.readLong();
        ServiceInfo info = data.readInt() == 0 ? lookup(intent) : null;
        reply.writeNoException();
        if (code == resolve) {
            ResolveInfo result = null;
            if (info != null) { result = new ResolveInfo(); result.serviceInfo = info; }
            reply.writeTypedObject(result,0);
        } else reply.writeTypedObject(info,0);
        return true;
    }

    private static final class Binding {
        final IBinder token = new Binder();
        final IBinder connection;
        final Intent intent;
        Binding(IBinder connection, Intent intent) {
            this.connection = connection;
            this.intent = intent;
        }
        void connect(IBinder service, boolean dead) {
            try {
                Class<?> stub = Class.forName("android.app.IServiceConnection$Stub");
                Object callback = stub.getMethod("asInterface",IBinder.class).invoke(null,connection);
                Class.forName("android.app.IServiceConnection")
                        .getMethod("connected",ComponentName.class,IBinder.class,boolean.class)
                        .invoke(callback,intent.getComponent(),service,dead);
            } catch (Exception e) { Log.w(TAG,"service callback failed",e); }
        }
    }

    private boolean request(Intent intent, IBinder connection) {
        ServiceInfo info = lookup(intent);
        if (connection == null || info == null || providerCaller()) return false;
        Binding b = new Binding(connection, intent.setComponent(new ComponentName(info.packageName,info.name)));
        try {
            if (!ready.await(5,TimeUnit.SECONDS)) return false;
            Object target = thread;
            if (target == null) return false;
            Class<?> api = Class.forName("android.app.IApplicationThread");
            synchronized (bindings) { bindings.put(b.token,b); }
            api.getMethod("scheduleCreateService", IBinder.class,ServiceInfo.class,
                    Class.forName("android.content.res.CompatibilityInfo"),int.class)
                    .invoke(target,b.token,info,compat,2);
            api.getMethod("scheduleBindService",IBinder.class,Intent.class,boolean.class,int.class,long.class)
                    .invoke(target,b.token,b.intent,false,2,0L);
            return true;
        } catch (Exception e) {
            synchronized (bindings) { bindings.remove(b.token); }
            Log.w(TAG,"service scheduling failed",e);
            try {
                java.io.File[] fds = new java.io.File("/proc/self/fd").listFiles();
                StringBuilder sb = new StringBuilder("open fds (" + (fds == null ? -1 : fds.length) + "):");
                if (fds != null) for (java.io.File f : fds) {
                    String t; try { t = java.nio.file.Files.readSymbolicLink(f.toPath()).toString(); } catch (Throwable x) { t = "?"; }
                    if (t.contains("binder") || f.getName().equals("52") || t.contains("socket")) sb.append(" ").append(f.getName()).append("->").append(t);
                }
                Log.w(TAG, sb.toString());
            } catch (Throwable ignored) {}
            return false;
        }
    }

    boolean activityTransaction(int code, Parcel data, Parcel reply) {
        if (code != bind && code != bindInstance && code != publish && code != unbind) return false;
        data.enforceInterface(AM);
        if (code == publish) {
            IBinder token = data.readStrongBinder();
            data.readTypedObject(Intent.CREATOR);
            IBinder service = data.readStrongBinder();
            Binding b;
            synchronized (bindings) { b = bindings.get(token); }
            if (providerCaller() && b != null) b.connect(service,false);
            reply.writeNoException();
        } else if (code == unbind) {
            IBinder connection = data.readStrongBinder();
            ArrayList<Binding> removed = new ArrayList<>();
            synchronized (bindings) {
                for (Binding b : bindings.values()) if (b.connection.equals(connection)) removed.add(b);
                for (Binding b : removed) bindings.remove(b.token);
            }
            for (Binding b : removed) try {
                Class<?> api = Class.forName("android.app.IApplicationThread");
                api.getMethod("scheduleUnbindService",IBinder.class,Intent.class).invoke(thread,b.token,b.intent);
                api.getMethod("scheduleStopService",IBinder.class).invoke(thread,b.token);
            } catch (Exception e) { Log.w(TAG,"service teardown failed",e); }
            reply.writeNoException();
            reply.writeBoolean(!removed.isEmpty());
        } else {
            data.readStrongBinder();
            data.readStrongBinder();
            Intent intent = data.readTypedObject(Intent.CREATOR);
            data.readString();
            IBinder connection = data.readStrongBinder();
            data.readLong();
            String instance = code == bindInstance ? data.readString() : null;
            data.readString();
            int user = data.readInt();
            boolean bound = user == 0 && instance == null && request(intent,connection);
            reply.writeNoException();
            reply.writeInt(bound ? 1 : 0);
        }
        return true;
    }
}
