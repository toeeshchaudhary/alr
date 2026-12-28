package alr;

import android.content.ComponentName;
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
    static final float DISPLAY_REFRESH = displayRefresh();
    private static float displayRefresh() {
        String value = System.getenv("ALR_DISPLAY_REFRESH");
        if (value != null) {
            try {
                float hz = Float.parseFloat(value);
                if (hz >= 1 && hz <= 1000) return hz;
            } catch (NumberFormatException ignored) {}
        }
        return 60.0f;
    }
    /** Frame size; Rotation swaps the two. */
    static volatile int frameW = dimension("ALR_FRAME_WIDTH", 800), frameH = dimension("ALR_FRAME_HEIGHT", 600);
    /** Screen density: ALR_FRAME_DENSITY, else what makes a portrait frame a 360 dp wide phone, 160 otherwise. */
    private static final int DENSITY = dimension("ALR_FRAME_DENSITY",
            frameH > frameW ? Math.max(160, frameW * 160 / 360) : 160);

    private static int dimension(String name, int fallback) {
        try {
            int value = Integer.parseInt(System.getenv(name));
            if (value >= 240 && value <= 2048) return value;
        } catch (NumberFormatException ignored) {}
        return fallback;
    }

    private static final String TAG = "ALRMini";

    // The GMS-compatible provider is staged as a real APK. Package metadata
    // and signing information come from PackageManager.getPackageArchiveInfo;
    // The manager sets a per-launch path after authentication.
    static final String GMS_PACKAGE = "com.google.android.gms";
    static final String GMS_DIR = System.getenv("ALR_MICROG_DIR");
    static final String MICROG_APK = GMS_DIR + "/microg.apk";
    static final java.util.concurrent.CountDownLatch HOST_BOUND = new java.util.concurrent.CountDownLatch(1);
    static final int GMS_UID = 10001; // dedicated service uid
    static final String FRAMEWORK_PACKAGE = "android";
    static final int FRAMEWORK_UID = 1000;
    /** The sandbox's one kernel uid: what binder reports as the caller across processes. */
    static final int KERNEL_UID = 0;

    static boolean microgStaged() {
        return GMS_DIR != null && GMS_DIR.startsWith("/data/alr-framework/gms-");
    }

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
            case 0x38: case 0x23: case 0x32315659: return 1; // R_8; YCBCR_420_888 and YV12: per luma sample
            case 0x36: return 2; // YCBCR_P010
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
                    // 4:2:0 video, laid out by mapper_alr.c: chroma after luma, half as many rows.
                    boolean yuv = format == 0x23 || format == 0x36 || format == 0x32315659;
                    int stride = yuv ? (width + 31) & ~31 : width;
                    long bytes = (long) stride * (yuv ? height + (height + 1L) / 2 : height);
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
                            fd = FrameFile.open(width, height, format, layerCount);
                            if (fd == null) fd = android.system.Os.memfd_create("alr-gralloc", 0);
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

    static Object makeProviderInfoList(java.util.List<ProviderInfo> providers) throws Exception {
        Class<?> c = Class.forName("android.content.pm.ProviderInfoList");
        Constructor<?> ctor = c.getDeclaredConstructor(java.util.List.class);
        ctor.setAccessible(true);
        return ctor.newInstance(new java.util.ArrayList<ProviderInfo>(providers));
    }

    static Object makeActivityWindowInfo() throws Exception {
        Class<?> c = Class.forName("android.window.ActivityWindowInfo");
        return c.getConstructor().newInstance();
    }

    private static volatile Bundle hostedMetadata;
    private static volatile int hostedAppTheme;
    /** The manifest's network policy: cleartext flag and networkSecurityConfig resource. */
    private static volatile int hostedManifestFlags;
    private static volatile int hostedNetworkConfig;
    /** Manifest activities of the hosted app by class name (for in-app startActivity). */
    static final java.util.Map<String, ActivityInfo> hostedActivities =
            new java.util.concurrent.ConcurrentHashMap<>();
    // Launch context captured at bind time so later startActivity() calls can reuse it.
    static volatile Object launchProxy;
    private static volatile Class<?> launchProxyCls;
    private static volatile ApplicationInfo launchAppInfo;
    private static volatile Configuration launchConfig;
    private static volatile String launchPkg;
    private static volatile android.os.Handler main;

    static android.os.Handler mainHandler() {
        if (main == null) main = new SystemStubs.RuntimeHandler(android.os.Looper.getMainLooper());
        return main;
    }
    /** Manifest providers of every hosted package, keyed "package/class" (served to PackageManager.getProviderInfo). */
    /** Those whose authority belongs to another one: only found by their class. */
    private static final java.util.Map<String, ProviderInfo> shadowedProviders = new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.Map<String, ProviderInfo> hostedProviders =
            new java.util.concurrent.ConcurrentHashMap<>();
    /** The app's providers that belong in its other processes. */
    private static final java.util.List<ProviderInfo> sideProviders = new java.util.concurrent.CopyOnWriteArrayList<>();
    /** The manifest's application entry: name and icon. */
    private static volatile ApplicationInfo hostedLook;
    /** The process the manifest names for the app as a whole. */
    static volatile String hostedProcess;
    /** Manifest services / receivers of the hosted app by class name (PackageManager.getServiceInfo / getReceiverInfo).
     *  Firebase's ComponentDiscovery, WorkManager, FCM and friends read their own components' meta-data. */
    static final java.util.Map<String, android.content.pm.ServiceInfo> hostedServices =
            new java.util.concurrent.ConcurrentHashMap<>();
    static final java.util.Map<String, ActivityInfo> hostedReceivers =
            new java.util.concurrent.ConcurrentHashMap<>();

    /** The hosted app's uid as the asker sees it: its own uid inside the app process, and the uid binder
     *  reports for it (one kernel uid for the whole sandbox) in any other process. */
    static int hostedUid() {
        int me = android.os.Process.myUid();
        return me == GMS_UID || !ServiceBinding.appCaller() ? KERNEL_UID : me;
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
        appInfo.uid = hostedUid();
        // Android behaves differently for apps written for older versions, so this has to be the app's own.
        String sdk = pkg.equals(System.getenv("ALR_APP_PKG")) ? System.getenv("ALR_APP_TARGET_SDK") : null;
        appInfo.targetSdkVersion = sdk != null ? Integer.parseInt(sdk) : 36;
        appInfo.minSdkVersion = Math.min(24, appInfo.targetSdkVersion);
        appInfo.compileSdkVersion = 36;
        appInfo.enabled = true;
        // Libraries are always unpacked, whatever the app asked for; Qt goes by this to find its own.
        appInfo.flags = ApplicationInfo.FLAG_HAS_CODE | ApplicationInfo.FLAG_EXTRACT_NATIVE_LIBS;
        // Apps targeting API < 28 style libraries (YouTube still references org.apache.http.*) expect
        // the legacy Apache HTTP jar via <uses-library>; it is optional and harmless when unused.
        // LoadedApk.makePaths only takes shared-library entries ending in ".apk", so expose the jar under
        // that name (it is just a zip with classes.dex).
        try {
            File jar = new File("/system/framework/org.apache.http.legacy.jar");
            File copy = new File("/data/alr-framework/org.apache.http.legacy.apk");
            if (jar.isFile() && (copy.isFile() || copy.getParentFile().isDirectory())) {
                if (!copy.isFile() || copy.length() != jar.length())
                    java.nio.file.Files.copy(jar.toPath(), copy.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
                copy.setReadOnly(); // ART refuses writable dex files in app processes
                appInfo.sharedLibraryFiles = new String[] { copy.getPath() };
            }
        } catch (Throwable t) { Log.w(TAG, "legacy http library unavailable: " + t); }
        setField(appInfo, "versionCode", 1);
        setField(appInfo, "versionName", "1.0");
        if (pkg.equals(System.getenv("ALR_APP_PKG"))) {
            Bundle metadata = hostedMetadata;
            if (metadata != null) appInfo.metaData = new Bundle(metadata);
            appInfo.flags |= hostedManifestFlags;
            if (hostedNetworkConfig != 0) setField(appInfo, "networkSecurityConfigRes", hostedNetworkConfig);
            ApplicationInfo look = hostedLook;
            if (look != null) {
                appInfo.labelRes = look.labelRes;
                appInfo.nonLocalizedLabel = look.nonLocalizedLabel;
                appInfo.icon = look.icon;
                appInfo.logo = look.logo;
                appInfo.banner = look.banner;
                appInfo.descriptionRes = look.descriptionRes;
            }
            applySplits(appInfo);
            appInfo.className = System.getenv("ALR_APPLICATION_CLASS");
            appInfo.appComponentFactory = System.getenv("ALR_COMPONENT_FACTORY");
        }
        new File(appInfo.dataDir).mkdirs();
        if (pkg.equals(System.getenv("ALR_APP_PKG"))) KeyStoreProvider.install(new File(appInfo.dataDir));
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
            dirs[i] = "/data/alr-framework/split_" + names[i] + ".apk";
        }
        setField(appInfo, "splitNames", names);
        setField(appInfo, "splitSourceDirs", dirs);
        setField(appInfo, "splitPublicSourceDirs", dirs);
    }

    // Resolve the PackageManager and parsed microg archive lazily once a
    // context exists. Only successful resolutions are cached: early boot with
    // no context must retry rather than remember null and hide the staged APK.
    private static volatile android.content.pm.PackageManager archivePackageManager;
    private static volatile PackageInfo microgPackageInfo;

    static android.content.pm.PackageManager packageManagerForArchive() {
        android.content.pm.PackageManager pm = archivePackageManager;
        if (pm != null) return pm;
        try {
            Class<?> at = Class.forName("android.app.ActivityThread");
            Object thread = at.getMethod("currentActivityThread").invoke(null);
            if (thread == null) return null;
            android.content.Context context = null;
            try {
                Object app = at.getMethod("currentApplication").invoke(null);
                if (app instanceof android.content.Context) context = (android.content.Context) app;
            } catch (Throwable ignored) {}
            if (context == null) {
                try {
                    Object system = at.getMethod("getSystemContext").invoke(thread);
                    if (system instanceof android.content.Context) {
                        context = (android.content.Context) system;
                    }
                } catch (Throwable ignored) {}
            }
            if (context == null) return null;
            pm = context.getPackageManager();
            if (pm != null) archivePackageManager = pm;
            return pm;
        } catch (Throwable t) {
            return null;
        }
    }

    // ---- Published content providers ----------------------------------------------------------------
    // Processes install their manifest providers and publish them to the activity manager; any other
    // process resolves an authority through getContentProvider. This is the AMS role for providers.
    private static final java.util.Map<String, Object> publishedProviders = new java.util.concurrent.ConcurrentHashMap<>();

    @SuppressWarnings("unchecked")
    static void recordPublishedProviders(Parcel data) {
        try {
            Class<?> holderC = Class.forName("android.app.ContentProviderHolder");
            data.readStrongBinder(); // caller IApplicationThread
            java.util.List<Object> holders = (java.util.List<Object>) data.createTypedArrayList(
                    (android.os.Parcelable.Creator<Object>) holderC.getField("CREATOR").get(null));
            if (holders == null) return;
            for (Object h : holders) {
                ProviderInfo info = (ProviderInfo) holderC.getField("info").get(h);
                if (info == null || info.authority == null) continue;
                for (String authority : info.authority.split(";")) {
                    publishedProviders.put(authority, h);
                    Log.i(TAG, "provider published: " + authority + " (" + info.name + ")");
                }
            }
        } catch (Throwable t) {
            Log.w(TAG, "publishContentProviders failed: " + t);
        }
    }

    /** Serve `authority` with a provider of ours, as if `pkg` had it. */
    static void publishProvider(String authority, String pkg, android.content.ContentProvider provider) throws Exception {
        ProviderInfo info = new ProviderInfo();
        info.authority = authority;
        info.name = provider.getClass().getName();
        info.packageName = pkg;
        info.exported = info.enabled = info.grantUriPermissions = true;
        info.applicationInfo = makeAppInfo(pkg, "/system/framework/framework-res.apk");
        provider.attachInfo(Packages.context(), info);
        Constructor<?> c = Class.forName("android.app.ContentProviderHolder").getDeclaredConstructor(ProviderInfo.class);
        c.setAccessible(true);
        Object holder = c.newInstance(info);
        setField(holder, "provider", android.content.ContentProvider.class.getMethod("getIContentProvider").invoke(provider));
        publishedProviders.put(authority, holder);
    }

    /** The holder a process published for `authority`, waiting briefly for a provider host still starting. */
    static Object publishedProviderHolder(String authority, long waitMs) {
        long deadline = android.os.SystemClock.elapsedRealtime() + waitMs;
        while (true) {
            Object h = authority == null ? null : publishedProviders.get(authority);
            if (h != null || android.os.SystemClock.elapsedRealtime() >= deadline) return h;
            try { Thread.sleep(100); } catch (InterruptedException e) { return null; }
        }
    }

    /** A provider the calling process hosts itself but has not published yet: a holder without a binder, which tells
     *  it to use its own instance. Waiting for it would keep the caller from ever publishing it. */
    private static Object callersOwnProvider(String authority) throws Exception {
        String process = ServiceBinding.sideProcess();
        if (process == null && Binder.getCallingPid() == android.os.Process.myPid()) process = hostedProcess;
        if (process == null || authority == null) return null;
        for (ProviderInfo p : hostedProviders.values()) {
            if (!process.equals(p.processName) || !java.util.Arrays.asList(p.authority.split(";")).contains(authority)) continue;
            Constructor<?> c = Class.forName("android.app.ContentProviderHolder").getDeclaredConstructor(ProviderInfo.class);
            c.setAccessible(true);
            Object holder = c.newInstance(p);
            setField(holder, "mLocal", true);
            setField(holder, "noReleaseNeeded", true);
            return holder;
        }
        return null;
    }

    /** The app's provider for this authority when it belongs in a process other than the main one. */
    private static ProviderInfo sideProvider(String authority) {
        if (authority != null) for (ProviderInfo p : sideProviders)
            if (java.util.Arrays.asList(p.authority.split(";")).contains(authority)) return p;
        return null;
    }

    /** True if some staged package declares this authority (so a publisher is worth waiting for). */
    static boolean declaredProviderAuthority(String authority) {
        PackageInfo gms = gmsPackageInfo();
        if (gms == null || gms.providers == null || authority == null) return false;
        for (ProviderInfo p : gms.providers)
            if (p != null && p.authority != null && java.util.Arrays.asList(p.authority.split(";")).contains(authority)) return true;
        return false;
    }

    /** Resolve GMS metadata and signatures from the staged microg.apk archive. */
    static PackageInfo gmsPackageInfo() {
        if (!microgStaged()) return null;
        PackageInfo cached = microgPackageInfo;
        if (cached != null) return cached;
        synchronized (MiniRuntime.class) {
            cached = microgPackageInfo;
            if (cached != null) return cached;
            android.content.pm.PackageManager pm = packageManagerForArchive();
            if (pm == null) return null;
            try {
                int flags = android.content.pm.PackageManager.GET_SERVICES
                        | android.content.pm.PackageManager.GET_RECEIVERS
                        | android.content.pm.PackageManager.GET_META_DATA
                        | android.content.pm.PackageManager.GET_SIGNING_CERTIFICATES
                        | android.content.pm.PackageManager.GET_SIGNATURES
                        | android.content.pm.PackageManager.GET_PERMISSIONS
                        | android.content.pm.PackageManager.GET_PROVIDERS;
                PackageInfo parsed = pm.getPackageArchiveInfo(MICROG_APK, flags);
                if (parsed == null) return null;
                if (!GMS_PACKAGE.equals(parsed.packageName)) return null;
                ApplicationInfo appInfo = parsed.applicationInfo;
                if (appInfo == null) return null;
                appInfo.uid = GMS_UID;
                appInfo.flags |= ApplicationInfo.FLAG_INSTALLED;
                appInfo.sourceDir = appInfo.publicSourceDir = MICROG_APK;
                appInfo.dataDir = GMS_DIR + "/data";
                appInfo.nativeLibraryDir = GMS_DIR + "/lib";
                setField(appInfo,"credentialProtectedDataDir",appInfo.dataDir);
                setField(appInfo,"deviceProtectedDataDir",appInfo.dataDir);
                if (android.os.Process.myUid() == GMS_UID) KeyStoreProvider.install(new File(appInfo.dataDir));
                if (parsed.services != null) for (android.content.pm.ServiceInfo service : parsed.services)
                    service.applicationInfo = appInfo;
                if (parsed.receivers != null) for (ActivityInfo receiver : parsed.receivers)
                    if (receiver != null) receiver.applicationInfo = appInfo;
                if (parsed.providers != null) for (ProviderInfo provider : parsed.providers)
                    if (provider != null) provider.applicationInfo = appInfo;
                spoofGoogleSignature(parsed);
                microgPackageInfo = parsed;
                return parsed;
            } catch (Throwable t) {
                Log.w(TAG, "microG archive metadata unavailable: " + t);
                return null;
            }
        }
    }

    // ---- Connectivity service ---------------------------------------------------------------------
    // The sandbox shares the host network (or has none); either way apps decide "online / offline" from
    // ConnectivityManager. Report one connected, validated, unmetered network and answer the AIDL
    // generically from the interface's own signatures. ALR_OFFLINE=1 reports no network instead.
    static Object newNetwork() throws Exception {
        return Class.forName("android.net.Network").getConstructor(int.class).newInstance(100);
    }

    static Object newNetworkCapabilities() throws Exception {
        Class<?> c = Class.forName("android.net.NetworkCapabilities");
        Object nc = c.getConstructor().newInstance();
        Method addCap = c.getMethod("addCapability", int.class);
        for (int cap : new int[] { 12, 13, 14, 11, 15, 16, 18, 19, 20, 21 }) // INTERNET, NOT_RESTRICTED, TRUSTED,
            addCap.invoke(nc, cap);                                          // NOT_METERED, NOT_VPN, VALIDATED, ...
        c.getMethod("addTransportType", int.class).invoke(nc, 1);            // TRANSPORT_WIFI
        try { c.getMethod("setLinkDownstreamBandwidthKbps", int.class).invoke(nc, 200000); } catch (Throwable ignored) {}
        try { c.getMethod("setLinkUpstreamBandwidthKbps", int.class).invoke(nc, 100000); } catch (Throwable ignored) {}
        return nc;
    }

    static Object newLinkProperties() throws Exception {
        Class<?> c = Class.forName("android.net.LinkProperties");
        Object lp = c.getConstructor().newInstance();
        try { c.getMethod("setInterfaceName", String.class).invoke(lp, "wlan0"); } catch (Throwable ignored) {}
        return lp;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static Object newNetworkInfo() throws Exception {
        Class<?> c = Class.forName("android.net.NetworkInfo");
        Object ni = c.getConstructor(int.class, int.class, String.class, String.class).newInstance(1, 0, "WIFI", "");
        Class<?> ds = Class.forName("android.net.NetworkInfo$DetailedState");
        c.getMethod("setDetailedState", ds, String.class, String.class)
                .invoke(ni, Enum.valueOf((Class) ds, "CONNECTED"), null, null);
        try { c.getMethod("setIsAvailable", boolean.class).invoke(ni, true); } catch (Throwable ignored) {}
        return ni;
    }

    /** Read one AIDL argument of the given Java type, or throw if the type is not understood. */
    static Object readAidlArg(Parcel data, Class<?> t) throws Exception {
        if (t == int.class || t == short.class || t == byte.class) return data.readInt();
        if (t == long.class) return data.readLong();
        if (t == boolean.class) return data.readInt() != 0;
        if (t == float.class) return data.readFloat();
        if (t == double.class) return data.readDouble();
        if (t == String.class) return data.readString();
        if (t == IBinder.class) return data.readStrongBinder();
        if (t == int[].class) return data.createIntArray();
        if (t == String[].class) return data.createStringArray();
        if (android.os.IInterface.class.isAssignableFrom(t)) {
            IBinder b = data.readStrongBinder();
            if (b == null) return null;
            Class<?> st = Class.forName(t.getName() + "$Stub");
            return st.getMethod("asInterface", IBinder.class).invoke(null, b);
        }
        if (android.os.Parcelable.class.isAssignableFrom(t)) {
            Object creator = t.getField("CREATOR").get(null);
            return data.readTypedObject((android.os.Parcelable.Creator<?>) creator);
        }
        throw new IllegalArgumentException("unsupported AIDL type " + t.getName());
    }

    static void announceNetwork(final Object callback) {
        new Thread(() -> {
            try {
                Thread.sleep(300);
                Object net = newNetwork(), nc = newNetworkCapabilities(), lp = newLinkProperties();
                for (String name : new String[] { "onAvailable", "onCapabilitiesChanged", "onLinkPropertiesChanged" }) {
                    for (Method m : callback.getClass().getMethods()) {
                        if (!m.getName().equals(name)) continue;
                        Class<?>[] pt = m.getParameterTypes();
                        Object[] args = new Object[pt.length];
                        for (int i = 0; i < pt.length; i++) {
                            String n = pt[i].getName();
                            if (n.equals("android.net.Network")) args[i] = net;
                            else if (n.equals("android.net.NetworkCapabilities")) args[i] = nc;
                            else if (n.equals("android.net.LinkProperties")) args[i] = lp;
                            else if (pt[i] == boolean.class) args[i] = false;
                            else if (pt[i] == int.class) args[i] = 0;
                            else if (pt[i] == long.class) args[i] = 0L;
                            else args[i] = null;
                        }
                        try { m.invoke(callback, args); Log.i(TAG, "connectivity callback " + name + " delivered"); }
                        catch (Throwable t) { Log.w(TAG, "connectivity callback " + name + " failed: " + t); }
                        break;
                    }
                }
            } catch (Throwable t) { Log.w(TAG, "announceNetwork: " + t); }
        }, "alr-net-announce").start();
    }

    private static final java.util.concurrent.atomic.AtomicInteger networkRequestId =
            new java.util.concurrent.atomic.AtomicInteger(1);

    /** The request the service files for a callback. Its id is unique: ConnectivityManager keys its
     *  callbacks by request, and without one a callback can never be unregistered. */
    private static Object newNetworkRequest(String method, Object[] args) throws Exception {
        Class<?> capsClass = Class.forName("android.net.NetworkCapabilities");
        Object caps = null;
        for (Object a : args) if (capsClass.isInstance(a)) { caps = a; break; }
        if (caps == null) caps = capsClass.getConstructor().newInstance();
        Class<?> type = Class.forName("android.net.NetworkRequest$Type");
        Object kind = null;
        for (Object t : type.getEnumConstants())
            if (t.toString().equals(method.startsWith("request") ? "REQUEST" : "LISTEN")) kind = t;
        Constructor<?> c = Class.forName("android.net.NetworkRequest")
                .getDeclaredConstructor(capsClass, int.class, int.class, type);
        c.setAccessible(true);
        return c.newInstance(caps, -1 /* TYPE_NONE */, networkRequestId.getAndIncrement(), kind);
    }

    static Binder makeConnectivityService() throws Exception {
        final Class<?> iface = Class.forName("android.net.IConnectivityManager");
        final Class<?> stub = Class.forName("android.net.IConnectivityManager$Stub");
        final java.util.Map<Integer, Method> byCode = new java.util.HashMap<>();
        for (Method m : iface.getDeclaredMethods()) {
            try { byCode.put((Integer) getStatic(stub, "TRANSACTION_" + m.getName()), m); }
            catch (Throwable ignored) {}
        }
        final boolean offline = "1".equals(System.getenv("ALR_OFFLINE"));
        final Object network = newNetwork(), caps = newNetworkCapabilities(), link = newLinkProperties(),
                info = newNetworkInfo();
        Log.i(TAG, "connectivity service: " + byCode.size() + " methods, " + (offline ? "offline" : "online"));
        return new SystemStubs.ServiceBinder() {
            @Override
            boolean answer(int code, Parcel data, Parcel reply, int flags) {
                Method m = byCode.get(code);
                String name = m == null ? "?" + code : m.getName();
                try {
                    if (m == null) { if (reply != null) reply.writeNoException(); return true; }
                    data.enforceInterface("android.net.IConnectivityManager");
                    Class<?>[] pt = m.getParameterTypes();
                    Object[] args = new Object[pt.length];
                    boolean parsed = true;
                    for (int i = 0; i < pt.length; i++) {
                        try { args[i] = readAidlArg(data, pt[i]); }
                        catch (Throwable t) { Log.w(TAG, "connectivity " + name + " arg " + i + ": " + t); parsed = false; break; }
                    }
                    Log.i(TAG, "connectivity " + name + (parsed ? "" : " (args unparsed)"));
                    if (parsed && !offline && name.matches("(registerNetworkCallback|requestNetwork|listenForNetwork"
                            + "|registerDefaultNetworkCallback|registerSystemDefaultNetworkCallback"
                            + "|registerBestMatchingNetworkCallback)")) {
                        for (int i = 0; i < pt.length; i++)
                            if (pt[i].getName().equals("android.net.INetworkCallback") && args[i] != null)
                                announceNetwork(args[i]);
                    }
                    if (reply == null) return true;
                    reply.writeNoException();
                    Class<?> rt = m.getReturnType();
                    if (rt == void.class) return true;
                    if (rt == boolean.class) {
                        boolean v = false;
                        if (!offline && (name.equals("isNetworkSupported") || name.equals("isActiveNetworkMetered") && false))
                            v = true;
                        reply.writeInt(v ? 1 : 0);
                    } else if (rt == int.class) {
                        reply.writeInt(name.equals("getRestrictBackgroundStatus") ? 1 : 0);
                    } else if (rt == long.class) reply.writeLong(0);
                    else if (rt == String.class) reply.writeString(null);
                    else if (rt.getName().equals("android.net.Network")) reply.writeTypedObject(offline ? null : (android.os.Parcelable) network, 0);
                    else if (rt.getName().equals("android.net.NetworkInfo")) reply.writeTypedObject(offline ? null : (android.os.Parcelable) info, 0);
                    else if (rt.getName().equals("android.net.NetworkCapabilities")) reply.writeTypedObject(offline ? null : (android.os.Parcelable) caps, 0);
                    else if (rt.getName().equals("android.net.LinkProperties")) reply.writeTypedObject(offline ? null : (android.os.Parcelable) link, 0);
                    else if (rt.getTypeName().equals("android.net.Network[]")) reply.writeTypedArray(offline ? new android.os.Parcelable[0] : new android.os.Parcelable[] { (android.os.Parcelable) network }, 0);
                    else if (rt.getTypeName().equals("android.net.NetworkInfo[]")) reply.writeTypedArray(offline ? new android.os.Parcelable[0] : new android.os.Parcelable[] { (android.os.Parcelable) info }, 0);
                    else if (android.os.Parcelable.class.isAssignableFrom(rt)) {
                        // e.g. requestNetwork/listenForNetwork return the NetworkRequest they were given
                        Object echo = null;
                        for (Object a : args) if (a != null && rt.isInstance(a)) { echo = a; break; }
                        if (rt.getName().equals("android.net.NetworkRequest"))
                            echo = newNetworkRequest(name, args);
                        reply.writeTypedObject((android.os.Parcelable) echo, 0);
                    } else if (rt.isArray()) reply.writeInt(-1);
                    else reply.writeInt(0);
                } catch (Throwable t) {
                    Log.w(TAG, "connectivity " + name + " failed: " + t);
                    if (reply != null) reply.writeNoException();
                }
                return true;
            }
        };
    }

    // ---- Signature spoofing (what microG requires of the OS) ------------------------------------
    // Google's Play Services client library only trusts com.google.android.gms (and the Play
    // Store) if the package carries Google's signing certificate. microG signs with its own key and
    // relies on the OS to report Google's certificate instead ("signature spoofing"). The
    // certificate is public and ships inside the microG APK's resources; only bytes whose SHA-1
    // equals Google's pinned GMS fingerprint are accepted. ALR_GMS_SPOOF=0 disables the spoof.
    static final String GOOGLE_GMS_CERT_SHA1 = "38918a453d07199354f8b19af05ec6562ced5788";
    static final String VENDING_PACKAGE = "com.android.vending";
    private static volatile android.content.pm.Signature googleSignature;

    static android.content.pm.Signature googleSignature() {
        android.content.pm.Signature cached = googleSignature;
        if (cached != null || "0".equals(System.getenv("ALR_GMS_SPOOF"))) return cached;
        synchronized (MiniRuntime.class) {
            if (googleSignature != null) return googleSignature;
            try (java.util.zip.ZipFile zip = new java.util.zip.ZipFile(MICROG_APK)) {
                java.util.zip.ZipEntry entry = zip.getEntry("resources.arsc");
                if (entry == null) return null;
                byte[] data;
                try (java.io.InputStream in = zip.getInputStream(entry)) { data = in.readAllBytes(); }
                int i = 0;
                while (i < data.length) {
                    int j = i;
                    while (j < data.length && Character.digit((char) (data[j] & 0xff), 16) >= 0) j++;
                    int len = j - i;
                    if (len >= 600 && len % 2 == 0) {
                        byte[] der = new byte[len / 2];
                        for (int k = 0; k < der.length; k++)
                            der[k] = (byte) ((Character.digit((char) data[i + 2 * k], 16) << 4)
                                    | Character.digit((char) data[i + 2 * k + 1], 16));
                        StringBuilder hex = new StringBuilder();
                        for (byte b : java.security.MessageDigest.getInstance("SHA-1").digest(der))
                            hex.append(String.format("%02x", b));
                        if (GOOGLE_GMS_CERT_SHA1.contentEquals(hex)) {
                            googleSignature = new android.content.pm.Signature(der);
                            Log.i(TAG, "GMS signature spoofing: Google certificate " + GOOGLE_GMS_CERT_SHA1);
                            return googleSignature;
                        }
                    }
                    i = Math.max(j, i + 1);
                }
                Log.w(TAG, "GMS signature spoofing: Google certificate not found in microG resources");
            } catch (Throwable t) {
                Log.w(TAG, "GMS signature spoofing unavailable: " + t);
            }
            return null;
        }
    }

    /** Play Services version code clients are told about. Current Google apps demand a recent
     *  Play Services (YouTube 20.40: >= 254105000); microG's own code is unchanged. */
    static int reportedGmsVersion(int real) {
        int want = 254105036;
        String v = System.getenv("ALR_GMS_VERSION");
        if (v != null) try { want = Integer.parseInt(v.trim()); } catch (NumberFormatException ignored) {}
        return Math.max(real, want);
    }

    /** Report Google's certificate for `info` (signatures and signing info). */
    static void spoofGoogleSignature(PackageInfo info) {
        android.content.pm.Signature g = googleSignature();
        if (g == null || info == null) return;
        info.versionCode = reportedGmsVersion(info.versionCode);
        setField(info, "versionCodeMajor", 0);
        if (info.applicationInfo != null) setField(info.applicationInfo, "longVersionCode", (long) info.versionCode);
        info.signatures = new android.content.pm.Signature[] { g };
        try {
            Object signingInfo = info.signingInfo;
            if (signingInfo != null) {
                Field detailsField = signingInfo.getClass().getDeclaredField("mSigningDetails");
                detailsField.setAccessible(true);
                Object details = detailsField.get(signingInfo);
                setField(details, "mSignatures", new android.content.pm.Signature[] { g });
                setField(details, "mPastSigningCertificates", null);
            }
        } catch (Throwable t) {
            Log.w(TAG, "signingInfo spoof failed: " + t);
        }
    }

    /** A minimal Play Store package so clients that require its presence (YouTube) proceed. */
    static PackageInfo vendingPackageInfo() {
        PackageInfo gms = gmsPackageInfo();
        if (gms == null || googleSignature() == null) return null; // only with the microG provider
        PackageInfo pi = new PackageInfo();
        pi.packageName = VENDING_PACKAGE;
        pi.versionCode = 84000000;
        pi.versionName = "46.0.0-alr";
        ApplicationInfo ai = new ApplicationInfo();
        ai.packageName = VENDING_PACKAGE;
        ai.processName = VENDING_PACKAGE;
        ai.sourceDir = ai.publicSourceDir = "/system/priv-app/Phonesky/Phonesky.apk";
        ai.dataDir = "/data/data/" + VENDING_PACKAGE;
        ai.nativeLibraryDir = "/system/lib64";
        ai.uid = GMS_UID;
        ai.enabled = true;
        ai.flags = ApplicationInfo.FLAG_SYSTEM | ApplicationInfo.FLAG_INSTALLED | ApplicationInfo.FLAG_HAS_CODE;
        ai.targetSdkVersion = 36;
        pi.applicationInfo = ai;
        pi.signatures = gms.signatures;
        pi.signingInfo = gms.signingInfo;
        return pi;
    }

    /** Framework package ("android"), which always exists on Android. */
    static ApplicationInfo makeFrameworkAppInfo() {
        ApplicationInfo appInfo = new ApplicationInfo();
        appInfo.packageName = FRAMEWORK_PACKAGE;
        appInfo.processName = FRAMEWORK_PACKAGE;
        appInfo.sourceDir = "/system/framework/framework-res.apk";
        appInfo.publicSourceDir = appInfo.sourceDir;
        appInfo.dataDir = "/data";
        appInfo.nativeLibraryDir = "/system/lib64";
        setField(appInfo, "credentialProtectedDataDir", appInfo.dataDir);
        setField(appInfo, "deviceProtectedDataDir", appInfo.dataDir);
        appInfo.className = null;
        appInfo.uid = FRAMEWORK_UID;
        appInfo.targetSdkVersion = 36;
        appInfo.minSdkVersion = 24;
        appInfo.compileSdkVersion = 36;
        appInfo.enabled = true;
        appInfo.flags = ApplicationInfo.FLAG_SYSTEM | ApplicationInfo.FLAG_HAS_CODE;
        setField(appInfo, "versionCode", 36);
        setField(appInfo, "versionName", "16");
        return appInfo;
    }

    static PackageInfo makeFrameworkPackageInfo() {
        PackageInfo pi = new PackageInfo();
        pi.packageName = FRAMEWORK_PACKAGE;
        pi.versionCode = 36;
        pi.versionName = "16";
        pi.applicationInfo = makeFrameworkAppInfo();
        pi.firstInstallTime = 0;
        pi.lastUpdateTime = 0;
        return pi;
    }

    /** Resolve only packages the runtime actually hosts; unknown names are absent. */
    static PackageInfo packageInfoFor(String requested, String pkg, String apk) {
        if (requested == null) return null;
        if (pkg != null && requested.equals(pkg)) return makeHostedPackageInfo(pkg, apk);
        if (FRAMEWORK_PACKAGE.equals(requested)) return makeFrameworkPackageInfo();
        if (GMS_PACKAGE.equals(requested)) return gmsPackageInfo();
        if (VENDING_PACKAGE.equals(requested)) return vendingPackageInfo();
        if (isWebViewPackage(requested)) return webViewPackageInfo();
        return Packages.info(requested);
    }

    /** Whether WebView's own code is asking. It wants to know about the app it is in, by the name the app's context
     *  gives, and does without checks: browsers pass themselves off as another one there. */
    private static boolean forWebView() {
        for (StackTraceElement e : new Throwable().getStackTrace())
            if (e.getClassName().startsWith("org.chromium.base.")) return true;
        return false;
    }

    static ApplicationInfo applicationInfoFor(String requested, String pkg, String apk) {
        if (requested == null) return null;
        if (pkg != null && requested.equals(pkg)) return makeAppInfo(pkg, apk);
        if (FRAMEWORK_PACKAGE.equals(requested)) return makeFrameworkAppInfo();
        if (GMS_PACKAGE.equals(requested)) {
            PackageInfo info = gmsPackageInfo();
            return info == null ? null : info.applicationInfo;
        }
        if (VENDING_PACKAGE.equals(requested)) {
            PackageInfo info = vendingPackageInfo();
            return info == null ? null : info.applicationInfo;
        }
        if (isWebViewPackage(requested)) {
            PackageInfo info = webViewPackageInfo();
            return info == null ? null : info.applicationInfo;
        }
        PackageInfo other = Packages.info(requested);
        return other == null ? null : other.applicationInfo;
    }

    // ---- WebView provider: the system image's own WebView package ---------------------------------
    static final int WEBVIEW_UID = 10003;
    static final String[] WEBVIEW_APKS = {
        "/product/app/webview/webview.apk", "/system/app/webview/webview.apk" };
    private static volatile PackageInfo webViewInfo;

    static boolean isWebViewPackage(String name) {
        return "com.google.android.webview".equals(name) || "com.android.webview".equals(name);
    }

    private static final java.util.Map<String, android.content.pm.ServiceInfo> webViewServices =
            new java.util.concurrent.ConcurrentHashMap<>();

    static android.content.pm.ServiceInfo webViewService(String cls) {
        return webViewPackageInfo() == null ? null : webViewServices.get(cls);
    }

    /** The installed WebView package, or null when the image has none. */
    static PackageInfo webViewPackageInfo() {
        PackageInfo cached = webViewInfo;
        if (cached != null) return cached;
        synchronized (WEBVIEW_APKS) {
            if (webViewInfo != null) return webViewInfo;
            for (String apk : WEBVIEW_APKS) {
                if (!new File(apk).isFile()) continue;
                android.content.pm.PackageManager pm = packageManagerForArchive();
                if (pm == null) return null;
                PackageInfo pi = pm.getPackageArchiveInfo(apk,
                        android.content.pm.PackageManager.GET_META_DATA
                                | android.content.pm.PackageManager.GET_SERVICES
                                | android.content.pm.PackageManager.GET_SIGNING_CERTIFICATES
                                | android.content.pm.PackageManager.GET_SIGNATURES
                                | android.content.pm.PackageManager.GET_SHARED_LIBRARY_FILES);
                if (pi == null || pi.applicationInfo == null) continue;
                ApplicationInfo ai = pi.applicationInfo;
                ai.uid = WEBVIEW_UID;
                ai.enabled = true;
                ai.flags |= ApplicationInfo.FLAG_SYSTEM | ApplicationInfo.FLAG_INSTALLED;
                ai.sourceDir = ai.publicSourceDir = apk;
                ai.dataDir = "/data/data/" + pi.packageName;
                setField(ai, "credentialProtectedDataDir", ai.dataDir);
                setField(ai, "deviceProtectedDataDir", ai.dataDir);
                // Its engine is loaded straight from the APK (extractNativeLibs=false): the class loader
                // only adds "apk!/lib/<abi>" when the package's ABI is known.
                String abi = "aarch64".equals(System.getProperty("os.arch")) ? "arm64-v8a" : "x86_64";
                setField(ai, "primaryCpuAbi", abi);
                ai.nativeLibraryDir = new File(apk).getParent() + "/lib/" + (abi.equals("x86_64") ? abi : "arm64");
                if (pi.services != null) for (android.content.pm.ServiceInfo si : pi.services) {
                    si.applicationInfo = ai;
                    webViewServices.put(si.name, si);
                }
                pi.services = null; // looked up one by one; the full list would bloat every package query
                Log.i(TAG, "WebView provider " + pi.packageName + " " + pi.versionName);
                webViewInfo = pi;
                return pi;
            }
            return null;
        }
    }

    static String[] packagesForUid(int uid, String pkg) {
        java.util.List<String> names = new java.util.ArrayList<>();
        if (uid == KERNEL_UID || uid == hostedUid()) {
            if (pkg != null) names.add(pkg);
        } else if (uid == GMS_UID) {
            if (gmsPackageInfo() != null) names.add(GMS_PACKAGE);
        } else if (uid == FRAMEWORK_UID) {
            names.add(FRAMEWORK_PACKAGE);
        } else {
            return Packages.forUid(uid);
        }
        return names.isEmpty() ? null : names.toArray(new String[0]);
    }

    /** PackageInfo for the hosted app, shared by getPackageInfo and getInstalledPackages. */
    static PackageInfo makeHostedPackageInfo(String pkg, String apk) {
        PackageInfo pi = new PackageInfo();
        pi.packageName = pkg;
        pi.versionCode = 1;
        pi.versionName = "1.0";
        pi.applicationInfo = makeAppInfo(pkg, apk);
        pi.splitNames = alrSplitNames();
        // Real version and signing certificates, as installed: Google APIs (Firebase Installations, Maps,
        // Play Integrity, GoogleAuthUtil) identify the app by package + signature hash, and apps log or
        // gate on their own version.
        PackageInfo archive = hostedArchiveInfo(pkg, apk);
        if (archive != null) {
            pi.versionCode = archive.versionCode;
            setField(pi, "versionCodeMajor", getIntField(archive, "versionCodeMajor"));
            pi.versionName = archive.versionName;
            pi.signatures = archive.signatures;
            pi.signingInfo = archive.signingInfo;
            setField(pi.applicationInfo, "longVersionCode", archive.getLongVersionCode());
            setField(pi.applicationInfo, "versionCode", archive.versionCode);
        }
        return pi;
    }

    /** The app's own components, for who asks for them with its package: libraries find their parts by what the
     *  manifest says about these (Credential Manager its way to Google). */
    private static void addComponents(PackageInfo pi, long flags) {
        java.util.function.Predicate<android.content.pm.ComponentInfo> on = c -> {
            int set = ServiceBinding.enabledSetting(new ComponentName(pi.packageName, c.name));
            return (flags & android.content.pm.PackageManager.MATCH_DISABLED_COMPONENTS) != 0
                    || (set == 0 ? c.enabled : set == android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED);
        };
        if ((flags & android.content.pm.PackageManager.GET_SERVICES) != 0)
            pi.services = hostedServices.values().stream().filter(on).toArray(android.content.pm.ServiceInfo[]::new);
        if ((flags & android.content.pm.PackageManager.GET_RECEIVERS) != 0)
            pi.receivers = hostedReceivers.values().stream().filter(on).toArray(ActivityInfo[]::new);
        if ((flags & android.content.pm.PackageManager.GET_ACTIVITIES) != 0)
            pi.activities = hostedActivities.values().stream().filter(on).toArray(ActivityInfo[]::new);
    }

    static int getIntField(Object o, String name) {
        try { Field f = o.getClass().getDeclaredField(name); f.setAccessible(true); return f.getInt(o); }
        catch (Throwable t) { return 0; }
    }

    private static volatile PackageInfo hostedArchive;
    private static final ThreadLocal<Boolean> inArchiveParse = new ThreadLocal<>();

    /** Version and signing info of the hosted APK, parsed once. Null while the parser itself queries us. */
    static PackageInfo hostedArchiveInfo(String pkg, String apk) {
        PackageInfo cached = hostedArchive;
        if (cached != null) return pkg.equals(cached.packageName) ? cached : null;
        if (Boolean.TRUE.equals(inArchiveParse.get())) return null; // re-entrant query from the parser
        synchronized (MiniRuntime.class) {
            if (hostedArchive != null) return pkg.equals(hostedArchive.packageName) ? hostedArchive : null;
            inArchiveParse.set(true);
            try {
                android.content.pm.PackageManager pm = packageManagerForArchive();
                if (pm == null) return null;
                PackageInfo parsed = pm.getPackageArchiveInfo(apk,
                        android.content.pm.PackageManager.GET_SIGNING_CERTIFICATES
                                | android.content.pm.PackageManager.GET_SIGNATURES
                                | android.content.pm.PackageManager.GET_PERMISSIONS);
                if (parsed == null) return null;
                hostedArchive = parsed;
                Log.i(TAG, "hosted package " + parsed.packageName + " version " + parsed.versionName + " ("
                        + parsed.getLongVersionCode() + "), signatures="
                        + (parsed.signatures == null ? 0 : parsed.signatures.length));
                return pkg.equals(parsed.packageName) ? parsed : null;
            } catch (Throwable t) {
                Log.w(TAG, "hosted archive info unavailable: " + t);
                return null;
            } finally {
                inArchiveParse.set(false);
            }
        }
    }

    /**
     * Android 11+ returns ParceledListSlice from the package manager, older
     * versions return a plain typed list. Target here is API 36, so the slice
     * is written reflectively and a plain list is only a last resort.
     */
    static void writePackageList(Parcel reply, java.util.List<PackageInfo> packages) {
        try {
            Class<?> slice = Class.forName("android.content.pm.ParceledListSlice");
            Object value = slice.getConstructor(java.util.List.class).newInstance(packages);
            reply.writeInt(1); // AIDL typed-object presence marker (readTypedObject)
            ((android.os.Parcelable) value).writeToParcel(reply, 0);
        } catch (Throwable t) {
            Log.w(TAG, "ParceledListSlice unavailable, writing a plain package list", t);
            reply.writeTypedList(packages);
        }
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

    private static String androidId;

    /** A setting that every phone has, or null. Those with a sensible default are left to it. */
    private static synchronized String setting(String name) {
        if (name == null) return null;
        switch (name) {
            case "android_id": { // a random number for each app, the same for as long as its data lives
                if (androidId != null) return androidId;
                String data = System.getenv("ALR_PRIVATE_DATA");
                if (data == null || ServiceBinding.providerCaller()) return null;
                java.nio.file.Path at = java.nio.file.Paths.get(data, ".alr-android-id");
                try {
                    if (!java.nio.file.Files.exists(at))
                        java.nio.file.Files.write(at, String.format("%016x", new java.security.SecureRandom().nextLong()).getBytes());
                    return androidId = new String(java.nio.file.Files.readAllBytes(at)).trim();
                } catch (java.io.IOException e) { Log.w(TAG, "android_id: " + e); return null; }
            }
            case "screen_brightness": return "128";
            case "screen_brightness_mode": case "airplane_mode_on": case "development_settings_enabled": case "adb_enabled":
            case "location_mode": case "low_power": case "stay_on_while_plugged_in": return "0";
            case "screen_off_timeout": return "60000";
            case "accelerometer_rotation": case "auto_time": case "auto_time_zone": case "device_provisioned":
            case "user_setup_complete": case "sound_effects_enabled": case "haptic_feedback_enabled": return "1";
            default: return null;
        }
    }

    static Binder makeSettingsProvider(final String apk) throws Exception {
        return new Binder() {
            @Override
            protected boolean onTransact(int c, Parcel d, Parcel r, int f) throws RemoteException {
                Log.i(TAG, "contentprovider txn code=" + c);
                if (c == 21) { // IContentProvider.CALL_TRANSACTION = FIRST_CALL_TRANSACTION + 20
                    Bundle answer = new Bundle();
                    try {
                        d.enforceInterface("android.content.IContentProvider");
                        // The caller. AttributionSource itself refuses to be read outside a real binder call.
                        ((android.os.Parcelable.Creator<?>) getStatic(Class.forName("android.content.AttributionSourceState"), "CREATOR"))
                                .createFromParcel(d);
                        d.readString(); // authority
                        String method = d.readString(), name = d.readString();
                        String value = method == null || !method.startsWith("GET_") ? null : setting(name);
                        if (value != null) answer.putString("value", value);
                    } catch (Exception e) { Log.w(TAG, "settings: " + e); }
                    r.writeNoException();
                    r.writeBundle(answer);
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
        setField(info, "appWidth", frameW);
        setField(info, "appHeight", frameH);
        setField(info, "logicalWidth", frameW);
        setField(info, "logicalHeight", frameH);
        setField(info, "logicalDensityDpi", DENSITY);
        setField(info, "physicalXDpi", (float) DENSITY);
        setField(info, "physicalYDpi", (float) DENSITY);
        boolean turned = Rotation.turned();
        setField(info, "rotation", turned ? 1 : 0);
        setField(info, "state", 2); // STATE_ON
        Class<?> modeCls = Class.forName("android.view.Display$Mode");
        Constructor<?> mc = modeCls.getDeclaredConstructor(int.class, int.class, int.class, float.class);
        mc.setAccessible(true);
        // Modes are those of the panel, which does not turn.
        int modeW = turned ? frameH : frameW, modeH = turned ? frameW : frameH;
        Object mode = mc.newInstance(1, modeW, modeH, DISPLAY_REFRESH);
        java.util.List<Object> modes = new java.util.ArrayList<>();
        modes.add(mode);
        // Opt-in experiment only: ALR_EXTRA_DISPLAY_MODES=90,120,240 appends
        // modes (ids 2..) at the same size; unset/invalid/dup keeps one mode.
        String extra = System.getenv("ALR_EXTRA_DISPLAY_MODES");
        if (extra != null && !extra.isEmpty()) {
            java.util.List<Float> seen = new java.util.ArrayList<>();
            seen.add(DISPLAY_REFRESH);
            for (String part : extra.split(",")) {
                if (modes.size() > 16) break;
                try {
                    float hz = Float.parseFloat(part.trim());
                    if (!(hz >= 1 && hz <= 1000) || seen.contains(hz)) continue;
                    seen.add(hz);
                    modes.add(mc.newInstance(modes.size() + 1, modeW, modeH, hz));
                } catch (NumberFormatException ignored) {}
            }
        }
        Object arr = java.lang.reflect.Array.newInstance(modeCls, modes.size());
        for (int i = 0; i < modes.size(); i++) java.lang.reflect.Array.set(arr, i, modes.get(i));
        setField(info, "supportedModes", arr);
        setField(info, "appsSupportedModes", arr); // what Display.getSupportedModes() returns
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

    /** A parcelable of a stable interface starts with its size, itself included. */
    private static int begin(Parcel p) {
        int at = p.dataPosition();
        p.writeInt(0);
        return at;
    }

    private static void end(Parcel p, int at) {
        int now = p.dataPosition();
        p.setDataPosition(at);
        p.writeInt(now - at);
        p.setDataPosition(now);
    }

    private static final Binder DISPLAY_TOKEN = new Binder();
    /** Android 16 ISurfaceComposer queries for the offscreen BufferQueue. */
    static Binder makeSurfaceComposer() {
        return new Binder() {
            final String descriptor = "android.gui.ISurfaceComposer";
            { attachInterface(null, descriptor); }
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                if (code == INTERFACE_TRANSACTION) return super.onTransact(code, data, reply, flags);
                if (code != 2 && code != 3 && code != 6 && code != 7 && code != 8 && code != 10 && code != 12 && code != 13 && code != 34 && code != 65) {
                    Log.d(TAG, "unsupported composer transaction " + code);
                    return super.onTransact(code, data, reply, flags);
                }
                data.enforceInterface(descriptor);
                reply.writeNoException();
                if (code == 2) { // createDisplayEventConnection
                    try {
                        reply.writeStrongBinder(new VsyncChannel(Math.round(1_000_000_000.0 / DISPLAY_REFRESH)));
                    } catch (java.io.IOException e) {
                        Log.w(TAG, "no vsync channel: " + e);
                        reply.writeStrongBinder(null);
                    }
                } else if (code == 3) { // createConnection
                    reply.writeStrongBinder(new LayerMaker());
                } else if (code == 6) { // getPhysicalDisplayIds: HWUI gives up without one
                    reply.writeLongArray(new long[] {0});
                } else if (code == 7) { // getPhysicalDisplayToken
                    reply.writeStrongBinder(DISPLAY_TOKEN);
                } else if (code == 12) { // getStaticDisplayInfo: a built-in screen
                    reply.writeInt(1);
                    reply.writeInt(24);
                    reply.writeInt(0); // internal
                    reply.writeFloat(DENSITY / 160f);
                    reply.writeInt(0); // not secure
                    reply.writeInt(0); // no product information
                    reply.writeInt(0); // installed upright
                } else if (code == 13) { // getDynamicDisplayInfoFromId: one mode, sRGB; readers default the rest
                    reply.writeInt(1);
                    int info = begin(reply);
                    reply.writeInt(1); // modes
                    reply.writeInt(1);
                    int mode = begin(reply);
                    reply.writeInt(0); // id
                    reply.writeInt(1);
                    int size = begin(reply);
                    reply.writeInt(frameW);
                    reply.writeInt(frameH);
                    end(reply, size);
                    reply.writeFloat(DENSITY);
                    reply.writeFloat(DENSITY);
                    reply.writeInt(0); // no HDR
                    reply.writeFloat(DISPLAY_REFRESH);
                    reply.writeFloat(DISPLAY_REFRESH);
                    reply.writeLong(0);
                    reply.writeLong(0);
                    reply.writeLong(0);
                    reply.writeInt(0);
                    end(reply, mode);
                    reply.writeInt(0); // the active one
                    reply.writeFloat(DISPLAY_REFRESH);
                    reply.writeIntArray(new int[] {7}); // color modes: sRGB
                    reply.writeInt(7);
                    end(reply, info);
                } else if (code == 34) { // getCompositionPreference: sRGB in RGBA_8888, no wide gamut
                    reply.writeInt(1);
                    reply.writeInt(20);
                    for (int i = 0; i < 2; i++) {
                        reply.writeInt(142671872);
                        reply.writeInt(1);
                    }
                } else if (code == 8) { // getSupportedFrameTimestamps
                    reply.writeInt(0);
                } else if (code == 10) { // getDisplayStats
                    long period = Math.round(1_000_000_000.0 / DISPLAY_REFRESH);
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

    private static final class LayerHandle extends Binder {
        final int id = COUNT.incrementAndGet();
        private static final java.util.concurrent.atomic.AtomicInteger COUNT = new java.util.concurrent.atomic.AtomicInteger();
    }

    /** ISurfaceComposerClient: numbers the layers apps make. The app's own process shows them (Layers), so the layers of
     *  native code are refused, as before: apps have another way then, and would draw where nobody looks. */
    private static final class LayerMaker extends Binder {
        private static final String DESCRIPTOR = "android.gui.ISurfaceComposerClient";
        private static final int HIDDEN = 4, KIND = 0xf0000, BUFFERS = 0x40000;
        LayerMaker() { attachInterface(null, DESCRIPTOR); }
        @Override
        protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
            if (code != 1) return super.onTransact(code, data, reply, flags);
            data.enforceInterface(DESCRIPTOR);
            String name = data.readString();
            int made = data.readInt();
            IBinder parent = data.readStrongBinder();
            if ((made & KIND) == BUFFERS && (made & HIDDEN) == 0) { // Java's builder hides them at first, ASurfaceControl_create does not
                reply.writeException(new UnsupportedOperationException("no layers for native code"));
                return true;
            }
            LayerHandle handle = new LayerHandle();
            reply.writeNoException();
            reply.writeInt(1);
            int result = begin(reply);
            reply.writeStrongBinder(handle);
            reply.writeInt(handle.id);
            reply.writeString(Layers.name(name, handle.id, parent instanceof LayerHandle ? ((LayerHandle) parent).id : 0));
            reply.writeInt(0);
            end(reply, result);
            return true;
        }
    }

    /**
     * Legacy "SurfaceFlinger" (ISurfaceComposer) service. libgui's ComposerService blocks forever until it exists, and every
     * SurfaceView / SurfaceControl.Transaction.apply() goes through it. There is no compositor here, so transactions are
     * accepted and dropped; synchronous callers get NO_ERROR.
     */
    static Binder makeLegacyComposer() {
        return new Binder() {
            { attachInterface(null, "android.ui.ISurfaceComposer"); }
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                if (code == INTERFACE_TRANSACTION) return super.onTransact(code, data, reply, flags);
                if (reply != null) reply.writeInt(0); // status_t NO_ERROR
                return true;
            }
        };
    }

    private static final String TOKENS = "alr.tokens";

    /** Hands out activity tokens, like the system server: ActivityThread takes one made in the app itself for an
     *  embedded activity of old and then ignores Activity.recreate(). */
    private static Binder makeTokenService() {
        return new Binder() {
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                if (code != FIRST_CALL_TRANSACTION) return super.onTransact(code, data, reply, flags);
                reply.writeStrongBinder(new Binder());
                return true;
            }
        };
    }

    private static IBinder newActivityToken() {
        Parcel data = Parcel.obtain(), reply = Parcel.obtain();
        try {
            IBinder tokens = (IBinder) Class.forName("android.os.ServiceManager").getMethod("getService", String.class).invoke(null, TOKENS);
            if (tokens != null && tokens.transact(IBinder.FIRST_CALL_TRANSACTION, data, reply, 0)) {
                IBinder token = reply.readStrongBinder();
                if (token != null) return token;
            }
        } catch (Exception e) { Log.w(TAG, "activity token: " + e); }
        finally { data.recycle(); reply.recycle(); }
        Log.w(TAG, "no activity token from the system process: this activity cannot be recreated");
        return new Binder();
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
            add.invoke(null, "SurfaceFlinger", makeLegacyComposer());
            add.invoke(null, ALLOCATOR, makeAllocatorService());
            add.invoke(null, TOKENS, makeTokenService());
            Log.i(TAG, "graphics service ready");
            new java.util.concurrent.CountDownLatch(1).await();
            return;
        }
        if (args.length == 1 && ("--microg-service".equals(args[0]) || "--app-process".equals(args[0]) || IsolatedServices.ARG.equals(args[0]))) {
            if ("--microg-service".equals(args[0]) && !microgStaged()) throw new IllegalStateException("Missing GmsCore archive");
            Method check = Class.forName("android.os.ServiceManager").getMethod("checkService",String.class);
            long deadline = android.os.SystemClock.elapsedRealtime() + 30000;
            while (check.invoke(null,"activity") == null || check.invoke(null,"package") == null) {
                if (android.os.SystemClock.elapsedRealtime() >= deadline)
                    throw new IllegalStateException("Timed out waiting for package and activity services");
                Thread.sleep(50);
            }
            microgProcess = "--microg-service".equals(args[0]);
            if (microgProcess) startThreadDiagnostics();
            // This process has no ViewRootImpl/Choreographer backing either: install the same shims the
            // client process gets, on its main thread, before any bound application code runs.
            new Thread(() -> {
                try {
                    while (android.os.Looper.getMainLooper() == null) Thread.sleep(10);
                    new android.os.Handler(android.os.Looper.getMainLooper()).postAtFrontOfQueue(() -> {
                        installChoreographerShim();
                        installWindowSessionStub();
                        installNoSensorManager();
                        SoftBitmaps.install();
                    });
                } catch (Throwable t) { Log.w(TAG, "microG shim install failed: " + t); }
            }, "alr-microg-shims").start();
            Class.forName("android.app.ActivityThread").getMethod("main",String[].class)
                    .invoke(null,(Object)new String[0]);
            return;
        }
        IsolatedServices.init(MiniRuntime.class.getName());
        Log.i(TAG, "MiniRuntime start");
        if (System.getenv("ALR_NET_PROBE") != null) {
            // Diagnostic: can this process resolve names and complete a TLS request through the Java stack?
            new Thread(() -> {
                for (String host : new String[] { "www.google.com", "firebaseinstallations.googleapis.com" }) {
                    try {
                        long t0 = android.os.SystemClock.elapsedRealtime();
                        java.net.InetAddress[] a = java.net.InetAddress.getAllByName(host);
                        Log.i(TAG, "net-probe dns " + host + " -> " + a[0] + " (" + (android.os.SystemClock.elapsedRealtime() - t0) + " ms)");
                        java.net.HttpURLConnection c = (java.net.HttpURLConnection) new java.net.URL("https://" + host + "/").openConnection();
                        c.setConnectTimeout(15000); c.setReadTimeout(15000);
                        Log.i(TAG, "net-probe https " + host + " -> HTTP " + c.getResponseCode());
                    } catch (Throwable t) {
                        Log.w(TAG, "net-probe " + host + " failed: " + t);
                    }
                }
            }, "alr-net-probe").start();
        }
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
        Log.i(TAG, "exit timer " + exitMs + " ms (ALR_EXIT_SECONDS=" + System.getenv("ALR_EXIT_SECONDS") + ")");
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
            int ppTxn = -1;
            try { ppTxn = (Integer) getStatic(stub, "TRANSACTION_publishContentProviders"); } catch (Throwable ignored) {}
            final int publishProvidersTxn = ppTxn;
            Log.i(TAG, "attachApplication txn=" + ATTACH);
            final Binder settingsProvider = makeSettingsProvider(apk);
            final Object settingsHolder = makeProviderHolder(settingsProvider);

            SystemStubs.init(pkg, apk, act);
            ServiceBinding.init(pkg);
            final Binder activity = new SystemStubs.ServiceBinder() {
                @Override
                boolean answer(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "activity txn code=" + code + " " + SystemStubs.methodName("android.app.IActivityManager", code));
                    if (IsolatedServices.activityTransaction(code, data, reply)) return true;
                    if (SystemStubs.dispatch("activity", SystemStubs.AM, code, data, reply, false,
                            SystemStubs::activityCall)) return true;
                    if (code == ATTACH) {
                        final String side = ServiceBinding.sideProcess();
                        final boolean gms = ServiceBinding.providerCaller();
                        final IsolatedServices.Instance isolated = IsolatedServices.caller();
                        if (side == null && isolated == null && Binder.getCallingPid() != android.os.Process.myPid())
                            throw new SecurityException("Unexpected application process");
                        data.enforceInterface("android.app.IActivityManager");
                        final IBinder appThread = data.readStrongBinder();
                        final long startSeq = data.readLong();
                        Log.i(TAG, "attachApplication appThread=" + appThread + " seq=" + startSeq);
                        new Thread(() -> {
                            try {
                                if (isolated != null) {
                                    bindAndLaunch(appThread, isolated.info.packageName, null,
                                            isolated.info.applicationInfo.sourceDir, null, isolated);
                                    return;
                                }
                                Thread.sleep(200);
                                if (side != null) {
                                    if (!HOST_BOUND.await(15,java.util.concurrent.TimeUnit.SECONDS))
                                        throw new IllegalStateException("Client application did not bind");
                                    bindAndLaunch(appThread, gms ? GMS_PACKAGE : pkg, null, gms ? MICROG_APK : apk, side, null);
                                } else {
                                    bindAndLaunch(appThread,pkg,act,apk,null,null);
                                }
                            } catch (Throwable t) {
                                Log.e(TAG, "bindAndLaunch failed", t);
                            }
                        }, "alr-bind-launch").start();
                        return true;
                    }
                    if (code == publishProvidersTxn) {
                        data.enforceInterface("android.app.IActivityManager");
                        recordPublishedProviders(data);
                        if (reply != null) reply.writeNoException();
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
                                // Another process (microG's, or one of the app's own) may publish this authority.
                                Object published = publishedProviderHolder(name, 0);
                                if (published == null) published = callersOwnProvider(name);
                                if (published == null) {
                                    ProviderInfo own = sideProvider(name);
                                    if (own != null) ServiceBinding.start(own);
                                    published = publishedProviderHolder(name,
                                            own != null || declaredProviderAuthority(name) ? 30000 : 0);
                                }
                                if (published == null && EmptyProvider.publish(name)) published = publishedProviderHolder(name, 0);
                                if (published != null) {
                                    try { setField(published, "noReleaseNeeded", true); } catch (Throwable ignored) {}
                                }
                                reply.writeTypedObject((android.os.Parcelable) published, 0);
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
                    SystemStubs.unhandled("activity", SystemStubs.AM, code);
                    return true;
                }
            };

            // Resolve the installed-package transaction numbers from the running
            // framework instead of hardcoding AOSP's ordering, which shifts
            // between releases. Missing fields leave the old behaviour intact.
            int installedTxn = -1;
            int installedAsUserTxn = -1;
            try {
                installedTxn = (Integer) getStatic(
                        Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getInstalledPackages");
            } catch (Throwable ignored) {}
            try {
                installedAsUserTxn = (Integer) getStatic(
                        Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getInstalledPackagesAsUser");
            } catch (Throwable ignored) {}
            final int installedPackagesTxn = installedTxn;
            final int installedPackagesAsUserTxn = installedAsUserTxn;

            int installerTxn0 = -1;
            try {
                installerTxn0 = (Integer) getStatic(
                        Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getPackageInstaller");
            } catch (Throwable ignored) {}
            final int installerTxn = installerTxn0;
            int providerInfoTxn0 = -1;
            try {
                providerInfoTxn0 = (Integer) getStatic(
                        Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getProviderInfo");
            } catch (Throwable ignored) {}
            final int providerInfoTxn = providerInfoTxn0;
            int resolveProviderTxn0 = -1;
            try {
                resolveProviderTxn0 = (Integer) getStatic(
                        Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_resolveContentProvider");
            } catch (Throwable ignored) {}
            final int resolveProviderTxn = resolveProviderTxn0;
            int serviceInfoTxn0 = -1, receiverInfoTxn0 = -1;
            try {
                serviceInfoTxn0 = (Integer) getStatic(Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getServiceInfo");
            } catch (Throwable ignored) {}
            try {
                receiverInfoTxn0 = (Integer) getStatic(Class.forName("android.content.pm.IPackageManager$Stub"),
                        "TRANSACTION_getReceiverInfo");
            } catch (Throwable ignored) {}
            final int serviceInfoTxn = serviceInfoTxn0, receiverInfoTxn = receiverInfoTxn0;
            // Empty IPackageInstaller: apps that merely construct a PackageInstaller (F-Droid) can start.
            final Binder installerBinder = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
                    Log.i(TAG, "packageinstaller txn code=" + code + " " + SystemStubs.methodName("android.content.pm.IPackageInstaller", code));
                    if (reply == null) return true;
                    String name = null;
                    try {
                        Class<?> stub = Class.forName("android.content.pm.IPackageInstaller$Stub");
                        for (String n : new String[] {"getMySessions", "getAllSessions", "getStagedSessions"}) {
                            try {
                                if ((Integer) getStatic(stub, "TRANSACTION_" + n) == code) name = n;
                            } catch (Throwable ignored) {}
                        }
                    } catch (Throwable ignored) {}
                    if (name != null) {
                        // Session lists: empty ParceledListSlice (= "no install sessions").
                        reply.writeNoException();
                        try {
                            Object slice = Class.forName("android.content.pm.ParceledListSlice")
                                    .getConstructor(java.util.List.class)
                                    .newInstance(new java.util.ArrayList<Object>());
                            reply.writeInt(1);
                            ((android.os.Parcelable) slice).writeToParcel(reply, 0);
                        } catch (ReflectiveOperationException e) {
                            reply.writeInt(0);
                        }
                    }
                    return true;
                }
            };

            final Binder pkgSvc = new SystemStubs.ServiceBinder() {
                @Override
                boolean answer(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "package txn code=" + code + " " + SystemStubs.methodName("android.content.pm.IPackageManager", code));
                    data.enforceInterface("android.content.pm.IPackageManager");
                    if (SystemStubs.dispatch("package", SystemStubs.PM, code, data, reply, true,
                            SystemStubs::packageCall)) return true;
                    if (resolveProviderTxn >= 0 && code == resolveProviderTxn) {
                        // FileProvider (androidx) looks its own <meta-data> up through the authority.
                        String authority = data.readString();
                        ProviderInfo found = null;
                        if (authority != null)
                            for (ProviderInfo hp : hostedProviders.values()) {
                                if (hp.authority == null) continue;
                                for (String a : hp.authority.split(";"))
                                    if (a.equals(authority)) { found = hp; break; }
                                if (found != null) break;
                            }
                        reply.writeNoException();
                        reply.writeTypedObject(found, 0);
                        return true;
                    }
                    if (providerInfoTxn >= 0 && code == providerInfoTxn) {
                        android.content.ComponentName cn = data.readTypedObject(android.content.ComponentName.CREATOR);
                        String key = cn == null ? "" : cn.getPackageName() + "/" + cn.getClassName();
                        ProviderInfo found = hostedProviders.getOrDefault(key, shadowedProviders.get(key));
                        reply.writeNoException();
                        reply.writeTypedObject(found, 0);
                        return true;
                    }
                    if (serviceInfoTxn >= 0 && code == serviceInfoTxn) {
                        android.content.ComponentName cn = data.readTypedObject(android.content.ComponentName.CREATOR);
                        android.content.pm.ServiceInfo found = IsolatedServices.lookup(cn);
                        if (found == null && cn != null && isWebViewPackage(cn.getPackageName())) {
                            found = webViewService(cn.getClassName());
                        } else if (found == null) {
                            found = ServiceBinding.service(cn, data.readLong());
                        }
                        if (found != null && found.packageName.equals(pkg)) {
                            found = new android.content.pm.ServiceInfo(found);
                            found.applicationInfo = makeAppInfo(pkg, apk);
                        }
                        reply.writeNoException();
                        reply.writeTypedObject(found, 0);
                        return true;
                    }
                    if (receiverInfoTxn >= 0 && code == receiverInfoTxn) {
                        android.content.ComponentName cn = data.readTypedObject(android.content.ComponentName.CREATOR);
                        ActivityInfo found = ServiceBinding.receiver(cn, data.readLong());
                        reply.writeNoException();
                        reply.writeTypedObject(found, 0);
                        return true;
                    }
                    if (installerTxn >= 0 && code == installerTxn) {
                        reply.writeNoException();
                        reply.writeStrongBinder(installerBinder);
                        return true;
                    }
                    if (ServiceBinding.packageTransaction(code,data,reply)) return true;
                    if (code == 3) {
                        String requested = data.readString();
                        long wanted = data.readLong();
                        data.readInt();
                        PackageInfo pi = packageInfoFor(requested, pkg, apk);
                        if (pi != null && requested.equals(pkg)) addComponents(pi, wanted);
                        if (pi == null && forWebView()) { // the app's context goes by another name there
                            pi = makeHostedPackageInfo(pkg, apk);
                            pi.packageName = requested;
                        }
                        if (pi == null) Log.i(TAG, "no package " + requested);
                        reply.writeNoException();
                        reply.writeTypedObject(pi, 0);
                        return true;
                    }
                    if (code == 9) {
                        String requested = data.readString();
                        data.readLong();
                        data.readInt();
                        ApplicationInfo info = applicationInfoFor(requested, pkg, apk);
                        reply.writeNoException();
                        reply.writeTypedObject(info, 0);
                        return true;
                    }
                    if ((installedPackagesTxn >= 0 && code == installedPackagesTxn)
                            || (installedPackagesAsUserTxn >= 0
                                    && code == installedPackagesAsUserTxn)) {
                        java.util.List<PackageInfo> packages = new java.util.ArrayList<>();
                        packages.add(makeHostedPackageInfo(pkg, apk));
                        PackageInfo gms = gmsPackageInfo();
                        if (gms != null) packages.add(gms);
                        packages.addAll(Packages.all());
                        java.util.Set<String> named = new java.util.HashSet<>(); // microG may be installed as an app too
                        packages.removeIf(p -> !named.add(p.packageName));
                        reply.writeNoException();
                        writePackageList(reply, packages);
                        return true;
                    }
                    if (code == 20) {
                        int uid = data.readInt();
                        // The staged GMS archive has its own dedicated service uid.
                        String[] names = packagesForUid(uid, pkg);
                        reply.writeNoException();
                        reply.writeStringArray(names);
                        return true;
                    }
                    SystemStubs.unhandled("package", SystemStubs.PM, code);
                    if (reply != null) SystemStubs.neutral(SystemStubs.PM, SystemStubs.methodName(SystemStubs.PM, code), reply);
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
            int wifiDisplayTxn = -1;
            try {
                wifiDisplayTxn = (Integer) getStatic(Class.forName("android.hardware.display.IDisplayManager$Stub"),
                        "TRANSACTION_getWifiDisplayStatus");
            } catch (Throwable ignored) {}
            final int wifiDisplayCode = wifiDisplayTxn;
            int stableSizeTxn = -1;
            try {
                stableSizeTxn = (Integer) getStatic(Class.forName("android.hardware.display.IDisplayManager$Stub"),
                        "TRANSACTION_getStableDisplaySize");
            } catch (Throwable ignored) {}
            final int stableSizeCode = stableSizeTxn;
            Binder displaySvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "display txn code=" + code + " " + SystemStubs.methodName("android.hardware.display.IDisplayManager", code));
                    data.enforceInterface("android.hardware.display.IDisplayManager");
                    if (code == 1) { // getDisplayInfo(int)
                        data.readInt();
                        try {
                            Object info = makeDisplayInfo();
                            reply.writeNoException();
                            reply.writeTypedObject((android.os.Parcelable) info, 0);
                        } catch (Exception e) { throw new IllegalStateException(e); }
                        return true;
                    }
                    if (code == 2) { // getDisplayIds(boolean)
                        data.readInt();
                        reply.writeNoException();
                        reply.writeIntArray(new int[] { 0 });
                        return true;
                    }
                    if (code == stableSizeCode) {
                        try {
                            Object info = makeDisplayInfo();
                            reply.writeNoException();
                            reply.writeTypedObject(new android.graphics.Point(getIntField(info, "logicalWidth"),
                                    getIntField(info, "logicalHeight")), 0);
                        } catch (Exception e) { throw new IllegalStateException(e); }
                        return true;
                    }
                    if (code == wifiDisplayCode) { // getWifiDisplayStatus: feature unavailable
                        reply.writeNoException();
                        try {
                            reply.writeTypedObject((android.os.Parcelable) Class
                                    .forName("android.hardware.display.WifiDisplayStatus").getConstructor().newInstance(), 0);
                        } catch (Throwable t) { Log.w(TAG, "WifiDisplayStatus: " + t); reply.writeTypedObject(null, 0); }
                        return true;
                    }
                    if (code == 41) { // getPreferredWideGamutColorSpaceId
                        reply.writeNoException();
                        reply.writeInt(0);
                        return true;
                    }
                    if (code == 55) { // getOverlaySupport
                        reply.writeNoException();
                        try { // never null: HardwareRenderer asks it without checking
                            reply.writeTypedObject((android.os.Parcelable) Class
                                    .forName("android.hardware.OverlayProperties").getMethod("getDefault").invoke(null), 0);
                        } catch (Throwable t) { Log.w(TAG, "OverlayProperties: " + t); reply.writeTypedObject(null, 0); }
                        return true;
                    }
                    SystemStubs.unhandled("display", "android.hardware.display.IDisplayManager", code);
                    reply.writeNoException();
                    return true;
                }
            };
            add.invoke(null, "display", displaySvc);
            Binder userSvc = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    Log.i(TAG, "user txn code=" + code + " " + SystemStubs.methodName("android.os.IUserManager", code));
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
                    Log.i(TAG, "mount txn code=" + code + " " + SystemStubs.methodName("android.os.storage.IStorageManager", code));
                    data.enforceInterface("android.os.storage.IStorageManager");
                    if (SystemStubs.dispatch("mount", "android.os.storage.IStorageManager", code, data, reply,
                            true, SystemStubs::storageCall)) return true;
                    if (code == volumeList) { // getVolumeList(int userId, String callingPackage, int flags)
                        data.readInt();
                        data.readString();
                        data.readInt();
                        reply.writeNoException();
                        reply.writeTypedArray(volumes, 0);
                        return true;
                    }
                    SystemStubs.unhandled("mount", "android.os.storage.IStorageManager", code);
                    reply.writeNoException();
                    return true;
                }
            };
            add.invoke(null, "mount", mountSvc);
            // Name-dispatched framework services (permissions, audio, power, window, notification, ...).
            SystemStubs.register(add);
            // No tracked operations can become active yet. Accept subscriptions
            // without retaining remote callbacks.
            Method opName = Class.forName("com.android.internal.app.IAppOpsService$Stub")
                    .getMethod("getDefaultTransactionName", int.class);
            add.invoke(null, "appops", new Binder() {
                { attachInterface(null, "com.android.internal.app.IAppOpsService"); }
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                        throws RemoteException {
                    if (code < FIRST_CALL_TRANSACTION || code > LAST_CALL_TRANSACTION)
                        return super.onTransact(code, data, reply, flags);
                    data.enforceInterface("com.android.internal.app.IAppOpsService");
                    String name;
                    try {
                        name = (String) opName.invoke(null, code);
                    } catch (ReflectiveOperationException e) {
                        return false;
                    }
                    if (name != null && (name.startsWith("startWatching") || name.startsWith("stopWatching"))) {
                        Log.i(TAG, "appops " + name);
                        if (reply != null) reply.writeNoException();
                        return true;
                    }
                    if ("extractAsyncOps".equals(name)) { // none were noted
                        reply.writeNoException();
                        reply.writeTypedList(new java.util.ArrayList<>());
                        return true;
                    }
                    if ("isOperationActive".equals(name)) {
                        reply.writeNoException();
                        reply.writeBoolean(false);
                        return true;
                    }
                    if ("checkPackage".equals(name)) {
                        // Identity check (does this package belong to this uid), not a permission grant:
                        // answer for the packages ALR itself hosts; everything else stays an error.
                        data.readInt(); // uid: every sandboxed process shares one uid here
                        String who = data.readString();
                        boolean known = who != null && (who.equals(System.getenv("ALR_APP_PKG"))
                                || who.equals(GMS_PACKAGE) || who.equals(VENDING_PACKAGE)
                                || who.equals(FRAMEWORK_PACKAGE) || who.equals("root") || who.equals("shell"));
                        reply.writeNoException();
                        reply.writeInt(known ? 0 /* MODE_ALLOWED */ : 2 /* MODE_ERRORED */);
                        return true;
                    }
                    if (name != null && name.startsWith("checkOperation")) {
                        // Queries must not throw (apps poll these at startup).
                        int op = data.readInt();
                        data.readInt(); // uid: shared, the package says who
                        boolean ok = SystemStubs.operationAllowed(op, data.readString());
                        reply.writeNoException();
                        reply.writeInt(ok ? 0 /* MODE_ALLOWED */ : 1 /* MODE_IGNORED */);
                        return true;
                    }
                    Log.w(TAG, "appops unsupported: " + name);
                    throw new SecurityException("Unsupported AppOps operation " + name);
                }
            });
            String[] dummyNames = new String[] {
                // Native (C++ AIDL) services with no Java stub; everything else is in SystemStubs.
                // An empty reply reads as 0 / null: sensorservice then reports no sensors (native
                // SensorManager otherwise waits ~5 minutes for the service, e.g. inside
                // ASensorManager_getInstance on a game engine's main thread).
                "media.audio_policy", "media.audio_flinger", "sensorservice",
                "media.metrics" // every native audio or codec object reports to it
            };
            // IActivityTaskManager: only startActivity does anything -- launch the target in-process.
            final int startActivityTxn = activityTaskCall("startActivity"), startSenderTxn = activityTaskCall("startActivityIntentSender");
            int cfgInfoTxn = -1;
            try {
                cfgInfoTxn = (Integer) getStatic(Class.forName("android.app.IActivityTaskManager$Stub"),
                        "TRANSACTION_getDeviceConfigurationInfo");
            } catch (Throwable ignored) {}
            final int deviceConfigInfoTxn = cfgInfoTxn;
            add.invoke(null, "activity_task", new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
                    Log.i(TAG, "activity_task txn code=" + code + " " + SystemStubs.methodName("android.app.IActivityTaskManager", code));
                    if (reply == null) return true;
                    if (code == deviceConfigInfoTxn) {
                        // GLES 3.2, touchscreen, no keyboard/navigation: what a phone reports.
                        reply.writeNoException();
                        android.content.pm.ConfigurationInfo ci = new android.content.pm.ConfigurationInfo();
                        ci.reqGlEsVersion = 0x00030002;
                        ci.reqTouchScreen = Configuration.TOUCHSCREEN_FINGER;
                        ci.reqKeyboardType = Configuration.KEYBOARD_NOKEYS;
                        ci.reqNavigation = Configuration.NAVIGATION_NONAV;
                        reply.writeTypedObject(ci, 0);
                        return true;
                    }
                    if (code == startActivityTxn || code == startSenderTxn) {
                        int result = 0; // START_SUCCESS
                        try {
                            data.enforceInterface("android.app.IActivityTaskManager");
                            data.readStrongBinder(); // caller app thread
                            Intent target;
                            if (code == startActivityTxn) {
                                data.readString();       // calling package
                                data.readString();       // calling feature
                                target = data.readTypedObject(Intent.CREATOR);
                            } else {
                                IBinder sender = data.readStrongBinder();
                                data.readStrongBinder(); // allowlist token
                                target = PendingIntents.activity(sender, data.readTypedObject(Intent.CREATOR));
                            }
                            data.readString();           // resolved type
                            IBinder resultTo = data.readStrongBinder();
                            String who = data.readString();
                            int request = data.readInt();
                            if (target == null && code == startSenderTxn) {
                                Log.i(TAG, "startActivityIntentSender: not an activity of this app");
                                result = -96; // START_CANCELED: the caller gets a SendIntentException
                            } else result = startActivity(launchPkg, target, resultTo, who, request);
                        } catch (Throwable t) {
                            Log.e(TAG, "startActivity parse failed", t);
                        }
                        reply.writeNoException();
                        reply.writeInt(result);
                    } else {
                        SystemStubs.unhandled("activity_task", "android.app.IActivityTaskManager", code);
                    }
                    return true;
                }
            });
            add.invoke(null, "connectivity", makeConnectivityService());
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
            add.invoke(null, "permission", SystemStubs.nativePermissionController());
            add.invoke(null, "package_native", SystemStubs.packageNative());
            add.invoke(null, "media.player", new Players());
            add.invoke(null, "media.resource_manager", SystemStubs.mediaResourceManager());
            Log.i(TAG, "addService(activity,package,+dummies) done");
            // Our libaaudio also carries AudioTrack natives that need no audioserver.
            try {
                System.loadLibrary("aaudio");
            } catch (Throwable t) {
                Log.w(TAG, "AudioTrack backend: " + t);
            }
            Layers.start();
            // Debug hook: run a native probe library's JNI_OnLoad with all fake services up
            // (e.g. the EGL/GLES probe under alr/tachyon/nb/e2e/glprobe).
            String preload = System.getenv("ALR_PRELOAD_SO");
            if (preload != null && !preload.isEmpty()) {
                Log.i(TAG, "preloading " + preload);
                System.load(preload);
            }
            // Windows are drawn in software. An activity's manifest flag is cleared at launch, but any
            // window can still ask for a hardware renderer through its LayoutParams.
            try {
                java.lang.reflect.Field hw = Class.forName("android.view.ThreadedRenderer").getField("sRendererEnabled");
                hw.setBoolean(null, false);
            } catch (Throwable t) { Log.w(TAG, "software windows: " + t); }
            Class<?> at = Class.forName("android.app.ActivityThread");
            Method main = at.getMethod("main", String[].class);
            main.invoke(null, (Object) new String[0]);
        } catch (Throwable t) {
            Log.e(TAG, "MiniRuntime failed (pid " + android.os.Process.myPid() + ", args=" + java.util.Arrays.toString(args)
                    + ", app=" + System.getenv("ALR_APP_PKG") + ")", t);
            if (System.getenv("ALR_DEBUG_PROVIDERS") != null) {
                try {
                    Class<?> at2 = Class.forName("android.app.ActivityThread");
                    Object thread = at2.getMethod("currentActivityThread").invoke(null);
                    java.lang.reflect.Field bf = at2.getDeclaredField("mBoundApplication");
                    bf.setAccessible(true);
                    Object bound = bf.get(thread);
                    java.lang.reflect.Field pf = bound.getClass().getDeclaredField("providers");
                    pf.setAccessible(true);
                    android.app.Application app = (android.app.Application) at2.getMethod("currentApplication").invoke(null);
                    for (ProviderInfo p : (java.util.List<ProviderInfo>) pf.get(bound)) {
                        Log.i(TAG, "bound provider " + p.name + " meta=" + p.metaData + " keys="
                                + (p.metaData == null ? "-" : p.metaData.keySet()) + " pkg=" + p.packageName);
                        if (p.metaData != null && p.metaData.containsKey("android.support.FILE_PROVIDER_PATHS")) {
                            try {
                                int rid = p.metaData.getInt("android.support.FILE_PROVIDER_PATHS");
                                android.content.pm.PackageManager apm = app.getPackageManager();
                                Log.i(TAG, "app pm=" + apm + " appInfo=" + p.applicationInfo.packageName + " uid=" + p.applicationInfo.uid);
                                Log.i(TAG, "app pm getResourcesForApplication=" + apm.getResourcesForApplication(p.applicationInfo));
                                Log.i(TAG, "app pm getXml=" + apm.getXml(p.packageName, rid, p.applicationInfo));
                                Log.i(TAG, "loadXmlMetaData=" + p.loadXmlMetaData(apm, "android.support.FILE_PROVIDER_PATHS"));
                            } catch (Throwable t3) { Log.w(TAG, "app pm probe failed", t3); }
                        }
                    }
                } catch (Throwable t2) { Log.w(TAG, "bound-provider dump failed: " + t2); }
            }
            // The main thread is gone. Threads that wait for it would keep a dead app on the screen.
            android.os.Process.killProcess(android.os.Process.myPid());
        }
    }

    static void bindAndLaunch(IBinder appThread, String pkg, String act, String apk, String provider,
            IsolatedServices.Instance isolated) throws Exception {
        Class<?> proxyCls = Class.forName("android.app.IApplicationThread$Stub$Proxy");
        Constructor<?> pc = proxyCls.getDeclaredConstructor(IBinder.class);
        pc.setAccessible(true);
        Object proxy = pc.newInstance(appThread);
        // Before any app code can schedule a frame: run the shim on the main thread, ahead of bind.
        if (isolated == null && provider == null) new android.os.Handler(android.os.Looper.getMainLooper()).postAtFrontOfQueue(
                () -> {
                    installChoreographerShim();
                    installWindowSessionStub();
                    installNoSensorManager();
                    SoftBitmaps.install();
                    // Apps (ACRA, Crashlytics, ...) replace the default handler and may swallow the
                    // trace: log first, then delegate to whatever was there.
                    final Thread.UncaughtExceptionHandler prev = Thread.getDefaultUncaughtExceptionHandler();
                    Thread.setDefaultUncaughtExceptionHandler((t, e) -> {
                        Log.e(TAG, "uncaught exception in " + t.getName(), e);
                        if (prev != null) prev.uncaughtException(t, e);
                    });
                });

        ActivityInfo parsedActivity = null;
        final java.util.List<ProviderInfo> parsedProviders = new java.util.ArrayList<>();
        // Parse only after ActivityThread is attached. Package manager queries
        // during archive parsing must not recursively parse the same APK.
        if (pkg.equals(GMS_PACKAGE) && microgStaged()) {
            PackageInfo gms = gmsPackageInfo();
            if (gms != null && gms.providers != null)
                for (ProviderInfo p : gms.providers)
                    if (p != null && p.authority != null && p.enabled && ServiceBinding.processOf(p).equals(provider))
                        parsedProviders.add(new ProviderInfo(p));
            Log.i(TAG, "microG providers to install: " + parsedProviders.size());
        }
        boolean hosted = isolated == null && pkg.equals(System.getenv("ALR_APP_PKG"));
        if (hosted && provider != null) {
            for (ProviderInfo p : sideProviders)
                if (ServiceBinding.processOf(p).equals(provider)) parsedProviders.add(new ProviderInfo(p));
        } else if (hosted) {
            android.content.pm.PackageManager pm = packageManagerForArchive();
            if (pm != null) {
                PackageInfo parsed = pm.getPackageArchiveInfo(apk,
                        android.content.pm.PackageManager.GET_META_DATA
                                | android.content.pm.PackageManager.GET_ACTIVITIES
                                | android.content.pm.PackageManager.GET_SERVICES
                                | android.content.pm.PackageManager.GET_RECEIVERS
                                | android.content.pm.PackageManager.GET_PROVIDERS);
                if (parsed != null) hostedLook = parsed.applicationInfo;
                if (parsed != null && parsed.applicationInfo != null) hostedProcess = parsed.applicationInfo.processName;
                if (parsed != null && parsed.services != null)
                    for (android.content.pm.ServiceInfo si : parsed.services)
                        if (si != null && si.name != null) hostedServices.put(si.name, si);
                if (parsed != null && parsed.receivers != null)
                    for (ActivityInfo ri : parsed.receivers)
                        if (ri != null && ri.name != null) hostedReceivers.put(ri.name, ri);
                if (parsed != null && parsed.providers != null) {
                    for (ProviderInfo p : parsed.providers) {
                        if (p == null || p.authority == null || !p.enabled) continue;
                        (ServiceBinding.processOf(p).equals(pkg) ? parsedProviders : sideProviders).add(new ProviderInfo(p));
                    }
                }
                if (parsed != null && pkg.equals(parsed.packageName) && parsed.applicationInfo != null) {
                    hostedMetadata = parsed.applicationInfo.metaData;
                    hostedAppTheme = parsed.applicationInfo.theme;
                    hostedManifestFlags = parsed.applicationInfo.flags & (ApplicationInfo.FLAG_USES_CLEARTEXT_TRAFFIC
                            // Without these the app counts as older than screen densities: bitmaps are taken for
                            // 160 dpi ones and drawn too big.
                            | ApplicationInfo.FLAG_SUPPORTS_SCREEN_DENSITIES | ApplicationInfo.FLAG_RESIZEABLE_FOR_SCREENS
                            | ApplicationInfo.FLAG_SUPPORTS_SMALL_SCREENS | ApplicationInfo.FLAG_SUPPORTS_NORMAL_SCREENS
                            | ApplicationInfo.FLAG_SUPPORTS_LARGE_SCREENS | ApplicationInfo.FLAG_SUPPORTS_XLARGE_SCREENS
                            | ApplicationInfo.FLAG_SUPPORTS_RTL | ApplicationInfo.FLAG_LARGE_HEAP);
                    if ((hostedManifestFlags & ApplicationInfo.FLAG_LARGE_HEAP) != 0) // as ActivityThread does
                        Class.forName("dalvik.system.VMRuntime").getMethod("clearGrowthLimit")
                                .invoke(Class.forName("dalvik.system.VMRuntime").getMethod("getRuntime").invoke(null));
                    hostedNetworkConfig = getIntField(parsed.applicationInfo, "networkSecurityConfigRes");
                }
                // Keep the manifest's own ActivityInfo (theme, orientation, configChanges, ...):
                // AppCompat activities refuse to start without their declared theme.
                if (parsed != null && parsed.activities != null) {
                    for (ActivityInfo a : parsed.activities) {
                        if (a != null && a.name != null) hostedActivities.put(a.name, a);
                        if (a != null && (act.equals(a.name) || (pkg + act).equals(a.name))) {
                            parsedActivity = a;
                        }
                    }
                }
            }
        }
        ApplicationInfo appInfo = isolated != null ? isolated.appInfo()
                : applicationInfoFor(pkg, System.getenv("ALR_APP_PKG"), apk);
        if (appInfo == null) throw new IllegalStateException("No ApplicationInfo for " + pkg);
        Configuration config = new Configuration();
        config.setToDefaults();
        config.fontScale = 1.0f;
        Rotation.launch(parsedActivity);
        Rotation.describeFrame(config, DENSITY);
        Rotation.inForce(config);
        // A device never leaves these undefined. AppCompat sets the night mode it was told on the
        // activity, reads it back and starts over while the two differ.
        config.uiMode = Configuration.UI_MODE_TYPE_NORMAL | Configuration.UI_MODE_NIGHT_NO;
        config.touchscreen = Configuration.TOUCHSCREEN_FINGER;
        config.screenLayout = screenLayout(Math.max(config.screenWidthDp, config.screenHeightDp),
                config.smallestScreenWidthDp);
        config.setLocale(java.util.Locale.US);

        Class<?> compatCls = Class.forName("android.content.res.CompatibilityInfo");
        Object compat = getStatic(compatCls, "DEFAULT_COMPATIBILITY_INFO");
        // The app's manifest ContentProviders (androidx.startup, compose-resources, ...) are
        // instantiated by ActivityThread.handleBindApplication from this list.
        // Providers are published to the activity manager as parcels; a host app with hundreds of manifest
        // meta-data entries (GmsCore: ~120 KB each) would overflow the binder limit across a dozen providers.
        ApplicationInfo providerApp = appInfo;
        if (appInfo.metaData != null && appInfo.metaData.size() > 32) {
            providerApp = new ApplicationInfo(appInfo);
            providerApp.metaData = null;
        }
        if (hosted && provider == null) for (ProviderInfo p : sideProviders) {
            p.applicationInfo = providerApp;
            hostedProviders.put(pkg + "/" + p.name, p);
        }
        final ApplicationInfo lookupApp = providerApp;
        // As on a phone, a name belongs to the first provider in the manifest that claims it.
        java.util.Set<String> taken = new java.util.HashSet<>();
        parsedProviders.removeIf(p -> {
            if (p.authority == null) return false;
            StringBuilder own = new StringBuilder();
            for (String a : p.authority.split(";")) if (taken.add(a)) own.append(own.length() == 0 ? "" : ";").append(a);
            if (own.length() == 0) Log.w(TAG, "provider " + p.name + " skipped, its name is taken: " + p.authority);
            if (own.length() == 0) { // not started, but the app can still look it up (androidx.startup does)
                p.applicationInfo = lookupApp;
                shadowedProviders.put(pkg + "/" + p.name, p);
                return true;
            }
            p.authority = own.toString();
            return false;
        });
        for (ProviderInfo p : parsedProviders) {
            p.applicationInfo = providerApp;
            p.processName = provider != null ? provider : appInfo.processName;
            hostedProviders.put(pkg + "/" + p.name, p); // several packages (app + microG) share this map: class names collide
            if (System.getenv("ALR_DEBUG_PROVIDERS") != null && p.metaData != null
                    && p.metaData.containsKey("android.support.FILE_PROVIDER_PATHS")) {
                try {
                    android.content.pm.PackageManager dpm = packageManagerForArchive();
                    int rid = p.metaData.getInt("android.support.FILE_PROVIDER_PATHS");
                    Log.i(TAG, "xml probe: pkg=" + p.packageName + " src=" + providerApp.sourceDir + " splits="
                            + java.util.Arrays.toString(providerApp.splitSourceDirs));
                    android.content.res.Resources r = dpm.getResourcesForApplication(providerApp);
                    Log.i(TAG, "xml probe: resources=" + r + " name=" + r.getResourceName(rid));
                    Log.i(TAG, "xml probe: pm.getXml=" + dpm.getXml(p.packageName, rid, providerApp));
                    Parcel rt = Parcel.obtain();
                    p.writeToParcel(rt, 0); rt.setDataPosition(0);
                    ProviderInfo back = ProviderInfo.CREATOR.createFromParcel(rt); rt.recycle();
                    Log.i(TAG, "xml probe: roundtrip meta=" + back.metaData + " pkg=" + back.packageName
                            + " uid=" + back.applicationInfo.uid + " myUid=" + android.os.Process.myUid()
                            + " public=" + back.applicationInfo.publicSourceDir + " src=" + back.applicationInfo.sourceDir
                            + " splitsPub=" + java.util.Arrays.toString(back.applicationInfo.splitPublicSourceDirs));
                } catch (Throwable t) { Log.w(TAG, "xml probe failed", t); }
            }
            if (System.getenv("ALR_DEBUG_PROVIDERS") != null)
                Log.i(TAG, "provider " + p.name + " authority=" + p.authority + " metaData="
                        + (p.metaData == null ? "null" : p.metaData.keySet() + " " + p.metaData));
        }
        Object providerList = makeProviderInfoList(parsedProviders);

        Method bind = null;
        for (Method m : proxyCls.getMethods()) {
            if (m.getName().equals("bindApplication")) { bind = m; break; }
        }
        if (bind == null) throw new RuntimeException("bindApplication method not found");
        RandomAccessFile shm = new RandomAccessFile("/data/alr-framework/shmem" + (provider == null ? "" : "-" + provider.replace('/', '_')) + ".bin", "rw");
        shm.setLength(16384);
        FileDescriptor appMemFd = shm.getFD();
        Object[] bargs = new Object[] {
            provider != null ? provider : pkg, appInfo, null, null, Boolean.FALSE, providerList, null, null, null, null, null,
            0, Boolean.FALSE, Boolean.FALSE, Boolean.FALSE, Boolean.FALSE,
            config, compat, null, new Bundle(), "alr", null, null,
            CompatChanges.disabledFor(appInfo.targetSdkVersion), new long[0], null, appMemFd, 0L, 0L
        };
        Log.i(TAG, "calling bindApplication params=" + bind.getParameterCount());
        bind.invoke(proxy, bargs);
        shm.close(); // the parcel carries its own duplicate
        Log.i(TAG, "bindApplication sent");
        if (isolated != null) {
            isolated.attached(proxy, compat, appThread);
            return;
        }
        ServiceBinding.attached(provider != null ? provider : pkg, proxy, compat, appThread);
        if (provider != null) return;
        HOST_BOUND.countDown();

        launchProxy = proxy;
        launchProxyCls = proxyCls;
        launchAppInfo = appInfo;
        launchConfig = config;
        launchPkg = pkg;
        launchActivity(act, GoogleSignIn.request(), null, null, -1);
        scheduleRender();
    }

    /** Launch `act` of the hosted app through the app thread (LaunchActivityItem). */
    private static int activityTaskCall(String name) {
        try {
            return (Integer) getStatic(Class.forName("android.app.IActivityTaskManager$Stub"), "TRANSACTION_" + name);
        } catch (Throwable t) {
            return -1;
        }
    }

    /** Start an activity of the app, or do what comes closest to starting one of another app. */
    /** START_SUCCESS, or the code that makes the caller throw ActivityNotFoundException. */
    private static int startActivity(String launchPkg, Intent target, IBinder resultTo, String who, int request) {
        String cls = target == null || target.getComponent() == null ? ServiceBinding.ownActivity(target) : target.getComponent().getClassName();
        if (cls != null && cls.startsWith(".")) cls = launchPkg + cls;
        if (cls != null && !cls.contains(".")) cls = launchPkg + "." + cls;
        if (LiveWallpaper.asked(target)) {
            cls = LiveWallpaper.ACTIVITY;
            ActivityInfo ai = new ActivityInfo();
            ai.theme = android.R.style.Theme_Black_NoTitleBar_Fullscreen;
            hostedActivities.putIfAbsent(cls, ai);
        }
        if (cls != null && hostedActivities.containsKey(cls)) {
            Log.i(TAG, "startActivity -> " + cls);
            if (cls.contains("Crash") && target.getExtras() != null) {
                // Crash-reporter activities carry the stack trace: surface it.
                for (String k : target.getExtras().keySet())
                    Log.w(TAG, "crash-report extra " + k + " = " + target.getExtras().get(k));
            }
            final String name = cls;
            new Thread(() -> {
                try {
                    launchActivity(name, target, resultTo, who, request);
                } catch (Throwable t) {
                    Log.e(TAG, "startActivity launch failed", t);
                }
            }, "alr-start-activity").start();
        } else if (GoogleSignIn.start(target, (code, data) -> BackStack.answer(resultTo, who, request, code, data))) {
            Log.i(TAG, "startActivity: Google's sign-in window");
        } else if (Packages.startActivity(target)) {
            Log.i(TAG, "startActivity outside the app: " + target.getAction());
        } else if (Accounts.choice(target) != null) {
            BackStack.answer(resultTo, who, request, android.app.Activity.RESULT_OK, Accounts.choice(target));
        } else if (Packages.settings(target, () -> BackStack.cancelled(resultTo, who, request))) {
            Log.i(TAG, "startActivity: a question about permissions instead of settings");
        } else if (Desktop.pick(target, (code, data) -> BackStack.answer(resultTo, who, request, code, data))) {
            Log.i(TAG, "startActivity: the desktop's file dialog");
        } else if (Desktop.startActivity(target)) {
            Log.i(TAG, "startActivity on the desktop: " + target.getAction());
            BackStack.cancelled(resultTo, who, request);
        } else if (target != null && "android.content.pm.action.REQUEST_PERMISSIONS".equals(target.getAction())) {
            // Runtime permission request. Deliver a result in any case so the app does not wait forever: what the
            // user or `alr grant` allowed (nothing is approved on the user's behalf).
            String[] names = target.getStringArrayExtra("android.content.pm.extra.REQUEST_PERMISSIONS_NAMES");
            Log.i(TAG, "permission request code=" + request + " " + java.util.Arrays.toString(names));
            mainHandler().post(() -> {
                try {
                    Object act = BackStack.activityOf(resultTo); // the one asking; others may be above it by now
                    if (act == null) act = findActivity();
                    if (act instanceof android.app.Activity && names != null)
                        BackStack.permissions((android.app.Activity) act, request, names);
                } catch (Exception e) { Log.e(TAG, "permission request failed", e); }
            });
        } else {
            Log.w(TAG, "startActivity ignored (not an own explicit activity): " + target
                    + " cls=" + cls + " known=" + hostedActivities.keySet());
            String action = target == null || target.getAction() == null ? "" : target.getAction();
            boolean implicit = target != null && target.getComponent() == null && target.getPackage() == null;
            // A phone always has Settings, a file picker and a home screen, so apps do not expect to miss them.
            if (implicit && !action.startsWith("android.settings.") && !action.startsWith("android.intent.action.")
                    && !action.startsWith("android.provider.") && !action.startsWith("android.media.action.")
                    && !action.startsWith("com.google.") && !action.startsWith("com.android."))
                return -91; // START_INTENT_NOT_RESOLVED
            BackStack.cancelled(resultTo, who, request);
        }
        return 0;
    }

    static void launchActivity(String act, Intent fromIntent, IBinder resultTo, String who, int request)
            throws Exception {
        final Object proxy = launchProxy;
        final Class<?> proxyCls = launchProxyCls;
        final ApplicationInfo appInfo = launchAppInfo;
        final Configuration config = launchConfig;
        final String pkg = launchPkg;
        ActivityInfo declared = hostedActivities.get(act);
        ActivityInfo ai = declared != null ? new ActivityInfo(declared) : new ActivityInfo();
        ai.name = act;
        if (ai.theme == 0 && hostedAppTheme != 0) ai.theme = hostedAppTheme; // inherit <application android:theme>
        // The runtime renders in software (no RenderThread/Choreographer): never request HWUI.
        ai.flags &= ~ActivityInfo.FLAG_HARDWARE_ACCELERATED;
        ai.applicationInfo = appInfo;
        ai.exported = true;
        ai.enabled = true;
        ai.taskAffinity = pkg;
        ai.launchMode = 0;
        setField(ai, "packageName", pkg);

        Intent intent = fromIntent != null ? new Intent(fromIntent)
                : new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER); // as from a launcher
        intent.setClassName(pkg, act);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);

        IBinder token = newActivityToken();
        BackStack.push(token, resultTo, who, request);
        IBinder assist = new Binder();
        IBinder shareable = new Binder();
        IBinder initialCaller = new Binder();
        Object awi = makeActivityWindowInfo();

        Class<?> accStub = Class.forName("android.app.IActivityClientController$Stub");
        final int T_GET_DISPLAY_ID = (Integer) getStatic(accStub, "TRANSACTION_getDisplayId");
        final int T_FINISH = (Integer) getStatic(accStub, "TRANSACTION_finishActivity");
        final int T_FINISH_AFFINITY = (Integer) getStatic(accStub, "TRANSACTION_finishActivityAffinity");
        final int T_TO_BACK = (Integer) getStatic(accStub, "TRANSACTION_moveActivityTaskToBack");
        final int T_BACK = (Integer) getStatic(accStub, "TRANSACTION_onBackPressed");
        final int T_CALLER = (Integer) getStatic(accStub, "TRANSACTION_getCallingActivity");
        final int T_CALLER_PACKAGE = (Integer) getStatic(accStub, "TRANSACTION_getCallingPackage");
        final int T_GET_ORIENTATION = (Integer) getStatic(accStub, "TRANSACTION_getRequestedOrientation");
        final int T_ORIENTATION = (Integer) getStatic(accStub, "TRANSACTION_setRequestedOrientation");
        Binder acc = new Binder() {
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                    throws RemoteException {
                Log.i(TAG, "activityClient txn code=" + code + " " + SystemStubs.methodName("android.app.IActivityClientController", code));
                if (code == T_GET_DISPLAY_ID) {
                    data.enforceInterface("android.app.IActivityClientController");
                    data.readStrongBinder();
                    reply.writeNoException();
                    reply.writeInt(0);
                    return true;
                }
                if (code == T_CALLER || code == T_CALLER_PACKAGE) {
                    data.enforceInterface("android.app.IActivityClientController");
                    ComponentName caller = BackStack.caller(data.readStrongBinder());
                    reply.writeNoException();
                    if (code == T_CALLER) reply.writeTypedObject(caller, 0);
                    else reply.writeString(caller == null ? null : caller.getPackageName());
                    return true;
                }
                if (code == T_TO_BACK) { // apps ask again and again when told it did not happen
                    data.enforceInterface("android.app.IActivityClientController");
                    boolean gone = Navigation.toBack(data.readStrongBinder(), data.readInt() != 0);
                    reply.writeNoException();
                    reply.writeInt(gone ? 1 : 0);
                    return true;
                }
                if (code == T_BACK) {
                    data.enforceInterface("android.app.IActivityClientController");
                    Navigation.pressed(data.readStrongBinder(), data.readStrongBinder());
                    if (reply != null) reply.writeNoException();
                    return true;
                }
                if (code == T_ORIENTATION) {
                    data.enforceInterface("android.app.IActivityClientController");
                    Rotation.request(data.readStrongBinder(), data.readInt());
                    if (reply != null) reply.writeNoException();
                    return true;
                }
                if (code == T_GET_ORIENTATION) {
                    data.enforceInterface("android.app.IActivityClientController");
                    Integer asked = Rotation.requested(data.readStrongBinder());
                    reply.writeNoException();
                    reply.writeInt(asked != null ? asked : ai.screenOrientation);
                    return true;
                }
                if (code == T_FINISH || code == T_FINISH_AFFINITY) {
                    data.enforceInterface("android.app.IActivityClientController");
                    IBinder which = data.readStrongBinder();
                    boolean done = code == T_FINISH_AFFINITY ? BackStack.finishAffinity(which)
                            : BackStack.finish(which, data.readInt(), data.readTypedObject(Intent.CREATOR));
                    reply.writeNoException();
                    reply.writeInt(done ? 1 : 0);
                    return true;
                }
                SystemStubs.unhandled("activityClient", "android.app.IActivityClientController", code);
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
        if ("1".equals(System.getenv("ALR_DEBUG_SERVICES"))) {
            try {
                Class<?> at = Class.forName("android.app.ActivityThread");
                android.content.Context c = (android.content.Context) at.getMethod("currentApplication").invoke(null);
                if (c == null) c = (android.content.Context) at.getMethod("getSystemContext")
                        .invoke(at.getMethod("currentActivityThread").invoke(null));
                try {
                    Field mf2 = Class.forName("android.app.SystemServiceRegistry").getDeclaredField("SYSTEM_SERVICE_FETCHERS");
                    mf2.setAccessible(true);
                    Object wf = ((java.util.Map<?, ?>) mf2.get(null)).get("wifi");
                    Log.i(TAG, "wifi fetcher " + wf.getClass().getName());
                    for (Method m : wf.getClass().getDeclaredMethods()) Log.i(TAG, "  fetcher method " + m);
                    Object direct = wf.getClass().getMethod("getService", Class.forName("android.app.ContextImpl")).invoke(wf, c);
                    Log.i(TAG, "wifi direct getService -> " + direct);
                } catch (Throwable t) { Log.w(TAG, "wifi introspection " + t, t); }
                try {
                    for (java.lang.reflect.Constructor<?> k : Class.forName("android.net.wifi.WifiManager").getDeclaredConstructors())
                        Log.i(TAG, "  WifiManager ctor " + k);
                } catch (Throwable t) { Log.w(TAG, "WifiManager class " + t); }
                for (String n : new String[]{"wifi", "connectivity", "phone", "location", "power"}) {
                    try { Log.i(TAG, "svc " + n + " -> " + (c == null ? "no-app" : c.getSystemService(n))); }
                    catch (Throwable t) { Log.w(TAG, "svc " + n + " threw " + t, t); }
                }
            } catch (Throwable t) { Log.w(TAG, "svc probe failed " + t); }
        }
        Log.i(TAG, "calling scheduleTransaction");
        sched.invoke(proxy, ct);
        Log.i(TAG, "scheduleTransaction sent");
    }

    /** Where views send key clicks and vibrations: there is nothing here to click or vibrate. */
    private static final Object ROOT_CALLBACKS = rootCallbacks();
    private static Object rootCallbacks() {
        try {
            Class<?> type = Class.forName("android.view.View$AttachInfo$Callbacks");
            return java.lang.reflect.Proxy.newProxyInstance(MiniRuntime.class.getClassLoader(), new Class<?>[] {type}, (p, m, args) -> {
                switch (m.getName()) {
                    case "equals": return p == args[0];
                    case "hashCode": return System.identityHashCode(p);
                    case "toString": return "ALR root callbacks";
                    default: return m.getReturnType() == boolean.class ? false : null;
                }
            });
        } catch (ReflectiveOperationException | IllegalArgumentException e) {
            Log.w(TAG, "root callbacks: " + e);
            return null;
        }
    }

    static Object findActivity() throws Exception {
        Class<?> atCls = Class.forName("android.app.ActivityThread");
        Object at = atCls.getMethod("currentActivityThread").invoke(null);
        if (at == null) return null;
        Field f = atCls.getDeclaredField("mActivities");
        f.setAccessible(true);
        Object map = f.get(at);
        Object first = null;
        IBinder latestToken = BackStack.top();
        if (map instanceof java.util.Map && latestToken != null) {
            Object rec = ((java.util.Map<?, ?>) map).get(latestToken);
            if (rec == null && "1".equals(System.getenv("ALR_DEBUG_ACTIVITIES"))) {
                StringBuilder sb = new StringBuilder("latest=" + latestToken + " keys:");
                for (Object k : ((java.util.Map<?, ?>) map).keySet()) sb.append(' ').append(k);
                Log.i(TAG, sb.toString());
            }
            if (rec != null) {
                try {
                    Field af = rec.getClass().getDeclaredField("activity");
                    af.setAccessible(true);
                    Object a = af.get(rec);
                    if (a != null) return a;
                } catch (Throwable ignored) {}
            }
        }
        if (map instanceof java.util.Map) {
            for (Object rec : ((java.util.Map<?, ?>) map).values()) {
                try {
                    Field af = rec.getClass().getDeclaredField("activity");
                    af.setAccessible(true);
                    Object a = af.get(rec);
                    if (a == null) continue;
                    // A launcher Java activity can briefly share the map with the
                    // real NativeActivity; always prefer the native activity.
                    if (a instanceof android.app.NativeActivity) return a;
                    if (first == null) first = a;
                } catch (Throwable ignored) {}
            }
        }
        return first;
    }

    /** After the Activity has been launched, render it:
     *  - Java views: measure/layout/draw DecorView into ARGB Bitmap -> frame.png/frame.rgba.
     *  - NativeActivity: create an ImageReader Surface (generic Android BufferQueue/ANativeWindow),
     *    deliver natural surface callbacks, poll frames -> frame.rgba for Wayland presentation. */
    static volatile boolean everRendered;

    /** ALR_DEBUG_THREADS=1: 60 s (ALR_DEBUG_THREADS_SECONDS) after start, log the main looper's queue
     *  and every non-idle thread; =all: every thread. Again whenever /data/alr-dump-threads appears, then
     *  with the activities' own dumps and a heap dump. microG's process watches /data/alr-dump-gms. */
    private static boolean microgProcess;

    static void startThreadDiagnostics() {
        final String mode = System.getenv("ALR_DEBUG_THREADS"); // 1: busy threads only, all: every thread
        final boolean all = "all".equals(mode);
        Log.i(TAG, "thread diagnostics " + ("1".equals(mode) || all ? "armed" : "off"));
        if (!"1".equals(mode) && !all) return;
        new Thread(() -> {
            try {
                long delay = 60000;
                try { delay = Long.parseLong(System.getenv("ALR_DEBUG_THREADS_SECONDS")) * 1000; } catch (Exception ignored) {}
                java.io.File now = new java.io.File(microgProcess ? "/data/alr-dump-gms" : "/data/alr-dump-threads");
                for (long due = android.os.SystemClock.uptimeMillis() + delay; ; ) {
                while (!now.delete() && (due == 0 || android.os.SystemClock.uptimeMillis() < due)) Thread.sleep(500);
                boolean asked = due == 0 || android.os.SystemClock.uptimeMillis() < due;
                due = 0;
                if (asked && !microgProcess) dumpActivities();
                android.os.Looper.getMainLooper().dump(new android.util.Printer() {
                    @Override public void println(String x) { Log.w(TAG, "mainq " + x); }
                }, "");
                for (java.util.Map.Entry<Thread, StackTraceElement[]> en : Thread.getAllStackTraces().entrySet()) {
                    Thread.State st = en.getKey().getState();
                    StackTraceElement[] ts = en.getValue();
                    boolean idlePoll = ts.length > 0 && ts[0].getMethodName().equals("nativePollOnce");
                    if (!all && (idlePoll || st == Thread.State.WAITING || st == Thread.State.TIMED_WAITING && ts.length < 3)) continue;
                    StringBuilder tb = new StringBuilder("thread " + en.getKey().getName() + " " + st);
                    for (int i = 0; i < Math.min(ts.length, all ? 16 : 10); i++) tb.append("\n   at ").append(ts[i]);
                    Log.w(TAG, tb.toString());
                }
                }
            } catch (Throwable t) { Log.w(TAG, "thread diagnostics failed: " + t); }
        }, "alr-thread-diag").start();
    }

    /** What `dumpsys activity` prints for each activity (with its fragments), and /data/alr-heap.hprof. */
    private static void dumpActivities() {
        try {
            Object thread = Class.forName("android.app.ActivityThread").getMethod("currentActivityThread").invoke(null);
            java.lang.reflect.Field f = thread.getClass().getDeclaredField("mActivities");
            f.setAccessible(true);
            for (Object record : ((java.util.Map<?, ?>) f.get(thread)).values()) {
                java.lang.reflect.Field af = record.getClass().getDeclaredField("activity");
                af.setAccessible(true);
                android.app.Activity activity = (android.app.Activity) af.get(record);
                java.io.StringWriter out = new java.io.StringWriter();
                java.util.concurrent.CountDownLatch done = new java.util.concurrent.CountDownLatch(1);
                new android.os.Handler(android.os.Looper.getMainLooper()).post(() -> {
                    try { activity.dump("", null, new java.io.PrintWriter(out, true), new String[0]); }
                    catch (Throwable t) { out.append("failed: " + t); }
                    if (activity.getWindow().peekDecorView() != null) dumpViews(activity.getWindow().peekDecorView(), 0);
                    done.countDown();
                });
                done.await(5, java.util.concurrent.TimeUnit.SECONDS);
                for (String line : out.toString().split("\n")) Log.w(TAG, "dump " + line);
            }
            android.os.Debug.dumpHprofData("/data/alr-heap.hprof");
            Log.w(TAG, "dump finished");
        } catch (Throwable t) { Log.w(TAG, "activity dump failed: " + t); }
    }

    /** The platform's size classes (Configuration.reduceScreenLayout), from the screen's dp. */
    private static int screenLayout(int longDp, int shortDp) {
        int size = longDp < 470 ? Configuration.SCREENLAYOUT_SIZE_SMALL
                : longDp >= 960 && shortDp >= 720 ? Configuration.SCREENLAYOUT_SIZE_XLARGE
                : longDp >= 640 && shortDp >= 480 ? Configuration.SCREENLAYOUT_SIZE_LARGE
                : Configuration.SCREENLAYOUT_SIZE_NORMAL;
        boolean isLong = longDp >= 470 && longDp * 3 / 5 >= shortDp - 1;
        return size | (isLong ? Configuration.SCREENLAYOUT_LONG_YES : Configuration.SCREENLAYOUT_LONG_NO);
    }

    /** ALR_DEBUG_HEAP_MB=n: when the Java heap passes n MB, log what the running threads do (three
     *  times, 300 ms apart) and write /data/alr-heap.hprof. */
    static void startHeapWatch() {
        final String limit = System.getenv("ALR_DEBUG_HEAP_MB");
        if (limit == null) return;
        Thread t = new Thread(() -> {
            try {
                Runtime rt = Runtime.getRuntime();
                long bytes = Long.parseLong(limit) << 20;
                while (rt.totalMemory() - rt.freeMemory() < bytes) Thread.sleep(50);
                for (int n = 0; n < 3; n++) {
                    for (java.util.Map.Entry<Thread, StackTraceElement[]> en : Thread.getAllStackTraces().entrySet()) {
                        if (en.getKey().getState() != Thread.State.RUNNABLE || en.getValue().length == 0) continue;
                        StringBuilder b = new StringBuilder("heap watch " + n + " " + en.getKey().getName());
                        for (int i = 0; i < Math.min(en.getValue().length, 24); i++) b.append("\n   at ").append(en.getValue()[i]);
                        Log.w(TAG, b.toString());
                    }
                    Thread.sleep(300);
                }
                android.os.Debug.dumpHprofData("/data/alr-heap.hprof");
                Log.w(TAG, "heap watch: heap written");
            } catch (Throwable e) { Log.w(TAG, "heap watch failed: " + e); }
        }, "alr-heap-watch");
        t.setDaemon(true);
        t.start();
    }

    /** ALR_DEBUG_BINDERFD=1: poll the process's /dev/binder descriptor; when it stops being binder, dump every thread. */
    static void startBinderFdWatch() {
        if (!"1".equals(System.getenv("ALR_DEBUG_BINDERFD"))) return;
        Thread t = new Thread(() -> {
            try {
                String fd = null;
                while (fd == null) {
                    java.io.File[] fds = new java.io.File("/proc/self/fd").listFiles();
                    if (fds != null) for (java.io.File f : fds) {
                        try { if (java.nio.file.Files.readSymbolicLink(f.toPath()).toString().equals("/dev/binder")) fd = f.getName(); }
                        catch (Throwable ignored) {}
                    }
                    if (fd == null) Thread.sleep(20);
                }
                Log.i(TAG, "binder fd watch: fd " + fd);
                java.nio.file.Path link = java.nio.file.Paths.get("/proc/self/fd/" + fd);
                while (true) {
                    String now;
                    try { now = java.nio.file.Files.readSymbolicLink(link).toString(); } catch (Throwable x) { now = "<closed>"; }
                    if (!now.equals("/dev/binder")) {
                        StringBuilder near = new StringBuilder();
                        for (int n = Integer.parseInt(fd) - 3; n <= Integer.parseInt(fd) + 4; n++) {
                            String tgt; try { tgt = java.nio.file.Files.readSymbolicLink(java.nio.file.Paths.get("/proc/self/fd/" + n)).toString(); } catch (Throwable x) { tgt = "-"; }
                            near.append(' ').append(n).append("->").append(tgt);
                        }
                        Log.w(TAG, "binder fd " + fd + " is now " + now + " (recheck "
                                + (new java.io.File("/proc/self/fd/" + fd).exists()) + ") neighbours:" + near + "; threads:");
                        for (java.util.Map.Entry<Thread, StackTraceElement[]> en : Thread.getAllStackTraces().entrySet()) {
                            StackTraceElement[] ts = en.getValue();
                            StringBuilder tb = new StringBuilder(" thread " + en.getKey().getName() + " " + en.getKey().getState());
                            for (int i = 0; i < Math.min(ts.length, 6); i++) tb.append("\n   at ").append(ts[i]);
                            Log.w(TAG, tb.toString());
                        }
                        return;
                    }
                    Thread.sleep(1);
                }
            } catch (Throwable x) { Log.w(TAG, "binder fd watch failed: " + x); }
        }, "alr-binderfd-watch");
        t.setDaemon(true);
        t.start();
    }

    static void scheduleRender() {
        startBinderFdWatch();
        startThreadDiagnostics();
        startHeapWatch();
        // Watchdog: a blocked main thread leaves no frame and no error; say where it is stuck.
        new Thread(() -> {
            try {
                for (int round = 0; round < 60 && !everRendered; round++) {
                    for (int waited = 0; waited < (round == 0 ? 40 : 60) && !everRendered; waited++) Thread.sleep(500);
                    if (everRendered) break;
                    StringBuilder sb = new StringBuilder("no frame rendered after " + (round == 0 ? 20 : 20 + 30 * round)
                            + "s; main thread stack:");
                    StackTraceElement[] st = android.os.Looper.getMainLooper().getThread().getStackTrace();
                    for (int i = 0; i < Math.min(st.length, 14); i++) sb.append("\n   at ").append(st[i]);
                    Log.w(TAG, sb.toString());
                    if (round == 2) { // 80s in: dump every thread once, to find who holds what the main thread waits on
                        for (java.util.Map.Entry<Thread, StackTraceElement[]> en : Thread.getAllStackTraces().entrySet()) {
                            StringBuilder tb = new StringBuilder("thread " + en.getKey().getName() + " " + en.getKey().getState());
                            StackTraceElement[] ts = en.getValue();
                            for (int i = 0; i < Math.min(ts.length, 12); i++) tb.append("\n   at ").append(ts[i]);
                            Log.w(TAG, tb.toString());
                        }
                    }
                }
            } catch (InterruptedException ignored) {}
        }, "alr-render-watchdog").start();
        new Thread(() -> {
            try {
                Object nativeActivity = null;
                boolean javaDecorPosted = false;
                for (int i = 0; i < 100; i++) {
                    Thread.sleep(100);
                    Object activity = findActivity();
                    if (activity instanceof android.app.NativeActivity) {
                        nativeActivity = activity;
                        break;
                    }
                    if (activity != null && !javaDecorPosted) {
                        // Paint the Java launcher decor as a startup fallback but
                        // keep polling: the real NativeActivity replaces it.
                        javaDecorPosted = true;
                        android.os.Handler handler = new SystemStubs.RuntimeHandler(android.os.Looper.getMainLooper());
                        handler.post(() -> DecorLoop.start(handler));
                    }
                }
                if (nativeActivity == null) {
                    if (!javaDecorPosted) {
                        Log.w(TAG, "render: no activity in ActivityThread.mActivities");
                    }
                    return;
                }
                android.app.NativeActivity nativeActivityObj = (android.app.NativeActivity) nativeActivity;
                nativeActivityObj.runOnUiThread(() -> {
                    try {
                        // LaunchActivityItem alone stops at onCreate. Native event
                        // loops need START and RESUME before they process redraws.
                        BackStack.start(nativeActivityObj);
                        startNativeSurface(nativeActivityObj);
                    } catch (Throwable t) {
                        Log.e(TAG, "native lifecycle failed", t);
                    }
                });
            } catch (Throwable t) {
                Log.e(TAG, "render setup failed", t);
            }
        }, "alr-render").start();
    }

    /** Without a ViewRootImpl nothing attaches the decor: give it a bare AttachInfo so Views that
     *  need isAttachedToWindow()/onAttachedToWindow (Compose, ViewPager, ...) can start. */
    /** Fire a ViewTreeObserver dispatch method on the (attached) content tree's observer. Returns
     *  the boolean result for dispatchOnPreDraw (true = a listener cancelled the draw). */
    static boolean dispatchTreeObserver(View decor, String method) {
        try {
            View target = decor;
            if (decor instanceof android.view.ViewGroup && ((android.view.ViewGroup) decor).getChildCount() > 0)
                target = ((android.view.ViewGroup) decor).getChildAt(0);
            Object vto = target.getViewTreeObserver();
            Method m = vto.getClass().getMethod(method);
            m.setAccessible(true);
            Object r = m.invoke(vto);
            return r instanceof Boolean && (Boolean) r;
        } catch (Throwable t) {
            Log.w(TAG, "tree observer " + method + " failed: " + t);
            return false;
        }
    }

    private static void describe(StringBuilder sb, String what, android.graphics.drawable.Drawable d) {
        if (d == null) return;
        sb.append(what).append(d.getClass().getSimpleName()).append('/').append(d.getAlpha());
        if (d instanceof android.graphics.drawable.ColorDrawable)
            sb.append('#').append(Integer.toHexString(((android.graphics.drawable.ColorDrawable) d).getColor()));
    }

    static void dumpViews(View v, int depth) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < depth; i++) sb.append("  ");
        sb.append(v.getClass().getSimpleName()).append(' ').append(v.getWidth()).append('x').append(v.getHeight())
                .append(" vis=").append(v.getVisibility()).append(" alpha=").append(v.getAlpha())
                .append(" at=").append(v.getX()).append(',').append(v.getY());
        if (v.isLayoutRequested()) sb.append(" layout-requested");
        if (v.getZ() != 0) sb.append(" z=").append(v.getZ());
        if (v.getLayerType() != 0) sb.append(" layer=").append(v.getLayerType());
        if (v.getScrollX() != 0 || v.getScrollY() != 0) sb.append(" scroll=").append(v.getScrollX()).append(',').append(v.getScrollY());
        try {
            if (v.getId() != View.NO_ID) sb.append(" id=").append(v.getResources().getResourceEntryName(v.getId()));
        } catch (Exception ignored) {} // made by the app at run time
        describe(sb, " bg=", v.getBackground());
        describe(sb, " fg=", v.getForeground());
        if (v instanceof android.webkit.WebView) {
            android.webkit.WebView web = (android.webkit.WebView) v;
            if ("1".equals(System.getenv("ALR_DEBUG_WEBVIEW"))) // DevTools on @webview_devtools_remote_<pid>
                android.webkit.WebView.setWebContentsDebuggingEnabled(true);
            String url = web.getUrl();
            int query = url == null ? -1 : url.indexOf('?'); // queries can carry tickets
            sb.append(" url=").append(query < 0 ? url : url.substring(0, query)).append(" progress=")
                    .append(web.getProgress()).append(" content=").append(web.getContentHeight())
                    .append(" window=").append(web.getWindowVisibility()).append(" focus=").append(web.hasWindowFocus());
        }
        Log.i(TAG, "VIEW " + sb);
        if (v instanceof android.view.ViewGroup && depth < 40) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) dumpViews(g.getChildAt(i), depth + 1);
        }
    }

    static final boolean TRACE_WINDOW = "1".equals(System.getenv("ALR_TRACE_WINDOW"));
    static Field fieldInHierarchy(Class<?> c, String name) throws NoSuchFieldException {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try { return k.getDeclaredField(name); } catch (NoSuchFieldException ignored) {}
        }
        throw new NoSuchFieldException(name);
    }

    static boolean sensorStubbed;
    /** There is no sensorservice and SystemSensorManager's native constructor blocks forever
     *  waiting for it. Serve a SensorManager that reports no sensors (what apps on sensor-less
     *  devices already handle). Built without running its constructor. */
    static synchronized void installNoSensorManager() {
        if (sensorStubbed) return;
        sensorStubbed = true;
        try {
            Class<?> ssm = Class.forName("android.hardware.SystemSensorManager");
            Field uf = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            Object unsafe = uf.get(null);
            final Object mgr = unsafe.getClass().getMethod("allocateInstance", Class.class).invoke(unsafe, ssm);
            // The constructor never ran: give every collection field an empty instance.
            for (Class<?> k = ssm; k != null && k != Object.class; k = k.getSuperclass()) {
                for (Field fl : k.getDeclaredFields()) {
                    if (java.lang.reflect.Modifier.isStatic(fl.getModifiers())) continue;
                    Class<?> t = fl.getType();
                    Object empty = null;
                    try {
                        if (t == java.util.HashMap.class || t == java.util.Map.class) empty = new java.util.HashMap<Object, Object>();
                        else if (t == java.util.ArrayList.class || t == java.util.List.class) empty = new java.util.ArrayList<Object>();
                        else if (t == android.util.SparseArray.class) empty = new android.util.SparseArray<Object>();
                        else if (t == java.util.concurrent.CopyOnWriteArrayList.class) empty = new java.util.concurrent.CopyOnWriteArrayList<Object>();
                        if (empty != null) { fl.setAccessible(true); if (fl.get(mgr) == null) fl.set(mgr, empty); }
                    } catch (Throwable ignored) {}
                }
            }
            if ("1".equals(System.getenv("ALR_DEBUG_ACTIVITIES"))) {
                for (Class<?> k = ssm; k != null && k != Object.class; k = k.getSuperclass())
                    for (Field fl : k.getDeclaredFields()) Log.i(TAG, "SM field " + k.getSimpleName() + "." + fl.getName() + " : " + fl.getType().getSimpleName());
            }
            Class<?> reg = Class.forName("android.app.SystemServiceRegistry");
            Field mf = reg.getDeclaredField("SYSTEM_SERVICE_FETCHERS");
            mf.setAccessible(true);
            @SuppressWarnings("unchecked")
            java.util.Map<String, Object> fetchers = (java.util.Map<String, Object>) mf.get(null);
            Class<?> fetcherC = Class.forName("android.app.SystemServiceRegistry$ServiceFetcher");
            Object fetcher = java.lang.reflect.Proxy.newProxyInstance(fetcherC.getClassLoader(),
                    new Class<?>[]{fetcherC}, (proxy, method, args) -> {
                        if (!method.getName().equals("getService")) return null;
                        try { // the fetcher is handed the requesting context
                            Field cf = fieldInHierarchy(ssm, "mContext");
                            cf.setAccessible(true);
                            if (cf.get(mgr) == null && args != null && args.length > 0) cf.set(mgr, args[0]);
                            Field lf = fieldInHierarchy(ssm, "mMainLooper");
                            lf.setAccessible(true);
                            lf.set(mgr, android.os.Looper.getMainLooper());
                        } catch (Throwable ignored) {}
                        return mgr;
                    });
            fetchers.put(android.content.Context.SENSOR_SERVICE, fetcher);
            Log.i(TAG, "no-sensor SensorManager installed");
            // The wifi module's fetcher yields null here; build the manager over the dummy "wifi" binder
            // (an offline, empty-reply service) so apps that null-check getSystemService("wifi") proceed.
            try {
                Class<?> wmC = Class.forName("android.net.wifi.WifiManager");
                Class<?> iwmC = Class.forName("android.net.wifi.IWifiManager");
                Class<?> iwmStub = Class.forName("android.net.wifi.IWifiManager$Stub");
                Method asIface = iwmStub.getMethod("asInterface", IBinder.class);
                java.lang.reflect.Constructor<?> wmCtor = wmC.getConstructor(android.content.Context.class, iwmC);
                final Object[] cache = new Object[1];
                Object wifiFetcher = java.lang.reflect.Proxy.newProxyInstance(fetcherC.getClassLoader(),
                        new Class<?>[]{fetcherC}, (proxy, method, args) -> {
                            if (!method.getName().equals("getService")) return null;
                            synchronized (cache) {
                                if (cache[0] == null) {
                                    IBinder b = (IBinder) Class.forName("android.os.ServiceManager")
                                            .getMethod("getService", String.class).invoke(null, "wifi");
                                    android.content.Context ctx = (android.content.Context) args[0];
                                    android.content.Context app = ctx.getApplicationContext();
                                    cache[0] = wmCtor.newInstance(app != null ? app : ctx, asIface.invoke(null, b));
                                }
                                return cache[0];
                            }
                        });
                fetchers.put("wifi", wifiFetcher);
            } catch (Throwable t) {
                Log.w(TAG, "wifi fetcher install failed: " + t);
            }
            Log.i(TAG, "service fetchers: " + fetchers.size() + " wifi=" + fetchers.containsKey("wifi")
                    + " connectivity=" + fetchers.containsKey("connectivity"));
        } catch (Throwable t) {
            Log.e(TAG, "sensor stub failed", t);
        }
    }

    private static final java.util.Map<IBinder, Object> WINDOW_IDS = new java.util.concurrent.ConcurrentHashMap<>();
    /** What View.getWindowId tells windows apart by. */
    private static Object windowId(IBinder window) {
        try {
            Class<?> idC = Class.forName("android.view.IWindowId");
            Binder binder = new Binder();
            return java.lang.reflect.Proxy.newProxyInstance(idC.getClassLoader(), new Class<?>[] {idC}, (proxy, method, args) ->
                    method.getName().equals("asBinder") ? binder : method.getName().equals("isFocused") ? (Object) true : null);
        } catch (ClassNotFoundException e) { return null; }
    }

    static boolean windowSessionStubbed;
    /** No WindowManagerService: give WindowManagerGlobal an inert IWindowSession so ViewRootImpl
     *  (decor attach, Dialog/PopupWindow/Toast windows) can be created and setView()'d. */
    static synchronized void installWindowSessionStub() {
        if (windowSessionStubbed) return;
        windowSessionStubbed = true;
        try {
            Class<?> sessionC = Class.forName("android.view.IWindowSession");
            Object session = java.lang.reflect.Proxy.newProxyInstance(sessionC.getClassLoader(),
                    new Class<?>[]{sessionC}, (proxy, method, args) -> {
                        String n = method.getName();
                        if (n.equals("asBinder")) return new android.os.Binder();
                        if (TRACE_WINDOW) Log.i(TAG, "windowsession " + n);
                        if (n.startsWith("addToDisplay") && args != null) {
                            // ViewRootImpl.setView wraps the out channel in an InputEventReceiver:
                            // hand it a real (never fed) client channel.
                            try {
                                Class<?> icC = Class.forName("android.view.InputChannel");
                                for (Object a : args) {
                                    if (icC.isInstance(a)) {
                                        Object[] pair = (Object[]) icC.getMethod("openInputChannelPair", String.class)
                                                .invoke(null, "alr-stub");
                                        // transferTo moves ownership of the native channel into the out parameter.
                                        java.lang.reflect.Method mv = null;
                                        for (java.lang.reflect.Method m : icC.getDeclaredMethods()) {
                                            if ((m.getName().equals("copyTo") || m.getName().equals("transferTo"))
                                                    && m.getParameterCount() == 1) { mv = m; break; }
                                        }
                                        if (mv == null) {
                                            StringBuilder sb = new StringBuilder();
                                            for (java.lang.reflect.Method m : icC.getDeclaredMethods()) sb.append(m.getName()).append(' ');
                                            Log.w(TAG, "InputChannel methods: " + sb);
                                        } else {
                                            mv.setAccessible(true);
                                            mv.invoke(pair[1], a);
                                        }
                                    }
                                }
                            } catch (Throwable t) {
                                Log.w(TAG, "stub input channel failed: " + t);
                            }
                            SubWindows.answerFrames(args, frameW, frameH);
                            return 3; // ADD_FLAG_IN_TOUCH_MODE | ADD_FLAG_APP_VISIBLE
                        }
                        if (n.equals("getWindowId")) return WINDOW_IDS.computeIfAbsent((IBinder) args[0], MiniRuntime::windowId);
                        if (n.startsWith("relayout")) SubWindows.answerFrames(args, frameW, frameH);
                        Class<?> rt = method.getReturnType();
                        if (rt == boolean.class) return false;
                        if (rt == int.class) return 0;
                        if (rt == long.class) return 0L;
                        if (rt == float.class) return 0f;
                        return null;
                    });
            Class<?> wmg = Class.forName("android.view.WindowManagerGlobal");
            java.lang.reflect.Field fs = wmg.getDeclaredField("sWindowSession");
            fs.setAccessible(true);
            fs.set(null, session);
            Log.i(TAG, "window session stub installed");
        } catch (Throwable t) {
            Log.e(TAG, "window session stub failed", t);
        }
    }

    /** Debug hook: ALR_POST_LAUNCH_SO=<guest path> loads a native library through the running app's
     *  own class loader (app namespace, so a native bridge sees it), e.g. an ARM64 probe. */
    static boolean postLaunchLoaded;
    static void loadPostLaunchProbe(android.app.Activity activity) {
        String so = System.getenv("ALR_POST_LAUNCH_SO");
        if (so == null || so.isEmpty() || postLaunchLoaded) return;
        postLaunchLoaded = true;
        try {
            Method load0 = Runtime.class.getDeclaredMethod("load0", Class.class, String.class);
            load0.setAccessible(true);
            load0.invoke(Runtime.getRuntime(), activity.getClass(), so);
            Log.i(TAG, "post-launch library loaded: " + so);
        } catch (Throwable t) {
            Log.e(TAG, "post-launch library failed: " + so, t);
        }
    }

    static boolean choreographerShimmed;
    /** There is no SurfaceFlinger vsync source, and Choreographer.doFrame dereferences its (null)
     *  DisplayEventReceiver unconditionally. Every looper thread can have its own Choreographer
     *  (Unity runs one on "UnityChoreographer"), so replace the factory behind
     *  Choreographer.getInstance(): each new instance gets a synthetic vsync. */
    static void installChoreographerShim() {
        if (choreographerShimmed) return;
        choreographerShimmed = true;
        try {
            Class<?> cc = android.view.Choreographer.class;
            for (String name : new String[] {"sThreadInstance", "sSfThreadInstance"}) {
                java.lang.reflect.Field f = cc.getDeclaredField(name);
                f.setAccessible(true);
                final ThreadLocal<?> original = (ThreadLocal<?>) f.get(null);
                java.lang.reflect.Field flags = java.lang.reflect.Field.class.getDeclaredField("accessFlags");
                flags.setAccessible(true);
                flags.setInt(f, f.getModifiers() & ~java.lang.reflect.Modifier.FINAL);
                f.set(null, new ThreadLocal<Object>() {
                    @Override protected Object initialValue() {
                        // The original's initialValue creates the instance (and throws without a looper).
                        Object ch = original.get();
                        shimChoreographer((android.view.Choreographer) ch);
                        return ch;
                    }
                });
            }
            Log.i(TAG, "choreographer shim installed");
        } catch (Throwable t) {
            Log.e(TAG, "choreographer shim failed", t);
        }
        // Main thread: created before the factory was replaced, or created now.
        android.view.Choreographer.getInstance();
    }

    /** Intercept MSG_DO_FRAME on `ch`'s own handler and run the pending frame callbacks at the
     *  display's refresh rate. Without vsync Choreographer posts that message 10 ms after the last
     *  frame, so an early one is put off to the next refresh; frame times lie on that grid. */
    static void shimChoreographer(final android.view.Choreographer ch) {
        try {
            Class<?> cc = android.view.Choreographer.class;
            java.lang.reflect.Field fh = cc.getDeclaredField("mHandler");
            fh.setAccessible(true);
            final android.os.Handler handler = (android.os.Handler) fh.get(ch);
            final java.lang.reflect.Field scheduled = cc.getDeclaredField("mFrameScheduled");
            scheduled.setAccessible(true);
            final java.lang.reflect.Field lastFrame = cc.getDeclaredField("mLastFrameTimeNanos");
            lastFrame.setAccessible(true);
            final java.lang.reflect.Field lockF = cc.getDeclaredField("mLock");
            lockF.setAccessible(true);
            final Object lock = lockF.get(ch);
            // Callbacks take their frame time from mFrameData.
            java.lang.reflect.Field fd = cc.getDeclaredField("mFrameData");
            fd.setAccessible(true);
            final Object frameData = fd.get(ch);
            final java.lang.reflect.Field frameTime = frameData.getClass().getDeclaredField("mFrameTimeNanos");
            frameTime.setAccessible(true);
            final Method doCallbacks = cc.getDeclaredMethod("doCallbacks", int.class, long.class);
            doCallbacks.setAccessible(true);
            java.lang.reflect.Field fcb = android.os.Handler.class.getDeclaredField("mCallback");
            fcb.setAccessible(true);
            final long period = Math.round(1e9 / DISPLAY_REFRESH);
            // Without vsync the next frame is asked for 10 ms after the last one: at most 100 a second. The grid
            // below spaces them.
            cc.getMethod("setFrameDelay", long.class).invoke(null, 0L);
            final long[] last = {0}; // time of the last refresh that ran callbacks
            fcb.set(handler, (android.os.Handler.Callback) msg -> {
                if (msg.what != 0) return false; // only MSG_DO_FRAME
                try {
                    long real = System.nanoTime(), early = last[0] + period - real;
                    if (early > 500_000) {
                        android.os.Message again = handler.obtainMessage(0);
                        again.setAsynchronous(true);
                        handler.sendMessageDelayed(again, Math.max(1, (early + 500_000) / 1_000_000));
                        return true;
                    }
                    long now = last[0] == 0 ? real : last[0] + Math.max(1, (real - last[0]) / period) * period;
                    last[0] = now;
                    synchronized (lock) {
                        scheduled.setBoolean(ch, false);
                        lastFrame.setLong(ch, now);
                        frameTime.setLong(frameData, now);
                    }
                    for (int type = 0; type < 4; type++) doCallbacks.invoke(ch, type, period);
                    // The last kind, COMMIT, hears a later time after a slow frame, so that animations starting
                    // there do not skip ahead. Choreographer reads that time from the vsync receiver it does not
                    // have here and loses the callbacks; so work it out as it does, and keep it from trying.
                    long late = System.nanoTime() - now;
                    if (late >= 2 * period) {
                        now += late - late % period - period;
                        synchronized (lock) {
                            lastFrame.setLong(ch, now);
                            frameTime.setLong(frameData, now);
                        }
                    }
                    doCallbacks.invoke(ch, 4, Long.MAX_VALUE / 4);
                } catch (Throwable t) {
                    Log.e(TAG, "synthetic frame failed", t);
                }
                return true;
            });
        } catch (Throwable t) {
            Log.e(TAG, "choreographer shim failed", t);
        }
    }

    /** Without a ViewRootImpl nothing attaches the decor: give it a bare AttachInfo so Views that
     *  need isAttachedToWindow()/onAttachedToWindow (Compose, ViewPager, ...) can start. */
    static void logChoreographer() {
        try {
            for (java.lang.reflect.Method m : android.view.Choreographer.class.getDeclaredMethods()) {
                if (m.getName().contains("doCallbacks") || m.getName().equals("doFrame")) Log.i(TAG, "CH " + m);
            }
            for (java.lang.reflect.Field f : android.view.Choreographer.class.getDeclaredFields()) {
                Log.i(TAG, "CHF " + f);
            }
        } catch (Throwable t) { Log.e(TAG, "logChoreographer", t); }
    }

    /** What ViewRootImpl is to a decor: the parent that is not a View. Without one View.isShown() is
     *  false in the whole window, so ImageViews keep their animated drawables paused and apps treat
     *  their content as off screen. Layout and drawing need nothing from it: every frame does both. */
    private static android.view.ViewParent rootParent(View decor) {
        return (android.view.ViewParent) java.lang.reflect.Proxy.newProxyInstance(MiniRuntime.class.getClassLoader(),
                new Class<?>[] {android.view.ViewParent.class}, (proxy, method, args) -> {
                    switch (method.getName()) {
                        case "getChildVisibleRect": // (child, rect, offset): clip to the window
                            return ((android.graphics.Rect) args[1]).intersect(0, 0, decor.getWidth(), decor.getHeight());
                        case "focusSearch":
                            return android.view.FocusFinder.getInstance().findNextFocus(
                                    (android.view.ViewGroup) decor, (View) args[0], (Integer) args[1]);
                        case "canResolveLayoutDirection": case "isLayoutDirectionResolved":
                        case "canResolveTextDirection": case "isTextDirectionResolved":
                        case "canResolveTextAlignment": case "isTextAlignmentResolved":
                            return true;
                        case "getTextDirection": return View.TEXT_DIRECTION_FIRST_STRONG;
                        case "getTextAlignment": return View.TEXT_ALIGNMENT_GRAVITY;
                        case "equals": return proxy == args[0];
                        case "hashCode": return System.identityHashCode(proxy);
                        case "toString": return "ALR root of " + decor;
                        case "requestLayout": case "invalidateChild": case "invalidateChildInParent":
                        case "onDescendantInvalidated":
                            DecorLoop.request();
                            return null;
                        default:
                            Class<?> r = method.getReturnType();
                            return r == boolean.class ? (Object) false : r == int.class ? (Object) 0 : null;
                    }
                });
    }

    static void attachDecor(android.app.Activity activity, View decor) {
        if (decor.isAttachedToWindow()) return;
        if (decor instanceof android.view.ViewGroup) {
            android.view.ViewGroup g0 = (android.view.ViewGroup) decor;
            if (g0.getChildCount() > 0 && g0.getChildAt(0).isAttachedToWindow()) return; // already done
        }
        try {
            Class<?> ai = Class.forName("android.view.View$AttachInfo");
            Class<?> cbs = Class.forName("android.view.View$AttachInfo$Callbacks");
            Class<?> sessionC = Class.forName("android.view.IWindowSession");
            Class<?> winC = Class.forName("android.view.IWindow");
            Class<?> vriC = Class.forName("android.view.ViewRootImpl");
            java.lang.reflect.Constructor<?> ctor = ai.getDeclaredConstructor(sessionC, winC,
                    android.view.Display.class, vriC, android.os.Handler.class, cbs, android.content.Context.class);
            ctor.setAccessible(true);
            // AttachInfo's constructor calls window.asBinder(): stand-in IWindow that is only a binder.
            final android.os.Binder binder = new android.os.Binder();
            Object window = java.lang.reflect.Proxy.newProxyInstance(winC.getClassLoader(), new Class<?>[]{winC},
                    (proxy, method, args) -> {
                        if (method.getName().equals("asBinder")) return binder;
                        Class<?> rt = method.getReturnType();
                        if (rt == boolean.class) return false;
                        if (rt == int.class) return 0;
                        return null;
                    });
            installWindowSessionStub();
            Object vri = null;
            try {
                java.lang.reflect.Constructor<?> vc = vriC.getDeclaredConstructor(android.content.Context.class,
                        android.view.Display.class);
                vc.setAccessible(true);
                vri = vc.newInstance(activity, activity.getDisplay());
                SubWindows.setFrames(vri, frameW, frameH);
                Log.i(TAG, "ViewRootImpl created");
            } catch (Throwable t) {
                Log.e(TAG, "ViewRootImpl creation failed", t);
            }
            Object session = Class.forName("android.view.WindowManagerGlobal").getMethod("getWindowSession").invoke(null);
            Object info = ctor.newInstance(session, window, activity.getDisplay(), vri,
                    new android.os.Handler(android.os.Looper.getMainLooper()), ROOT_CALLBACKS, activity);
            Method dispatch = View.class.getDeclaredMethod("dispatchAttachedToWindow", ai, int.class);
            dispatch.setAccessible(true);
            if (decor.getParent() == null) {
                Method assign = View.class.getDeclaredMethod("assignParent", android.view.ViewParent.class);
                assign.setAccessible(true);
                assign.invoke(decor, rootParent(decor));
            }
            // The decor too, not only what is in it: apps post to it and ask it for the window's insets, and
            // attaching it is what calls Activity.onAttachedToWindow.
            if (decor instanceof android.view.ViewGroup) {
                android.view.ViewGroup g = (android.view.ViewGroup) decor;
                dispatch.invoke(decor, info, View.VISIBLE);
                Log.i(TAG, "decor attached: " + decor.isAttachedToWindow());
                // ViewRootImpl would now report window focus (the only window on screen): views
                // (hasWindowFocus) and the activity (onWindowFocusChanged) both see it. Game engines
                // (Unity) do not start rendering without it.
                try {
                    Field hf = ai.getDeclaredField("mHasWindowFocus");
                    hf.setAccessible(true);
                    hf.setBoolean(info, true);
                } catch (Throwable ignored) {}
                decor.dispatchWindowFocusChanged(true); // the decor tells the activity
                Log.i(TAG, "window focus delivered to " + activity.getClass().getName());
            }
        } catch (Throwable t) {
            Log.e(TAG, "attachDecor failed", t);
        }
    }

    /**
     * Measure and lay out, with a second pass for views that asked for layout during the first. Their
     * request stops at a parent that is itself being laid out and then loses its mark, and later requests
     * from below stop at the views still marked: that part of the window would never be laid out again.
     */
    static void layoutDecor(View decor, int w, int h) {
        for (int pass = 0; pass < 2; pass++) {
            decor.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, w, h);
            if (!markPathToRequests(decor)) return;
        }
    }

    /** Mark every ancestor of a view that still wants layout; whether there is one. A view that is GONE
     *  keeps its mark until it is shown, so it does not count. */
    private static boolean markPathToRequests(View v) {
        if (v.getVisibility() == View.GONE) return false;
        boolean below = false;
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) below |= markPathToRequests(g.getChildAt(i));
        }
        if (below && !v.isLayoutRequested()) v.forceLayout();
        return below || v.isLayoutRequested();
    }

    /** Feed host window input (6-byte records: kind, action, a, b; kind 1 = key scan/keycode,
     *  kind 2 = touch x/y in frame pixels, 3-5 = controller, see HostInput) to whichever Java activity is on screen. Main looper. */
    private static android.os.FileObserver inputObserver; // watches only while something holds it
    static void startJavaInput(final android.os.Handler handler) {
        try {
            final RandomAccessFile input = new RandomAccessFile("/dev/alr-frames/input.events", "r");
            final java.util.Map<Integer, HeldKey> down = new java.util.HashMap<>();
            final boolean trace = System.getenv("ALR_INPUT_TRACE") != null;
            final boolean[] capsLock = {false}, escaped = {false};
            Runnable[] pump = new Runnable[1];
            boolean[] more = {false};
            pump[0] = () -> {
                more[0] = false;
                try {
                    Object cur = findActivity();
                    android.app.Activity act = cur instanceof android.app.Activity && !(cur instanceof android.app.NativeActivity)
                            ? (android.app.Activity) cur : null;
                    long available = input.length() - input.getFilePointer();
                    more[0] = available >= 65 * 6;
                    for (int i = 0; i < 64 && available >= 6; ++i, available -= 6) {
                        int kind = input.readUnsignedByte();
                        int action = input.readUnsignedByte();
                        int a = input.readUnsignedShort();
                        int b = input.readUnsignedShort();
                        long now = android.os.SystemClock.uptimeMillis();
                        if (trace) Log.i(TAG, "java input kind=" + kind + " action=" + action + " a=" + a + " b=" + b);
                        if (kind == HostInput.PAD_PRESENT) { HostInput.pad(kind, action, a, b, now); continue; }
                        if (kind == Navigation.RECORD) { Navigation.record(action, act); continue; }
                        if (act == null) continue;
                        if (kind == 2) {
                            android.view.MotionEvent ev = HostInput.touch(action, a, b, now);
                            if (ev == null) continue;
                            try {
                                boolean handled = SubWindows.touch(ev) || act.dispatchTouchEvent(ev);
                                if (trace) Log.i(TAG, "touch dispatched to " + act.getClass().getSimpleName() + " handled=" + handled + " " + ev);
                            } finally { ev.recycle(); }
                        } else if (kind >= HostInput.PAD_KEY) {
                            android.view.InputEvent ev = HostInput.pad(kind, action, a, b, now);
                            boolean handled = false;
                            if (ev instanceof android.view.KeyEvent) {
                                handled = SubWindows.key((android.view.KeyEvent) ev) || act.dispatchKeyEvent((android.view.KeyEvent) ev);
                            } else if (ev != null) {
                                handled = act.dispatchGenericMotionEvent((android.view.MotionEvent) ev);
                            }
                            if (trace && ev != null) Log.i(TAG, "controller event handled=" + handled + " " + ev);
                        } else if (kind == 1 && action <= 1) {
                            int scan = a, code = b;
                            boolean pressed = action == android.view.KeyEvent.ACTION_DOWN;
                            HeldKey held = pressed ? down.get(scan) : down.remove(scan);
                            long start = held != null ? held.downTime : now;
                            int repeat = 0;
                            if (pressed) {
                                if (held != null) repeat = ++held.repeat; else down.put(scan, new HeldKey(now, code));
                            }
                            if (pressed && held == null && code == android.view.KeyEvent.KEYCODE_CAPS_LOCK)
                                capsLock[0] = !capsLock[0];
                            int meta = capsLock[0] ? android.view.KeyEvent.META_CAPS_LOCK_ON : 0;
                            for (HeldKey k : down.values()) meta |= modifier(k.code);
                            android.view.KeyEvent ev = new android.view.KeyEvent(start, now,
                                    pressed ? android.view.KeyEvent.ACTION_DOWN : android.view.KeyEvent.ACTION_UP,
                                    code, repeat, meta, -1, scan, 0, android.view.InputDevice.SOURCE_KEYBOARD);
                            boolean handled = SubWindows.key(ev) ? SubWindows.keyHandled : act.dispatchKeyEvent(ev);
                            if (pressed) escaped[0] = handled;
                            else Navigation.escape(ev, handled || escaped[0], act);
                        }
                    }
                } catch (Throwable t) {
                    Log.e(TAG, "java input delivery failed", t);
                }
                // The observer below says when there is input; this is for one that went missing.
                handler.removeCallbacks(pump[0]);
                handler.postDelayed(pump[0], more[0] ? 0 : 100);
            };
            inputObserver = new android.os.FileObserver(new java.io.File("/dev/alr-frames/input.events"),
                    android.os.FileObserver.MODIFY) {
                @Override public void onEvent(int event, String path) {
                    if (waiting.compareAndSet(false, true))
                        handler.post(() -> { waiting.set(false); pump[0].run(); });
                }
                private final java.util.concurrent.atomic.AtomicBoolean waiting = new java.util.concurrent.atomic.AtomicBoolean();
            };
            inputObserver.startWatching();
            handler.post(pump[0]);
            Log.i(TAG, "java input pump started");
        } catch (Throwable t) {
            Log.e(TAG, "java input unavailable", t);
        }
    }

    /** The meta state a held modifier key contributes. */
    private static int modifier(int code) {
        switch (code) {
            case android.view.KeyEvent.KEYCODE_SHIFT_LEFT: return 0x41;
            case android.view.KeyEvent.KEYCODE_SHIFT_RIGHT: return 0x81;
            case android.view.KeyEvent.KEYCODE_ALT_LEFT: return 0x12;
            case android.view.KeyEvent.KEYCODE_ALT_RIGHT: return 0x22;
            case android.view.KeyEvent.KEYCODE_CTRL_LEFT: return 0x3000;
            case android.view.KeyEvent.KEYCODE_CTRL_RIGHT: return 0x5000;
            default: return 0;
        }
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
                    if (!method.getName().equals("onFinishedInputEvent")) return null;
                    if (args[0] instanceof android.view.MotionEvent) ((android.view.MotionEvent) args[0]).recycle();
                    else if (args[0] instanceof android.view.KeyEvent && Boolean.FALSE.equals(args[1])) {
                        // Native code had no use for it: the activity's turn, as on a phone.
                        android.view.KeyEvent key = (android.view.KeyEvent) args[0];
                        if (key.getKeyCode() == android.view.KeyEvent.KEYCODE_BACK) activity.dispatchKeyEvent(key);
                    }
                    return null;
                });
        final RandomAccessFile input = new RandomAccessFile(path, "r");
        final android.os.Handler handler = new SystemStubs.RuntimeHandler(android.os.Looper.getMainLooper());
        try {
            activity.onInputQueueCreated(queue);
        } catch (RuntimeException | Error failure) {
            input.close();
            throw failure;
        }

        class InputPump implements Runnable {
            final java.util.Map<Integer, HeldKey> down = new java.util.HashMap<>();
            boolean cleaned;
            boolean hadFocus;
            android.os.FileObserver observer;
            final java.util.concurrent.atomic.AtomicBoolean pending = new java.util.concurrent.atomic.AtomicBoolean();
            final Runnable wake = () -> {
                pending.set(false);
                if (cleaned) return;
                handler.removeCallbacks(this);
                run();
            };
            void watch() {
                if (!"1".equals(System.getenv("ALR_INPUT_INOTIFY"))) return;
                try {
                    observer = new android.os.FileObserver(path, android.os.FileObserver.MODIFY) {
                        @Override public void onEvent(int event, String ignored) {
                            if (pending.compareAndSet(false,true) && !handler.post(wake)) pending.set(false);
                        }
                    };
                    observer.startWatching();
                } catch (RuntimeException ex) { Log.w(TAG, "using input polling", ex); }
            }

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
                if (observer != null) observer.stopWatching();
                handler.removeCallbacks(wake);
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
                        if (System.getenv("ALR_INPUT_TRACE") != null)
                            Log.i(TAG, "input record kind=" + kind + " action=" + action + " a=" + a + " b=" + b);
                        if (kind == 2) {
                            android.view.MotionEvent motion = HostInput.touch(action, a, b, now);
                            if (motion == null) continue;
                            try {
                                sendEvent(motion);
                            } catch (Throwable t) {
                                try { motion.recycle(); } catch (Throwable ignored) {}
                                throw t;
                            }
                            continue;
                        }
                        if (kind == Navigation.RECORD) {
                            if (action == 0) for (int n = 0; n < 2; n++) sendEvent(Navigation.key(n, now));
                            continue;
                        }
                        if (kind >= HostInput.PAD_KEY) {
                            android.view.InputEvent event = HostInput.pad(kind, action, a, b, now);
                            if (event != null) sendEvent(event);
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
        pump.watch();
        if (!handler.post(pump)) {
            pump.cleanup();
            throw new IllegalStateException("failed to schedule input delivery");
        }
        Log.i(TAG, "native input queue ready");
    }

    // ImageReader native callbacks hold only a weak reference. Keep the
    // consumer alive for this single-activity runtime process.
    private static volatile ImageReader activeNativeReader;

    /**
     * Feature-gated pool of pre-created temporary frame files
     * (ALR_FRAME_EXPORT_POOL=1).
     *
     * The host contract publishes by observing a rename onto frame.rgba and
     * opening the new inode. Because the host gives Java no release signal,
     * each publication must still use a fresh inode. A pool name is only
     * recreated after its previous file was renamed away, so O_CREAT creates a
     * new inode and previously published bytes stay untouched. The pool moves
     * the open/ftruncate for the next frame off the publication thread while
     * keeping the atomic rename, stride handling and inline fallback intact.
     */
    private static final class FrameFilePool {
        private static final class Slot {
            final String name;
            final FileOutputStream out;
            Slot(String name, FileOutputStream out) { this.name = name; this.out = out; }
        }

        private final java.util.concurrent.LinkedBlockingQueue<Slot> ready;
        private final java.util.concurrent.LinkedBlockingQueue<String> spent;
        private final String[] names;
        private final int size;
        private volatile boolean closed;

        FrameFilePool(String path, int size, int slots) {
            this.size = size;
            this.names = new String[slots];
            this.ready = new java.util.concurrent.LinkedBlockingQueue<>(slots);
            this.spent = new java.util.concurrent.LinkedBlockingQueue<>(slots);
            for (int i = 0; i < slots; ++i) {
                names[i] = path + ".pool" + i;
                spent.offer(names[i]);
            }
            Thread refill = new Thread(this::run, "alr-frame-pool");
            refill.setDaemon(true);
            refill.start();
            try {
                Runtime.getRuntime().addShutdownHook(new Thread(() -> {
                    closed = true;
                    for (String name : names) {
                        try { new File(name).delete(); }
                        catch (Throwable ignored) {}
                    }
                }, "alr-frame-pool-cleanup"));
            } catch (Throwable ignored) {}
        }

        private void run() {
            int failures = 0;
            while (!closed) {
                String name;
                try { name = spent.take(); }
                catch (InterruptedException e) { return; }
                FileOutputStream out = null;
                try {
                    out = new FileOutputStream(name);
                    android.system.Os.ftruncate(out.getFD(), size);
                    failures = 0;
                    ready.put(new Slot(name, out));
                } catch (InterruptedException e) {
                    closeQuietly(out);
                    return;
                } catch (Throwable t) {
                    closeQuietly(out);
                    if (++failures >= 3) {
                        Log.w(TAG, "frame pool disabled: " + t);
                        closed = true;
                        return;
                    }
                    if (!spent.offer(name)) { closed = true; return; }
                    try { Thread.sleep(20); } catch (InterruptedException e) { return; }
                }
            }
        }

        private static void closeQuietly(FileOutputStream out) {
            if (out != null) try { out.close(); } catch (Throwable ignored) {}
        }

        /** Write a contiguous frame and atomically publish it. Returns false
         *  when no slot is ready or the write failed, so the caller can use
         *  the original inline path for this frame. */
        boolean publish(ByteBuffer src, String target, int bytes) {
            int start = src.position();
            int end = start + bytes;
            if (bytes <= 0 || src.limit() < end) return false;
            Slot slot = ready.poll();
            if (slot == null) return false;
            try {
                src.limit(end);
                java.nio.channels.FileChannel ch = slot.out.getChannel();
                ch.position(0);
                while (src.position() < end && src.hasRemaining()) {
                    if (ch.write(src) <= 0) break;
                }
                if (src.position() - start != bytes) {
                    throw new java.io.IOException("short frame write");
                }
                ch.close();
                android.system.Os.rename(slot.name, target);
                return true;
            } catch (Throwable t) {
                return false;
            } finally {
                closeQuietly(slot.out);
                // Name is reusable only once rename moved it away, or after the
                // unpublished inode is truncated again by the refill thread.
                spent.offer(slot.name);
            }
        }
    }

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
        final ImageReader reader = ImageReader.newInstance(frameW, frameH, android.graphics.PixelFormat.RGBA_8888, 4);
        activeNativeReader = reader;
        final Surface surface = reader.getSurface();
        final android.graphics.Rect frame = new android.graphics.Rect(0, 0, frameW, frameH);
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
            final String sink = System.getenv("ALR_FRAME_SINK");
            final boolean discard = "discard".equals(sink) || "no-readback".equals(sink);
            final boolean trace = System.getenv("ALR_FRAME_TRACE") != null;
            final boolean statsEnabled = System.getenv("ALR_FRAME_STATS") != null;
            final FrameFilePool pool = !discard
                    && "1".equals(System.getenv("ALR_FRAME_EXPORT_POOL"))
                    ? new FrameFilePool("/dev/alr-frames/frame.rgba", frameW * frameH * 4, 4)
                    : null;
            FileOutputStream traceOut;
            int count;
            byte[] out = null;
            final byte[] traceBuf = new byte[8];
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
                            int bytesWide = frameW * 4;
                            if (img.getWidth() == frameW && img.getHeight() == frameH
                                    && pixelStride == 4 && rowStride == bytesWide) {
                                // Contiguous plane: stream the direct buffer to the file
                                // without copying through a Java array.
                                ByteBuffer direct = buf.duplicate();
                                direct.position(0);
                                direct.limit(bytesWide * frameH);
                                boolean published = pool != null
                                        && pool.publish(direct, path, bytesWide * frameH);
                                if (!published) {
                                    ByteBuffer retry = buf.duplicate();
                                    retry.position(0);
                                    retry.limit(bytesWide * frameH);
                                    try (FileOutputStream rfo = new FileOutputStream(path + ".tmp");
                                         java.nio.channels.FileChannel ch = rfo.getChannel()) {
                                        while (retry.hasRemaining()) ch.write(retry);
                                    }
                                    android.system.Os.rename(path + ".tmp", path);
                                }
                            } else {
                                if (out == null) out = new byte[frameW * frameH * 4];
                                int pos = 0;
                                if (img.getWidth() == frameW && img.getHeight() == frameH
                                        && pixelStride == 4) {
                                    for (int y = 0; y < frameH; ++y) {
                                        buf.position(y * rowStride);
                                        buf.get(out, y * bytesWide, bytesWide);
                                    }
                                } else for (int y = 0; y < frameH; y++) {
                                    int row = (y * img.getHeight() / frameH) * rowStride;
                                    for (int x = 0; x < frameW; x++) {
                                        int i = row + (x * img.getWidth() / frameW) * pixelStride;
                                        out[pos++] = buf.get(i);
                                        out[pos++] = buf.get(i + 1);
                                        out[pos++] = buf.get(i + 2);
                                        out[pos++] = (pixelStride > 3 && i + 3 < buf.limit()) ? buf.get(i + 3) : (byte) 0xff;
                                    }
                                }
                                try (FileOutputStream rfo = new FileOutputStream(path + ".tmp")) {
                                    rfo.write(out);
                                }
                                android.system.Os.rename(path + ".tmp", path);
                            }
                        }
                        if (trace) {
                            try {
                                if (traceOut == null)
                                    traceOut = new FileOutputStream("/dev/alr-frames/frame.trace", false);
                                long ts = System.nanoTime();
                                for (int k = 0; k < 8; k++) traceBuf[k] = (byte)(ts >>> (56 - 8 * k));
                                traceOut.write(traceBuf);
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
                            Log.i(TAG, "rendered frame " + frameW + "x" + frameH + " view=NativeActivity(ImageReader) frames=" + count + " t=" + android.os.SystemClock.elapsedRealtime());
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
        activity.surfaceChanged(holder, android.graphics.PixelFormat.RGBA_8888, frameW, frameH);
        try {
            java.lang.reflect.Method focus = nac.getMethod("onWindowFocusChanged", boolean.class);
            focus.invoke(activity, true);
        } catch (Throwable ignored) {}

    }
}
