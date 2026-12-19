package alr;

import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.ProviderInfo;
import android.content.res.Configuration;
import android.media.Image;
import android.media.ImageReader;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.View;
import java.io.File;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.nio.ByteBuffer;
import java.io.RandomAccessFile;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

public class MiniRuntime {
    private static final int FRAME_W = dimension("ALR_FRAME_WIDTH", 800);
    private static final int FRAME_H = dimension("ALR_FRAME_HEIGHT", 600);

    private static int dimension(String name, int fallback) {
        try {
            int value = Integer.parseInt(System.getenv(name));
            if (value >= 240 && value <= 2048) return value;
        } catch (NumberFormatException ignored) {}
        return fallback;
    }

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

    static int bppForPixelFormat(int format) {
        switch (format) {
            case 0x38: return 1; // R_8
            case 0x4: case 0x10: case 0x11: case 0x14: case 0x30: case 0x39: return 2;
            case 0x3: return 3; // RGB_888
            case 0x16: case 0x3a: case 0x3b: return 8; // RGBA_FP16, RG_1616_UINT, RGBA_10101010
            default: return 4; // RGBA_8888 / RGBX_8888 / BGRA_8888 / RGBA_1010102
        }
    }

    /** AIDL android.hardware.graphics.allocator.IAllocator/default over ashmem/memfd. */
    static Binder makeAllocatorService() {
        final java.util.concurrent.atomic.AtomicInteger nextId = new java.util.concurrent.atomic.AtomicInteger();
        final String desc = "android.hardware.graphics.allocator.IAllocator";
        return new Binder() {
            { attachInterface(null, desc); }

            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                if (code == INTERFACE_TRANSACTION) return super.onTransact(code, data, reply, flags);
                Log.i(TAG, "allocator txn code=" + code);
                if (code == IBinder.LAST_CALL_TRANSACTION) { // getInterfaceVersion
                    data.enforceInterface(desc);
                    reply.writeNoException();
                    reply.writeInt(2);
                    return true;
                }
                if (code == IBinder.LAST_CALL_TRANSACTION - 1) { // getInterfaceHash
                    data.enforceInterface(desc);
                    reply.writeNoException();
                    reply.writeString("9499fec09c544e9de5be3c87125721600f8ade66");
                    return true;
                }
                if (code == 4) { // getIMapperLibrarySuffix()
                    data.enforceInterface(desc);
                    reply.writeNoException();
                    reply.writeString("alr");
                    return true;
                }
                if (code == 3) { // isSupported(BufferDescriptorInfo)
                    data.enforceInterface(desc);
                    reply.writeNoException();
                    reply.writeInt(1);
                    return true;
                }
                if (code == 2) { // allocate2(BufferDescriptorInfo, int count)
                    data.enforceInterface(desc);
                    int width, height, layerCount, format, count;
                    long usage = 0;
                    try {
                        data.readInt(); // non-null parcelable marker
                        int start = data.dataPosition();
                        int bdiSize = data.readInt();
                        data.createByteArray(); // name[128]
                        width = data.readInt();
                        height = data.readInt();
                        layerCount = data.readInt();
                        format = data.readInt();
                        usage = data.readLong();
                        data.readLong(); // reservedSize
                        data.setDataPosition(start + bdiSize);
                        count = data.readInt();
                    } catch (RuntimeException malformed) {
                        reply.writeException(new IllegalArgumentException("Invalid buffer descriptor"));
                        return true;
                    }
                    int stride = width;
                    long bytes = (long) stride * height;
                    int bpp = bppForPixelFormat(format);
                    if (width <= 0 || height <= 0 || layerCount <= 0 || count < 1 || count > 64
                            || bytes > Integer.MAX_VALUE / bpp / layerCount) {
                        reply.writeException(new IllegalArgumentException("Invalid buffer dimensions or count"));
                        return true;
                    }
                    long aligned = (bytes * bpp * layerCount + 4095L) & ~4095L;
                    int[] ints = new int[] {
                        width, height, format, stride, layerCount,
                        (int) (usage & 0xffffffffL), (int) (usage >>> 32), 0
                    };
                    reply.writeNoException();
                    reply.writeInt(1); // non-null AllocationResult
                    int arStart = reply.dataPosition();
                    reply.writeInt(0); // AllocationResult parcelable size placeholder
                    reply.writeInt(stride);
                    reply.writeInt(count);
                    for (int i = 0; i < count; ++i) {
                        FileDescriptor fd = null;
                        try {
                            fd = android.system.Os.memfd_create("alr-gralloc", 0);
                            android.system.Os.ftruncate(fd, aligned);
                            reply.writeInt(1); // non-null NativeHandle
                            int nhStart = reply.dataPosition();
                            reply.writeInt(0); // NativeHandle parcelable size placeholder
                            reply.writeInt(1); // fds[] length
                            reply.writeInt(1); // non-null ParcelFileDescriptor
                            reply.writeInt(0); // ParcelFileDescriptor hasComm
                            reply.writeFileDescriptor(fd);
                            ints[7] = nextId.incrementAndGet();
                            reply.writeIntArray(ints);
                            int nhEnd = reply.dataPosition();
                            reply.setDataPosition(nhStart);
                            reply.writeInt(nhEnd - nhStart);
                            reply.setDataPosition(nhEnd);
                        } catch (android.system.ErrnoException e) {
                            reply.setDataSize(0);
                            reply.setDataPosition(0);
                            reply.writeException(new IllegalStateException(e));
                            return true;
                        } finally {
                            // Parcel owns a duplicate after writeFileDescriptor.
                            if (fd != null) {
                                try { android.system.Os.close(fd); }
                                catch (android.system.ErrnoException e) { Log.w(TAG, "close gralloc fd", e); }
                            }
                        }
                    }
                    int arEnd = reply.dataPosition();
                    reply.setDataPosition(arStart);
                    reply.writeInt(arEnd - arStart);
                    reply.setDataPosition(arEnd);
                    Log.i(TAG, "alloc buffer " + width + "x" + height + " fmt=" + format
                            + " stride=" + stride + " usage=0x" + Long.toHexString(usage));
                    return true;
                }
                return super.onTransact(code, data, reply, flags);
            }
        };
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
        String legacy = "/data/alr-app/" + pkg;
        String privateData = System.getenv("ALR_PRIVATE_DATA");
        appInfo.dataDir = privateData != null && pkg.equals(System.getenv("ALR_APP_PKG"))
                ? privateData : legacy;
        appInfo.nativeLibraryDir = legacy + "/lib";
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
        if (pkg.equals(System.getenv("ALR_APP_PKG"))) applySplits(appInfo);
        new File(appInfo.dataDir).mkdirs();
        return appInfo;
    }

    static String[] alrSplitNames() {
        String raw = System.getenv("ALR_SPLIT_NAMES");
        return raw == null || raw.isEmpty() ? null : raw.split(",");
    }

    static void applySplits(ApplicationInfo appInfo) {
        String[] names = alrSplitNames();
        if (names == null) return;
        String[] dirs = new String[names.length];
        for (int i = 0; i < names.length; i++) {
            dirs[i] = "/data/alr-framework/split-" + i + ".apk";
        }
        setField(appInfo, "splitNames", names);
        setField(appInfo, "splitSourceDirs", dirs);
        setField(appInfo, "splitPublicSourceDirs", dirs);
    }

    // DeviceConfig registers observers even for immutable framework settings.
    // There is no settings writer in this runtime, so no notifications arise.
    static Binder makeContentService() throws Exception {
        Class<?> stub = Class.forName("android.content.IContentService$Stub");
        final int register = (Integer) getStatic(stub, "TRANSACTION_registerContentObserver");
        final int unregister = (Integer) getStatic(stub, "TRANSACTION_unregisterContentObserver");
        return new Binder() {
            @Override protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                if (code != register && code != unregister)
                    return super.onTransact(code, data, reply, flags);
                data.enforceInterface("android.content.IContentService");
                if (reply != null) reply.writeNoException();
                return true;
            }
        };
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
        setField(info, "appWidth", FRAME_W);
        setField(info, "appHeight", FRAME_H);
        setField(info, "logicalWidth", FRAME_W);
        setField(info, "logicalHeight", FRAME_H);
        setField(info, "logicalDensityDpi", 160);
        setField(info, "physicalXDpi", 160.0f);
        setField(info, "physicalYDpi", 160.0f);
        setField(info, "rotation", 0);
        setField(info, "state", 2); // STATE_ON
        Class<?> modeCls = Class.forName("android.view.Display$Mode");
        Constructor<?> mc = modeCls.getDeclaredConstructor(int.class, int.class, int.class, float.class);
        mc.setAccessible(true);
        float refresh = 60.0f;
        try {
            String rr = System.getenv("ALR_DISPLAY_REFRESH");
            if (rr != null && !rr.isEmpty()) refresh = Float.parseFloat(rr);
        } catch (Throwable ignored) {}
        Object mode = mc.newInstance(1, FRAME_W, FRAME_H, refresh);
        Class<?> modeArrCls = java.lang.reflect.Array.newInstance(modeCls, 1).getClass();
        Object arr = java.lang.reflect.Array.newInstance(modeCls, 1);
        java.lang.reflect.Array.set(arr, 0, mode);
        setField(info, "supportedModes", arr);
        setField(info, "modeId", 1);
        setField(info, "defaultModeId", 1);
        return info;
    }

    static android.os.storage.StorageVolume makeStorageVolume() throws Exception {
        Class<?> sv = Class.forName("android.os.storage.StorageVolume");
        Object userHandle = Class.forName("android.os.UserHandle")
            .getMethod("getUserHandleForUid", int.class).invoke(null, 0);
        java.io.File path = new java.io.File("/storage/emulated/0");
        java.lang.reflect.Constructor<?> ctor = null;
        for (java.lang.reflect.Constructor<?> c : sv.getDeclaredConstructors()) {
            if (c.getParameterCount() == 14) { ctor = c; break; }
        }
        if (ctor == null) throw new RuntimeException("StorageVolume ctor(14) missing");
        ctor.setAccessible(true);
        return (android.os.storage.StorageVolume) ctor.newInstance(
            "emulated", path, path, "Internal shared storage",
            Boolean.TRUE, Boolean.FALSE, Boolean.TRUE, Boolean.FALSE, Boolean.FALSE,
            -1L, userHandle, null, null, "mounted");
    }

    static final String ALLOCATOR = "android.hardware.graphics.allocator.IAllocator/default";

    // Android 16 ISurfaceComposer queries for the offscreen BufferQueue.
    static Binder makeSurfaceComposer() {
        return new Binder() {
            final String descriptor = "android.gui.ISurfaceComposer";
            { attachInterface(null, descriptor); }
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                if (code == INTERFACE_TRANSACTION) return super.onTransact(code, data, reply, flags);
                if (code != 8 && code != 10 && code != 65) {
                    Log.d(TAG, "unsupported composer transaction " + code);
                    return super.onTransact(code, data, reply, flags);
                }
                data.enforceInterface(descriptor);
                reply.writeNoException();
                if (code == 8) { // getSupportedFrameTimestamps
                    reply.writeInt(0);
                } else if (code == 10) { // getDisplayStats
                    long period = 1_000_000_000L / 60;
                    long now = System.nanoTime();
                    reply.writeInt(1);
                    reply.writeInt(20);
                    reply.writeLong(now - now % period + period);
                    reply.writeLong(period);
                } else { // getMaxAcquiredBufferCount
                    reply.writeInt(4);
                }
                return true;
            }
        };
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 1 && "--graphics-service".equals(args[0])) {
            Class<?> sm = Class.forName("android.os.ServiceManager");
            Method add = sm.getMethod("addService", String.class, IBinder.class);
            // Native clients wait for this service even on hosts without a hint HAL.
            // Let Binder return UNKNOWN_TRANSACTION for unsupported hint operations.
            Binder hints = new Binder();
            hints.attachInterface(null, "android.os.IHintManager");
            add.invoke(null, "performance_hint", hints);
            add.invoke(null, "SurfaceFlingerAIDL", makeSurfaceComposer());
            add.invoke(null, ALLOCATOR, makeAllocatorService());
            Log.i(TAG, "graphics service ready");
            new java.util.concurrent.CountDownLatch(1).await();
            return;
        }
        Log.i(TAG, "MiniRuntime start");
        final String pkg = System.getenv("ALR_APP_PKG");
        final String act = System.getenv("ALR_APP_ACTIVITY");
        final String apk = System.getenv("ALR_APP_APK");
        Log.i(TAG, "pkg=" + pkg + " act=" + act + " apk=" + apk);
        long exitMs = 6000;
        try {
            String es = System.getenv("ALR_EXIT_SECONDS");
            if (es != null && !es.isEmpty()) exitMs = Long.parseLong(es) * 1000L;
        } catch (Throwable ignored) {}
        final long exitMsFinal = exitMs;
        new Thread(() -> {
            File closed = new File("/dev/alr-frames/window.closed");
            boolean interactive = new File("/dev/alr-frames/input.events").isFile();
            long deadline = android.os.SystemClock.elapsedRealtime() + exitMsFinal;
            while (true) {
                long left = deadline - android.os.SystemClock.elapsedRealtime();
                if (left <= 0 || (interactive && closed.exists())) break;
                try { Thread.sleep(interactive ? Math.min(left, 250L) : left); }
                catch (InterruptedException e) { break; }
            }
            Log.i(TAG, "window closed or exit timer fired");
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
                        pi.splitNames = alrSplitNames();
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
                        Bundle meta = new Bundle();
                        String libName = System.getenv("ALR_APP_LIB_NAME");
                        if (libName != null && !libName.isEmpty()) {
                            meta.putString("android.app.lib_name", libName);
                        }
                        String funcName = System.getenv("ALR_APP_FUNC_NAME");
                        if (funcName != null && !funcName.isEmpty()) {
                            meta.putString("android.app.func_name", funcName);
                        }
                        setField(ai, "metaData", meta);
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
            Method check = sm.getMethod("checkService", String.class);
            long deadline = android.os.SystemClock.elapsedRealtime() + 15000;
            while (check.invoke(null, ALLOCATOR) == null) {
                if (android.os.SystemClock.elapsedRealtime() >= deadline)
                    throw new IllegalStateException("graphics service registration timed out");
                Thread.sleep(50);
            }
            add.invoke(null, "content", makeContentService());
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
            Binder userSvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "user txn code=" + code);
                    data.enforceInterface("android.os.IUserManager");
                    reply.writeNoException();
                    if (code == 78 || code == 89 || code == 90 || code == 91 || code == 92
                            || code == 96) {
                        data.readInt();
                        reply.writeInt(1);
                    }
                    return true;
                }
            };
            add.invoke(null, "user", userSvc);
            final android.os.storage.StorageVolume[] volumes = new android.os.storage.StorageVolume[] { makeStorageVolume() };
            int volumeList = (Integer) getStatic(Class.forName("android.os.storage.IStorageManager$Stub"),
                    "TRANSACTION_getVolumeList");
            if (System.getenv("ALR_PRIVATE_DATA") != null) {
                for (String suffix : new String[]{"files", "cache"}) {
                    File dir = new File("/storage/emulated/0/Android/data/" + pkg, suffix);
                    if (!dir.isDirectory() && !dir.mkdirs()) Log.w(TAG, "cannot create " + dir);
                }
            }
            Binder mountSvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "mount txn code=" + code);
                    data.enforceInterface("android.os.storage.IStorageManager");
                    if (code == volumeList) { // getVolumeList(int userId, String callingPackage, int flags)
                        data.readInt();
                        data.readString();
                        data.readInt();
                        reply.writeNoException();
                        reply.writeTypedArray(volumes, 0);
                        return true;
                    }
                    reply.writeNoException();
                    return true;
                }
            };
            add.invoke(null, "mount", mountSvc);
            // There are no posted notifications to cancel in the mini runtime.
            Method notificationName = Class.forName("android.app.INotificationManager$Stub")
                    .getMethod("getDefaultTransactionName", int.class);
            add.invoke(null, "notification", new Binder() {
                { attachInterface(null, "android.app.INotificationManager"); }
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    String name;
                    try {
                        name = (String) notificationName.invoke(null, code);
                    } catch (ReflectiveOperationException e) {
                        return false;
                    }
                    if ("cancelNotificationWithTag".equals(name) || "cancelAllNotifications".equals(name)) {
                        data.enforceInterface("android.app.INotificationManager");
                        if (reply != null) reply.writeNoException();
                        return true;
                    }
                    return super.onTransact(code, data, reply, flags);
                }
            });
            String[] dummyNames = new String[] {
                "activity_task", "window", "netstats", "permissionmgr",
                "input", "input_method", "power", "overlay", "graphicsstats"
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
        config.screenWidthDp = FRAME_W;
        config.screenHeightDp = FRAME_H;
        config.smallestScreenWidthDp = Math.min(FRAME_W, FRAME_H);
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
        scheduleRender();
    }

    static Object findActivity() throws Exception {
        Class<?> atCls = Class.forName("android.app.ActivityThread");
        Object at = atCls.getMethod("currentActivityThread").invoke(null);
        if (at == null) return null;
        Field f = atCls.getDeclaredField("mActivities");
        f.setAccessible(true);
        Object map = f.get(at);
        if (map instanceof java.util.Map) {
            for (Object rec : ((java.util.Map<?, ?>) map).values()) {
                try {
                    Field af = rec.getClass().getDeclaredField("activity");
                    af.setAccessible(true);
                    Object a = af.get(rec);
                    if (a != null) return a;
                } catch (Throwable ignored) {}
            }
        }
        return null;
    }

    /** After the Activity has been launched, render it:
     *  - Java views: measure/layout/draw DecorView into ARGB Bitmap -> frame.png/frame.rgba.
     *  - NativeActivity: create an ImageReader Surface (generic Android BufferQueue/ANativeWindow),
     *    deliver natural surface callbacks, poll frames -> frame.rgba for Wayland presentation. */
    static void scheduleRender() {
        new Thread(() -> {
            try {
                Object activity = null;
                for (int i = 0; i < 100 && activity == null; i++) {
                    Thread.sleep(100);
                    activity = findActivity();
                }
                if (activity == null) {
                    Log.w(TAG, "render: no activity in ActivityThread.mActivities");
                    return;
                }
                if (activity instanceof android.app.NativeActivity) {
                    android.app.NativeActivity nativeActivity = (android.app.NativeActivity) activity;
                    nativeActivity.runOnUiThread(() -> {
                        try {
                            // LaunchActivityItem alone stops at onCreate. Native event
                            // loops need START and RESUME before they process redraws.
                            android.app.Instrumentation instrumentation = new android.app.Instrumentation();
                            instrumentation.callActivityOnStart(nativeActivity);
                            instrumentation.callActivityOnResume(nativeActivity);
                            startNativeSurface(nativeActivity);
                        } catch (Throwable t) {
                            Log.e(TAG, "native lifecycle failed", t);
                        }
                    });
                } else {
                    final Object actObj = activity;
                    android.os.Handler handler = new android.os.Handler(android.os.Looper.getMainLooper());
                    handler.post(() -> {
                        try {
                            renderJavaDecor((android.app.Activity) actObj);
                        } catch (Throwable t) {
                            Log.e(TAG, "render failed", t);
                        }
                    });
                }
            } catch (Throwable t) {
                Log.e(TAG, "render setup failed", t);
            }
        }, "alr-render").start();
    }

    static void renderJavaDecor(android.app.Activity activity) throws Exception {
        View decor = activity.getWindow().getDecorView();
        int w = FRAME_W, h = FRAME_H;
        decor.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        decor.layout(0, 0, w, h);
        Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bmp);
        decor.draw(canvas);
        FileOutputStream fos = new FileOutputStream("/data/alr-framework/frame.png");
        bmp.compress(Bitmap.CompressFormat.PNG, 100, fos);
        fos.close();
        int[] pixels = new int[w * h];
        bmp.getPixels(pixels, 0, w, 0, 0, w, h);
        ByteBuffer raw = ByteBuffer.allocate(w * h * 4);
        for (int px : pixels) {
            raw.put((byte) ((px >> 16) & 0xff));
            raw.put((byte) ((px >> 8) & 0xff));
            raw.put((byte) (px & 0xff));
            raw.put((byte) ((px >>> 24) & 0xff));
        }
        FileOutputStream rfo = new FileOutputStream("/dev/alr-frames/frame.rgba");
        rfo.write(raw.array());
        rfo.close();
        Log.i(TAG, "rendered frame " + w + "x" + h + " view=" + decor.getClass().getName());
    }

    private static final class HeldKey {
        final long downTime;
        final int code;
        int repeat;

        HeldKey(long downTime, int code) {
            this.downTime = downTime;
            this.code = code;
        }
    }

    // Called on the main looper so native completion callbacks return to ART.
    static void startNativeInput(android.app.NativeActivity activity) throws Exception {
        File path = new File("/dev/alr-frames/input.events");
        if (!path.isFile()) return;
        Class<?> queueType = android.view.InputQueue.class;
        final android.view.InputQueue queue = (android.view.InputQueue)
                queueType.getDeclaredConstructor().newInstance();
        Class<?> callbackType = Class.forName("android.view.InputQueue$FinishedInputEventCallback");
        final Method send = queueType.getDeclaredMethod("sendInputEvent", android.view.InputEvent.class,
                Object.class, boolean.class, callbackType);
        send.setAccessible(true);
        final Object callback = java.lang.reflect.Proxy.newProxyInstance(callbackType.getClassLoader(),
                new Class<?>[]{callbackType}, (proxy, method, args) -> {
                    if (method.getName().equals("onFinishedInputEvent")
                            && args[0] instanceof android.view.MotionEvent) {
                        ((android.view.MotionEvent) args[0]).recycle();
                    }
                    return null;
                });
        final RandomAccessFile input = new RandomAccessFile(path, "r");
        final android.os.Handler handler = new android.os.Handler(android.os.Looper.getMainLooper());
        try {
            activity.onInputQueueCreated(queue);
        } catch (RuntimeException | Error failure) {
            input.close();
            throw failure;
        }

        class InputPump implements Runnable {
            final java.util.Map<Integer, HeldKey> down = new java.util.HashMap<>();
            long touchStart = -1;
            boolean cleaned;
            boolean hadFocus;

            int meta(int left, int right, int mask) {
                return down.containsKey(left) || down.containsKey(right) ? mask : 0;
            }

            int modifiers() {
                return meta(42, 54, android.view.KeyEvent.META_SHIFT_ON)
                        | meta(29, 97, android.view.KeyEvent.META_CTRL_ON)
                        | meta(56, 100, android.view.KeyEvent.META_ALT_ON);
            }

            void sendEvent(android.view.InputEvent event) throws Exception {
                send.invoke(queue, event, event, false, callback);
            }

            void releaseHeldKeys() {
                if (down.isEmpty()) return;
                long now = android.os.SystemClock.uptimeMillis();
                java.util.List<Integer> scans = new java.util.ArrayList<>(down.keySet());
                for (int scan : scans) {
                    HeldKey held = down.remove(scan);
                    if (held == null) continue;
                    android.view.KeyEvent up = new android.view.KeyEvent(held.downTime, now,
                            android.view.KeyEvent.ACTION_UP, held.code, 0, modifiers(), -1, scan, 0,
                            android.view.InputDevice.SOURCE_KEYBOARD);
                    try {
                        sendEvent(up);
                    } catch (Throwable t) {
                        Log.w(TAG, "release key failed", t);
                    }
                }
            }

            void cleanup() {
                if (cleaned) return;
                cleaned = true;
                handler.removeCallbacks(this);
                releaseHeldKeys();
                try { input.close(); }
                catch (java.io.IOException e) { Log.w(TAG, "close input stream", e); }
                try { activity.onInputQueueDestroyed(queue); }
                catch (RuntimeException e) { Log.w(TAG, "input queue destroy failed", e); }
            }

            // Only one poll is pending at a time, on the activity main looper.
            public void run() {
                if (cleaned) return;
                try {
                    if (activity.isDestroyed() || activity.isFinishing()) {
                        cleanup();
                        return;
                    }
                    boolean focused = activity.hasWindowFocus();
                    if (focused) {
                        hadFocus = true;
                    } else if (hadFocus) {
                        hadFocus = false;
                        releaseHeldKeys();
                    }
                    long available = input.length() - input.getFilePointer();
                    // Consume complete 6-byte records only, preserving keyboard and touch order.
                    for (int i = 0; i < 64 && available >= 6; ++i, available -= 6) {
                        int kind = input.readUnsignedByte();
                        int action = input.readUnsignedByte();
                        int a = input.readUnsignedShort();
                        int b = input.readUnsignedShort();
                        long now = android.os.SystemClock.uptimeMillis();
                        if (kind == 2) {
                            if (action == android.view.MotionEvent.ACTION_DOWN) touchStart = now;
                            if (touchStart < 0 || action > android.view.MotionEvent.ACTION_CANCEL) continue;
                            android.view.MotionEvent motion = android.view.MotionEvent.obtain(
                                    touchStart, now, action, (float) a, (float) b, 0);
                            motion.setSource(android.view.InputDevice.SOURCE_TOUCHSCREEN);
                            try {
                                sendEvent(motion);
                            } catch (Throwable t) {
                                try { motion.recycle(); } catch (Throwable ignored) {}
                                throw t;
                            }
                            if (action == android.view.MotionEvent.ACTION_UP
                                    || action == android.view.MotionEvent.ACTION_CANCEL) touchStart = -1;
                            continue;
                        }
                        if (kind != 1 || action > 1) continue;
                        int scan = a, code = b;
                        boolean pressed = action == android.view.KeyEvent.ACTION_DOWN;
                        long start;
                        int repeat;
                        if (pressed) {
                            HeldKey held = down.get(scan);
                            if (held != null) {
                                start = held.downTime;
                                repeat = ++held.repeat;
                            } else {
                                start = now;
                                repeat = 0;
                                down.put(scan, new HeldKey(now, code));
                            }
                        } else {
                            HeldKey held = down.remove(scan);
                            start = held != null ? held.downTime : now;
                            repeat = 0;
                        }
                        int modifiers = modifiers();
                        android.view.KeyEvent key = new android.view.KeyEvent(start, now,
                                pressed ? android.view.KeyEvent.ACTION_DOWN
                                        : android.view.KeyEvent.ACTION_UP,
                                code, repeat, modifiers, -1, scan, 0,
                                android.view.InputDevice.SOURCE_KEYBOARD);
                        sendEvent(key);
                    }
                    if (!handler.postDelayed(this, 8)) cleanup();
                } catch (Throwable e) {
                    Log.e(TAG, "input delivery failed", e);
                    cleanup();
                }
            }
        }

        InputPump pump = new InputPump();
        if (!handler.post(pump)) {
            pump.cleanup();
            throw new IllegalStateException("failed to schedule input delivery");
        }
        Log.i(TAG, "native input queue ready");
    }

    // ImageReader native callbacks hold only a weak reference. Keep the
    // consumer alive for this single-activity runtime process.
    private static volatile ImageReader activeNativeReader;

    static void startNativeSurface(android.app.NativeActivity activity) throws Exception {
        // Wait until NativeActivity has stored its native handle (loadNativeCode done).
        long handle = 0;
        Class<?> nac = android.app.NativeActivity.class;
        Field hf = null;
        try { hf = nac.getDeclaredField("mNativeHandle"); hf.setAccessible(true); } catch (Throwable ignored) {}
        for (int i = 0; i < 100; i++) {
            if (hf != null) {
                Object v = hf.get(activity);
                if (v instanceof Long) handle = (Long) v;
            }
            if (handle != 0) break;
            Thread.sleep(50);
        }
        Log.i(TAG, "native surface: handle=" + handle);
        final ImageReader reader = ImageReader.newInstance(FRAME_W, FRAME_H, android.graphics.PixelFormat.RGBA_8888, 4);
        activeNativeReader = reader;
        final Surface surface = reader.getSurface();
        final android.graphics.Rect frame = new android.graphics.Rect(0, 0, FRAME_W, FRAME_H);
        SurfaceHolder holder = (SurfaceHolder) java.lang.reflect.Proxy.newProxyInstance(
            SurfaceHolder.class.getClassLoader(), new Class<?>[] { SurfaceHolder.class },
            (p, m, a) -> {
                switch (m.getName()) {
                    case "getSurface": return surface;
                    case "isCreating": return Boolean.FALSE;
                    case "getSurfaceFrame": return frame;
                    default: return null;
                }
            });
        Log.i(TAG, "native surface: delivering surfaceCreated/Changed");
        try { startNativeInput(activity); }
        catch (Exception e) { Log.e(TAG, "input initialization failed", e); }
        // Publish immediately on image availability. A dedicated looper keeps
        // disk I/O out of the activity and acquireLatestImage drops stale frames.
        android.os.HandlerThread frames = new android.os.HandlerThread("alr-native-frames");
        frames.start();
        reader.setOnImageAvailableListener(new ImageReader.OnImageAvailableListener() {
            final boolean discard = "discard".equals(System.getenv("ALR_FRAME_SINK"));
            final boolean trace = System.getenv("ALR_FRAME_TRACE") != null;
            final boolean statsEnabled = System.getenv("ALR_FRAME_STATS") != null;
            FileOutputStream traceOut;
            int count;
            byte[] out = null;
            @Override public void onImageAvailable(ImageReader reader) {
                Image img = null;
                try {
                    img = reader.acquireLatestImage();
                    if (img != null) {
                        if (!discard) {
                            Image.Plane plane = img.getPlanes()[0];
                            ByteBuffer buf = plane.getBuffer();
                            int rowStride = plane.getRowStride();
                            int pixelStride = plane.getPixelStride();
                            String path = "/dev/alr-frames/frame.rgba";
                            int bytesWide = FRAME_W * 4;
                            if (img.getWidth() == FRAME_W && img.getHeight() == FRAME_H
                                    && pixelStride == 4 && rowStride == bytesWide) {
                                // Contiguous plane: stream the direct buffer to the file
                                // without copying through a Java array.
                                ByteBuffer direct = buf.duplicate();
                                direct.position(0);
                                direct.limit(bytesWide * FRAME_H);
                                try (FileOutputStream rfo = new FileOutputStream(path + ".tmp");
                                     java.nio.channels.FileChannel ch = rfo.getChannel()) {
                                    while (direct.hasRemaining()) ch.write(direct);
                                }
                            } else {
                                if (out == null) out = new byte[FRAME_W * FRAME_H * 4];
                                int pos = 0;
                                if (img.getWidth() == FRAME_W && img.getHeight() == FRAME_H
                                        && pixelStride == 4) {
                                    for (int y = 0; y < FRAME_H; ++y) {
                                        buf.position(y * rowStride);
                                        buf.get(out, y * bytesWide, bytesWide);
                                    }
                                } else for (int y = 0; y < FRAME_H; y++) {
                                    int row = (y * img.getHeight() / FRAME_H) * rowStride;
                                    for (int x = 0; x < FRAME_W; x++) {
                                        int i = row + (x * img.getWidth() / FRAME_W) * pixelStride;
                                        out[pos++] = buf.get(i);
                                        out[pos++] = buf.get(i + 1);
                                        out[pos++] = buf.get(i + 2);
                                        out[pos++] = (pixelStride > 3 && i + 3 < buf.limit()) ? buf.get(i + 3) : (byte) 0xff;
                                    }
                                }
                                try (FileOutputStream rfo = new FileOutputStream(path + ".tmp")) {
                                    rfo.write(out);
                                }
                            }
                            android.system.Os.rename(path + ".tmp", path);
                        }
                        if (trace) {
                            try {
                                if (traceOut == null)
                                    traceOut = new FileOutputStream("/dev/alr-frames/frame.trace", false);
                                long ts = System.nanoTime();
                                byte[] tb = new byte[8];
                                for (int k = 0; k < 8; k++) tb[k] = (byte)(ts >>> (56 - 8 * k));
                                traceOut.write(tb);
                            } catch (Throwable ignored) {}
                        }
                        ++count;
                        if (statsEnabled && count % 10 == 0) {
                            long now = android.os.SystemClock.elapsedRealtime();
                            try (FileOutputStream stats = new FileOutputStream("/dev/alr-frames/frame.stats")) {
                                stats.write((count + " " + now + "\n").getBytes("UTF-8"));
                            } catch (Throwable ignored) {}
                        }
                        if (count == 1 || count % 30 == 0) {
                            Log.i(TAG, "rendered frame " + FRAME_W + "x" + FRAME_H + " view=NativeActivity(ImageReader) frames=" + count + " t=" + android.os.SystemClock.elapsedRealtime());
                        }
                    }
                } catch (Throwable t) {
                    if (count == 0) Log.w(TAG, "native frame publication: " + t);
                } finally {
                    if (img != null) try { img.close(); } catch (Throwable ignored) {}
                }
            }
        }, new android.os.Handler(frames.getLooper()));
        activity.surfaceCreated(holder);
        activity.surfaceChanged(holder, android.graphics.PixelFormat.RGBA_8888, FRAME_W, FRAME_H);
        try {
            java.lang.reflect.Method focus = nac.getMethod("onWindowFocusChanged", boolean.class);
            focus.invoke(activity, true);
        } catch (Throwable ignored) {}

    }
}
