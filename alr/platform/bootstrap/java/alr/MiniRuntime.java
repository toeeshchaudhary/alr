package alr;

import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.ProviderInfo;
import android.content.res.Configuration;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.Log;
import java.io.File;
import java.io.FileDescriptor;
import java.io.RandomAccessFile;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

public class MiniRuntime {
    private static final String TAG = "ALRMini";

    static void setField(Object obj, String name, Object value) {
        Class<?> c = obj.getClass();
        while (c != null) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                f.set(obj, value);
                return;
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            } catch (Throwable t) {
                Log.w(TAG, "setField " + name + " failed: " + t);
                return;
            }
        }
    }

    static Object getStatic(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(null);
    }

    static Object makeProviderInfoList() throws Exception {
        Class<?> c = Class.forName("android.content.pm.ProviderInfoList");
        Constructor<?> ctor = c.getDeclaredConstructor(java.util.List.class);
        ctor.setAccessible(true);
        return ctor.newInstance(new java.util.ArrayList<Object>());
    }

    static Object makeActivityWindowInfo() throws Exception {
        Class<?> c = Class.forName("android.window.ActivityWindowInfo");
        return c.getConstructor().newInstance();
    }

    static ApplicationInfo makeAppInfo(String pkg, String apk) {
        ApplicationInfo appInfo = new ApplicationInfo();
        appInfo.packageName = pkg;
        appInfo.processName = pkg;
        appInfo.sourceDir = apk;
        appInfo.publicSourceDir = apk;
        appInfo.dataDir = "/data/alr-app/" + pkg;
        appInfo.nativeLibraryDir = appInfo.dataDir + "/lib";
        setField(appInfo, "credentialProtectedDataDir", appInfo.dataDir);
        setField(appInfo, "deviceProtectedDataDir", appInfo.dataDir);
        appInfo.className = null;
        appInfo.uid = 0;
        appInfo.targetSdkVersion = 36;
        appInfo.minSdkVersion = 24;
        appInfo.compileSdkVersion = 36;
        appInfo.enabled = true;
        appInfo.flags = 4; // FLAG_HAS_CODE
        setField(appInfo, "versionCode", 1);
        setField(appInfo, "versionName", "1.0");
        new File(appInfo.dataDir).mkdirs();
        return appInfo;
    }

    static Binder makeSettingsProvider(final String apk) throws Exception {
        return new Binder() {
            @Override
            protected boolean onTransact(int c, Parcel d, Parcel r, int f) throws RemoteException {
                Log.i(TAG, "contentprovider txn code=" + c);
                if (c == 21) { // IContentProvider.CALL_TRANSACTION = FIRST_CALL_TRANSACTION + 20
                    r.writeNoException();
                    r.writeBundle(new Bundle());
                    return true;
                }
                r.writeNoException();
                return true;
            }
        };
    }

    static Object makeProviderHolder(Binder provBinder) throws Exception {
        ProviderInfo pi = new ProviderInfo();
        pi.authority = "settings";
        setField(pi, "name", "android.provider.SettingsProvider");
        setField(pi, "packageName", "android");
        setField(pi, "exported", Boolean.TRUE);
        setField(pi, "enabled", Boolean.TRUE);
        setField(pi, "applicationInfo", makeAppInfo("android", "/system/framework/framework-res.apk"));
        final IBinder pb = provBinder;
        Class<?> icp = Class.forName("android.content.IContentProvider");
        Object icpProxy = java.lang.reflect.Proxy.newProxyInstance(
            icp.getClassLoader(), new Class<?>[] { icp },
            (p, m, a) -> m.getName().equals("asBinder") ? pb : null);
        Class<?> holderCls = Class.forName("android.app.ContentProviderHolder");
        Constructor<?> hCtor = holderCls.getDeclaredConstructor(ProviderInfo.class);
        hCtor.setAccessible(true);
        Object holder = hCtor.newInstance(pi);
        setField(holder, "provider", icpProxy);
        setField(holder, "mLocal", Boolean.FALSE);
        return holder;
    }

    static Object makeDisplayInfo() throws Exception {
        Class<?> di = Class.forName("android.view.DisplayInfo");
        Object info = di.getConstructor().newInstance();
        setField(info, "displayId", 0);
        setField(info, "type", 1); // TYPE_INTERNAL
        setField(info, "uniqueId", "local:0");
        setField(info, "ownerPackageName", "android");
        setField(info, "appWidth", 800);
        setField(info, "appHeight", 600);
        setField(info, "logicalWidth", 800);
        setField(info, "logicalHeight", 600);
        setField(info, "logicalDensityDpi", 160);
        setField(info, "physicalXDpi", 160.0f);
        setField(info, "physicalYDpi", 160.0f);
        setField(info, "rotation", 0);
        setField(info, "state", 2); // STATE_ON
        Class<?> modeCls = Class.forName("android.view.Display$Mode");
        Constructor<?> mc = modeCls.getDeclaredConstructor(int.class, int.class, int.class, float.class);
        mc.setAccessible(true);
        Object mode = mc.newInstance(1, 800, 600, 60.0f);
        Class<?> modeArrCls = java.lang.reflect.Array.newInstance(modeCls, 1).getClass();
        Object arr = java.lang.reflect.Array.newInstance(modeCls, 1);
        java.lang.reflect.Array.set(arr, 0, mode);
        setField(info, "supportedModes", arr);
        setField(info, "modeId", 1);
        setField(info, "defaultModeId", 1);
        return info;
    }

    public static void main(String[] args) {
        Log.i(TAG, "MiniRuntime start");
        final String pkg = System.getenv("ALR_APP_PKG");
        final String act = System.getenv("ALR_APP_ACTIVITY");
        final String apk = System.getenv("ALR_APP_APK");
        Log.i(TAG, "pkg=" + pkg + " act=" + act + " apk=" + apk);
        new Thread(() -> {
            try { Thread.sleep(6000); } catch (InterruptedException e) {}
            Log.i(TAG, "exit timer fired");
            System.exit(0);
        }, "alr-exit-timer").start();
        try {
            final Class<?> stub = Class.forName("android.app.IActivityManager$Stub");
            final int ATTACH = (Integer) getStatic(stub, "TRANSACTION_attachApplication");
            Log.i(TAG, "attachApplication txn=" + ATTACH);
            final Binder settingsProvider = makeSettingsProvider(apk);
            final Object settingsHolder = makeProviderHolder(settingsProvider);

            final Binder activity = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "activity txn code=" + code);
                    if (code == ATTACH) {
                        data.enforceInterface("android.app.IActivityManager");
                        final IBinder appThread = data.readStrongBinder();
                        final long startSeq = data.readLong();
                        Log.i(TAG, "attachApplication appThread=" + appThread + " seq=" + startSeq);
                        new Thread(() -> {
                            try {
                                Thread.sleep(200);
                                bindAndLaunch(appThread, pkg, act, apk);
                            } catch (Throwable t) {
                                Log.e(TAG, "bindAndLaunch failed", t);
                            }
                        }, "alr-bind-launch").start();
                        return true;
                    }
                    if (code == 31) {
                        try {
                            data.enforceInterface("android.app.IActivityManager");
                            data.readStrongBinder();
                            data.readString();
                            String name = data.readString();
                            data.readInt();
                            data.readInt();
                            Log.i(TAG, "getContentProvider name=" + name);
                            reply.writeNoException();
                            if ("settings".equals(name)) {
                                reply.writeTypedObject((android.os.Parcelable) settingsHolder, 0);
                            } else {
                                reply.writeTypedObject(null, 0);
                            }
                        } catch (Throwable t) {
                            Log.e(TAG, "getContentProvider failed", t);
                            try {
                                reply.writeNoException();
                                reply.writeTypedObject(null, 0);
                            } catch (Throwable ignored) {}
                        }
                        return true;
                    }
                    return true;
                }
            };

            final Binder pkgSvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "package txn code=" + code);
                    data.enforceInterface("android.content.pm.IPackageManager");
                    if (code == 3) {
                        data.readString();
                        data.readLong();
                        data.readInt();
                        PackageInfo pi = new PackageInfo();
                        pi.packageName = pkg;
                        pi.versionCode = 1;
                        pi.versionName = "1.0";
                        pi.applicationInfo = makeAppInfo(pkg, apk);
                        reply.writeNoException();
                        reply.writeTypedObject(pi, 0);
                        return true;
                    }
                    if (code == 9) {
                        data.readString();
                        data.readLong();
                        data.readInt();
                        reply.writeNoException();
                        reply.writeTypedObject(makeAppInfo(pkg, apk), 0);
                        return true;
                    }
                    if (code == 11) {
                        data.readTypedObject(android.content.ComponentName.CREATOR);
                        data.readLong();
                        data.readInt();
                        ActivityInfo ai = new ActivityInfo();
                        ai.name = act;
                        ai.applicationInfo = makeAppInfo(pkg, apk);
                        ai.exported = true;
                        ai.enabled = true;
                        ai.taskAffinity = pkg;
                        setField(ai, "packageName", pkg);
                        reply.writeNoException();
                        reply.writeTypedObject(ai, 0);
                        return true;
                    }
                    if (code == 20) {
                        data.readInt();
                        reply.writeNoException();
                        reply.writeStringArray(new String[] { pkg });
                        return true;
                    }
                    if (code == 105) {
                        data.readString();
                        data.readInt();
                        reply.writeNoException();
                        reply.writeInt(0);
                        return true;
                    }
                    return true;
                }
            };

            Class<?> sm = Class.forName("android.os.ServiceManager");
            Method add = sm.getMethod("addService", String.class, IBinder.class);
            add.invoke(null, "activity", activity);
            add.invoke(null, "package", pkgSvc);
            final Object displayInfo = makeDisplayInfo();
            Binder displaySvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "display txn code=" + code);
                    data.enforceInterface("android.hardware.display.IDisplayManager");
                    if (code == 1) { // getDisplayInfo(int)
                        data.readInt();
                        reply.writeNoException();
                        reply.writeTypedObject((android.os.Parcelable) displayInfo, 0);
                        return true;
                    }
                    if (code == 2) { // getDisplayIds(boolean)
                        data.readInt();
                        reply.writeNoException();
                        reply.writeIntArray(new int[] { 0 });
                        return true;
                    }
                    if (code == 41) { // getPreferredWideGamutColorSpaceId
                        reply.writeNoException();
                        reply.writeInt(0);
                        return true;
                    }
                    if (code == 55) { // getOverlaySupport
                        reply.writeNoException();
                        reply.writeTypedObject(null, 0);
                        return true;
                    }
                    reply.writeNoException();
                    return true;
                }
            };
            add.invoke(null, "display", displaySvc);
            String[] dummyNames = new String[] {
                "activity_task", "window", "netstats", "permissionmgr",
                "user", "input", "power", "overlay", "graphicsstats"
            };
            for (final String dn : dummyNames) {
                Binder d = new Binder() {
                    @Override
                    protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
                        Log.i(TAG, dn + " txn code=" + code);
                        return true;
                    }
                };
                add.invoke(null, dn, d);
            }
            Log.i(TAG, "addService(activity,package,+dummies) done");
            Class<?> at = Class.forName("android.app.ActivityThread");
            Method main = at.getMethod("main", String[].class);
            main.invoke(null, (Object) new String[0]);
        } catch (Throwable t) {
            Log.e(TAG, "MiniRuntime failed", t);
        }
    }

    static void bindAndLaunch(IBinder appThread, String pkg, String act, String apk) throws Exception {
        Class<?> proxyCls = Class.forName("android.app.IApplicationThread$Stub$Proxy");
        Constructor<?> pc = proxyCls.getDeclaredConstructor(IBinder.class);
        pc.setAccessible(true);
        Object proxy = pc.newInstance(appThread);

        ApplicationInfo appInfo = makeAppInfo(pkg, apk);
        Configuration config = new Configuration();
        config.setToDefaults();
        config.densityDpi = 160;
        config.fontScale = 1.0f;
        config.screenWidthDp = 800;
        config.screenHeightDp = 600;
        config.smallestScreenWidthDp = 600;
        config.orientation = Configuration.ORIENTATION_PORTRAIT;
        config.setLocale(java.util.Locale.US);

        Class<?> compatCls = Class.forName("android.content.res.CompatibilityInfo");
        Object compat = getStatic(compatCls, "DEFAULT_COMPATIBILITY_INFO");
        Object providerList = makeProviderInfoList();

        Method bind = null;
        for (Method m : proxyCls.getMethods()) {
            if (m.getName().equals("bindApplication")) { bind = m; break; }
        }
        if (bind == null) throw new RuntimeException("bindApplication method not found");
        RandomAccessFile shm = new RandomAccessFile("/data/alr-framework/shmem.bin", "rw");
        shm.setLength(16384);
        FileDescriptor appMemFd = shm.getFD();
        Object[] bargs = new Object[] {
            pkg, appInfo, null, null, Boolean.FALSE, providerList, null, null, null, null, null,
            0, Boolean.FALSE, Boolean.FALSE, Boolean.FALSE, Boolean.FALSE,
            config, compat, null, new Bundle(), "alr", null, null,
            new long[0], new long[0], null, appMemFd, 0L, 0L
        };
        Log.i(TAG, "calling bindApplication params=" + bind.getParameterCount());
        bind.invoke(proxy, bargs);
        Log.i(TAG, "bindApplication sent");

        ActivityInfo ai = new ActivityInfo();
        ai.name = act;
        ai.applicationInfo = appInfo;
        ai.exported = true;
        ai.enabled = true;
        ai.taskAffinity = pkg;
        ai.launchMode = 0;
        setField(ai, "packageName", pkg);

        Intent intent = new Intent();
        intent.setClassName(pkg, act);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);

        IBinder token = new Binder();
        IBinder assist = new Binder();
        IBinder shareable = new Binder();
        IBinder initialCaller = new Binder();
        Object awi = makeActivityWindowInfo();

        Class<?> accStub = Class.forName("android.app.IActivityClientController$Stub");
        final int T_GET_DISPLAY_ID = (Integer) getStatic(accStub, "TRANSACTION_getDisplayId");
        Binder acc = new Binder() {
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                Log.i(TAG, "activityClient txn code=" + code);
                if (code == T_GET_DISPLAY_ID) {
                    data.enforceInterface("android.app.IActivityClientController");
                    data.readStrongBinder();
                    reply.writeNoException();
                    reply.writeInt(0);
                    return true;
                }
                return true;
            }
        };
        Class<?> accProxyCls = Class.forName("android.app.IActivityClientController$Stub$Proxy");
        Constructor<?> accPc = accProxyCls.getDeclaredConstructor(IBinder.class);
        accPc.setAccessible(true);
        Object accProxy = accPc.newInstance(acc);

        Class<?> laiCls = Class.forName("android.app.servertransaction.LaunchActivityItem");
        Constructor<?> laiCtor = null;
        for (Constructor<?> c : laiCls.getConstructors()) {
            if (c.getParameterCount() == 24) { laiCtor = c; break; }
        }
        if (laiCtor == null) throw new RuntimeException("LaunchActivityItem ctor(24) not found");
        Object lai = laiCtor.newInstance(
            token, intent, 0, ai, config, config, 0, null, null, 2,
            null, null, null, null, null, Boolean.FALSE, null,
            assist, accProxy, shareable, Boolean.FALSE, null, initialCaller, awi);

        Class<?> ctCls = Class.forName("android.app.servertransaction.ClientTransaction");
        Object ct = ctCls.getConstructor().newInstance();
        Method addItem = ctCls.getMethod("addTransactionItem", Class.forName("android.app.servertransaction.ClientTransactionItem"));
        addItem.invoke(ct, lai);
        Method sched = null;
        for (Method m : proxyCls.getMethods()) {
            if (m.getName().equals("scheduleTransaction")) { sched = m; break; }
        }
        if (sched == null) throw new RuntimeException("scheduleTransaction method not found");
        Log.i(TAG, "calling scheduleTransaction");
        sched.invoke(proxy, ct);
        Log.i(TAG, "scheduleTransaction sent");
    }
}
