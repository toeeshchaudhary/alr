package alr;

import android.content.ComponentName;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.FeatureInfo;
import android.content.pm.PackageInfo;
import android.content.pm.ServiceInfo;
import android.content.pm.Signature;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.Log;
import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Framework service answers that follow the real AIDL contracts.
 *
 * Every binder here dispatches on the method name, resolved from the running framework's
 * {@code TRANSACTION_*} constants, never on hard-coded numbers. Methods without an explicit answer get
 * the neutral reply (null/0/false), except that a {@code ParceledListSlice} result is an empty list
 * rather than null: callers dereference those lists.
 */
final class SystemStubs {
    private static final String TAG = "ALRMini";
    static final int GRANTED = 0, DENIED = -1;

    static String pkg, apk, act;

    static void init(String hostedPkg, String hostedApk, String launchAct) {
        pkg = hostedPkg;
        apk = hostedApk;
        act = launchAct;
    }

    // ---------------------------------------------------------------- dispatch

    interface Handler {
        /** Read the arguments and write the reply; return false to leave the call unanswered here. */
        boolean handle(String method, Parcel data, Parcel reply) throws Exception;
    }

    private static final Map<String, Map<Integer, String>> NAMES = new ConcurrentHashMap<>();
    private static final Map<String, Map<String, Method>> METHODS = new ConcurrentHashMap<>();

    static String methodName(String iface, int code) {
        Map<Integer, String> names = NAMES.computeIfAbsent(iface, k -> {
            Map<Integer, String> m = new HashMap<>();
            try {
                for (Field f : Class.forName(k + "$Stub").getDeclaredFields()) {
                    if (!f.getName().startsWith("TRANSACTION_") || f.getType() != int.class) continue;
                    f.setAccessible(true);
                    m.put(f.getInt(null), f.getName().substring("TRANSACTION_".length()));
                }
            } catch (Throwable ignored) {} // interface not in this boot classpath: names stay unknown
            return m;
        });
        return names.get(code);
    }

    private static Class<?> returnType(String iface, String method) {
        Map<String, Method> methods = METHODS.computeIfAbsent(iface, k -> {
            Map<String, Method> m = new HashMap<>();
            try {
                for (Method x : Class.forName(k).getMethods()) m.put(x.getName(), x);
            } catch (Throwable ignored) {}
            return m;
        });
        Method m = methods.get(method);
        return m == null ? null : m.getReturnType();
    }

    /** Neutral reply for an unanswered call: an empty list for list results, otherwise null/0/false. */
    static void neutral(String iface, String method, Parcel reply) {
        reply.writeNoException();
        Class<?> ret = method == null ? null : returnType(iface, method);
        if (ret != null && "android.content.pm.ParceledListSlice".equals(ret.getName())) writeSlice(reply, new ArrayList<>());
    }

    /**
     * Answer {@code code} on an existing binder when this class knows the method. Leaves {@code data}
     * untouched (and returns false) otherwise. {@code enforced}: the caller already read the header.
     */
    static boolean dispatch(String svc, String iface, int code, Parcel data, Parcel reply, boolean enforced,
            Handler h) {
        String name = methodName(iface, code);
        if (name == null || reply == null) return false;
        int pos = data.dataPosition();
        try {
            if (!enforced) data.enforceInterface(iface);
            if (h.handle(name, data, reply)) {
                Log.i(TAG, svc + " " + name);
                return true;
            }
        } catch (Exception e) {
            Log.w(TAG, svc + " " + name + " failed: " + e);
        }
        data.setDataPosition(pos);
        return false;
    }

    /** Runs the runtime's own work (rendering, input) on an app thread, outside the app's StrictMode policy. */
    static final class RuntimeHandler extends android.os.Handler {
        RuntimeHandler(android.os.Looper looper) { super(looper); }

        @Override
        public void dispatchMessage(android.os.Message msg) {
            android.os.StrictMode.ThreadPolicy app = android.os.StrictMode.getThreadPolicy();
            String lax = android.os.StrictMode.ThreadPolicy.LAX.toString();
            android.os.StrictMode.setThreadPolicy(android.os.StrictMode.ThreadPolicy.LAX);
            try {
                super.dispatchMessage(msg);
            } finally {
                // App callbacks run from here too and may have set a policy of their own.
                if (android.os.StrictMode.getThreadPolicy().toString().equals(lax))
                    android.os.StrictMode.setThreadPolicy(app);
            }
        }
    }

    /**
     * A system service living in the app's process. Calls arrive on the app's own threads, so the app's
     * StrictMode policy must not apply to the work done here (on a device it happens elsewhere).
     */
    abstract static class ServiceBinder extends Binder {
        abstract boolean answer(int code, Parcel data, Parcel reply, int flags) throws RemoteException;

        final boolean unanswered(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
            return super.onTransact(code, data, reply, flags);
        }

        @Override
        protected final boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
            android.os.StrictMode.ThreadPolicy app = android.os.StrictMode.getThreadPolicy();
            android.os.StrictMode.setThreadPolicy(android.os.StrictMode.ThreadPolicy.LAX);
            try {
                return answer(code, data, reply, flags);
            } finally {
                android.os.StrictMode.setThreadPolicy(app);
            }
        }
    }

    /** A complete service: named dispatch, neutral replies for everything not handled. */
    static Binder service(final String svc, final String iface, final Handler h) {
        return new ServiceBinder() {
            { attachInterface(null, iface); }
            @Override
            boolean answer(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                if (code < FIRST_CALL_TRANSACTION || code > LAST_CALL_TRANSACTION)
                    return unanswered(code, data, reply, flags);
                String name = methodName(iface, code);
                if (name == null) {
                    Log.i(TAG, svc + " txn code=" + code);
                    if (reply != null) reply.writeNoException();
                    return true;
                }
                Parcel out = reply == null ? Parcel.obtain() : reply; // oneway: answer is discarded
                try {
                    data.enforceInterface(iface);
                    if (h != null && h.handle(name, data, out)) {
                        Log.i(TAG, svc + " " + name);
                        return true;
                    }
                } catch (Exception e) {
                    Log.w(TAG, svc + " " + name + " failed: " + e);
                    if (reply != null) reply.setDataSize(0);
                } finally {
                    if (reply == null) out.recycle();
                }
                Log.i(TAG, svc + " unhandled " + name);
                if (reply != null) neutral(iface, name, reply);
                return true;
            }
        };
    }

    /** Log a call a hand-written binder fell through on (it got the neutral empty reply). */
    static void unhandled(String svc, String iface, int code) {
        Log.i(TAG, svc + " unhandled " + methodName(iface, code));
    }

    static void writeSlice(Parcel reply, List<?> items) {
        try {
            Object slice = Class.forName("android.content.pm.ParceledListSlice")
                    .getConstructor(List.class).newInstance(items);
            reply.writeInt(1);
            ((android.os.Parcelable) slice).writeToParcel(reply, 0);
        } catch (ReflectiveOperationException e) {
            reply.writeInt(0);
        }
    }

    // ---------------------------------------------------------------- packages and permissions

    /** Runtime ("dangerous") platform permissions: only those `alr grant` allowed, or all with ALR_GRANT_PERMISSIONS=1. */
    private static final Set<String> RUNTIME = new HashSet<>(Arrays.asList(
            "READ_CALENDAR", "WRITE_CALENDAR", "CAMERA", "READ_CONTACTS", "WRITE_CONTACTS", "GET_ACCOUNTS",
            "ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION", "ACCESS_BACKGROUND_LOCATION", "RECORD_AUDIO",
            "READ_PHONE_STATE", "READ_PHONE_NUMBERS", "CALL_PHONE", "ANSWER_PHONE_CALLS", "READ_CALL_LOG",
            "WRITE_CALL_LOG", "ADD_VOICEMAIL", "USE_SIP", "PROCESS_OUTGOING_CALLS", "BODY_SENSORS",
            "BODY_SENSORS_BACKGROUND", "SEND_SMS", "RECEIVE_SMS", "READ_SMS", "RECEIVE_WAP_PUSH", "RECEIVE_MMS",
            "READ_EXTERNAL_STORAGE", "WRITE_EXTERNAL_STORAGE", "ACCESS_MEDIA_LOCATION", "ACTIVITY_RECOGNITION",
            "ACCEPT_HANDOVER", "UWB_RANGING", "BLUETOOTH_SCAN", "BLUETOOTH_CONNECT", "BLUETOOTH_ADVERTISE",
            "NEARBY_WIFI_DEVICES", "POST_NOTIFICATIONS", "READ_MEDIA_AUDIO", "READ_MEDIA_VIDEO",
            "READ_MEDIA_IMAGES", "READ_MEDIA_VISUAL_USER_SELECTED", "RANGING", "READ_HEART_RATE"));

    private static final Set<String> ALLOWED = java.util.concurrent.ConcurrentHashMap.newKeySet();
    static {
        String list = System.getenv("ALR_GRANTED");
        if (list != null) ALLOWED.addAll(Arrays.asList(list.split(",")));
    }

    /** The user said yes while the app was running. */
    static void allow(String[] perms) { ALLOWED.addAll(Arrays.asList(perms)); }

    static boolean grantRuntime(String perm) {
        return "1".equals(System.getenv("ALR_GRANT_PERMISSIONS")) || ALLOWED.contains(perm);
    }

    static PackageInfo infoForPackage(String name) {
        if (name == null) return null;
        if (name.equals(pkg)) return MiniRuntime.hostedArchiveInfo(pkg, apk);
        return MiniRuntime.packageInfoFor(name, pkg, apk);
    }

    static String packageForUid(int uid) {
        String[] names = MiniRuntime.packagesForUid(uid, pkg);
        return names == null || names.length == 0 ? pkg : names[0];
    }

    /**
     * Install-time grants for what the package requests or defines itself; runtime permissions only
     * when the user granted them (the same policy as the permission-request answer).
     */
    static int permission(String perm, String owner) {
        if (perm == null) return DENIED;
        boolean runtime = perm.startsWith("android.permission.")
                && RUNTIME.contains(perm.substring("android.permission.".length()));
        if (runtime && !grantRuntime(perm)) return DENIED;
        PackageInfo pi = infoForPackage(owner);
        if (pi == null) return runtime ? DENIED : GRANTED; // archive unreadable: keep install-time grants
        if (pi.requestedPermissions != null)
            for (String p : pi.requestedPermissions) if (perm.equals(p)) return GRANTED;
        if (pi.permissions != null)
            for (android.content.pm.PermissionInfo p : pi.permissions) if (perm.equals(p.name)) return GRANTED;
        return DENIED;
    }

    /**
     * An app operation is allowed when its runtime permission is. "All files access" needs no
     * question: the only shared storage an app sees is its own folder. Other special access is off.
     */
    static boolean operationAllowed(int op, String owner) {
        String perm;
        try {
            perm = (String) Class.forName("android.app.AppOpsManager").getMethod("opToPermission", int.class).invoke(null, op);
        } catch (ReflectiveOperationException | RuntimeException e) {
            return false;
        }
        if (perm == null || !perm.startsWith("android.permission.")) return false;
        String name = perm.substring("android.permission.".length());
        return (RUNTIME.contains(name) || name.equals("MANAGE_EXTERNAL_STORAGE")) && permission(perm, owner) == GRANTED;
    }

    static boolean notificationsEnabled(String owner) {
        PackageInfo pi = infoForPackage(owner);
        int target = pi == null || pi.applicationInfo == null ? 36 : pi.applicationInfo.targetSdkVersion;
        return target < 33 || permission("android.permission.POST_NOTIFICATIONS", owner) == GRANTED;
    }

    private static final String PHONE_FEATURES = "android.hardware.microphone,android.hardware.camera,"
            + "android.hardware.camera.any,android.hardware.camera.front,android.hardware.camera.autofocus,"
            + "android.hardware.camera.flash,android.hardware.location,android.hardware.location.gps,"
            + "android.hardware.location.network,android.hardware.sensor.accelerometer,android.hardware.sensor.gyroscope,"
            + "android.hardware.sensor.compass,android.hardware.sensor.light,android.hardware.sensor.proximity,"
            + "android.hardware.telephony,android.hardware.telephony.gsm,android.hardware.telephony.data,"
            + "android.hardware.telephony.calling,android.hardware.telephony.messaging,"
            + "android.hardware.telephony.subscription,android.hardware.telephony.radio.access,"
            + "android.hardware.bluetooth,android.hardware.bluetooth_le,android.hardware.wifi.direct,"
            + "android.hardware.fingerprint,android.hardware.touchscreen.multitouch.jazzhand,"
            + "android.hardware.opengles.aep,android.software.app_widgets,android.software.home_screen,"
            + "android.software.input_methods,android.software.picture_in_picture,android.software.live_wallpaper,"
            + "android.software.backup,android.software.print,android.software.midi,android.software.device_admin,"
            + "android.software.voice_recognizers";

    /** What this runtime really provides. Versioned features carry the version they support. */
    static final Map<String, Integer> FEATURES = new HashMap<>();
    static {
        for (String f : new String[] {
                "android.hardware.touchscreen", "android.hardware.touchscreen.multitouch",
                "android.hardware.touchscreen.multitouch.distinct", "android.hardware.faketouch",
                "android.hardware.screen.portrait", "android.hardware.screen.landscape",
                "android.hardware.wifi", "android.hardware.ram.normal", "android.hardware.audio.output"
        }) FEATURES.put(f, 0);
        FEATURES.put("android.hardware.vulkan.version", 0x403000); // the bridge caps at Vulkan 1.3
        FEATURES.put("android.hardware.vulkan.level", 0);
        FEATURES.put("android.hardware.vulkan.compute", 0);
        for (String f : MiniRuntime.WEBVIEW_APKS)
            if (new java.io.File(f).isFile()) FEATURES.put("android.software.webview", 0);
        if ("1".equals(System.getenv("ALR_HAS_MICROPHONE"))) FEATURES.put("android.hardware.microphone", 0);
        // For tests only: hardware that is not there, to find out why a store hides an app. ALR_EXTRA_FEATURES is a
        // list of names, or `phone` for what phones have. An app that then uses such hardware will not get it.
        String extra = System.getenv("ALR_EXTRA_FEATURES");
        if (extra != null && !extra.isEmpty()) {
            for (String f : (extra.equals("phone") ? PHONE_FEATURES : extra).split(",")) FEATURES.putIfAbsent(f.trim(), 0);
            Log.w(TAG, "reporting hardware that is not there: " + extra);
        }
    }

    /** Libraries an app may ask for by name: the one every app gets here (MiniRuntime). */
    private static final String[][] LIBRARIES = {{"org.apache.http.legacy", "/system/framework/org.apache.http.legacy.jar"}};

    static boolean hasFeature(String name, int version) {
        Integer have = name == null ? null : FEATURES.get(name);
        return have != null && have >= version;
    }

    static int checkSignatures(String a, String b) {
        PackageInfo pa = infoForPackage(a), pb = infoForPackage(b);
        if (pa == null || pb == null) return -4; // SIGNATURE_UNKNOWN_PACKAGE
        Signature[] sa = pa.signatures, sb = pb.signatures;
        boolean na = sa == null || sa.length == 0, nb = sb == null || sb.length == 0;
        if (na && nb) return 1;  // SIGNATURE_NEITHER_SIGNED
        if (na) return -1;       // SIGNATURE_FIRST_NOT_SIGNED
        if (nb) return -2;       // SIGNATURE_SECOND_NOT_SIGNED
        return new HashSet<>(Arrays.asList(sa)).equals(new HashSet<>(Arrays.asList(sb))) ? 0 : -3;
    }

    static ActivityInfo activityInfo(ComponentName cn) {
        if (cn == null || !cn.getPackageName().equals(pkg)) return null;
        String cls = cn.getClassName();
        if (cls.startsWith(".")) cls = pkg + cls;
        ActivityInfo base = MiniRuntime.hostedActivities.get(cls);
        if (base == null && !cls.equals(act)) return null;
        ActivityInfo ai = base == null ? new ActivityInfo() : new ActivityInfo(base);
        ai.name = cls;
        ai.packageName = pkg;
        ai.applicationInfo = MiniRuntime.makeAppInfo(pkg, apk);
        if (base == null) {
            ai.exported = true;
            ai.enabled = true;
            ai.taskAffinity = pkg;
        }
        if (cls.equals(act)) {
            // NativeActivity entry points the launcher was told about.
            Bundle meta = ai.metaData == null ? new Bundle() : new Bundle(ai.metaData);
            String libName = System.getenv("ALR_APP_LIB_NAME");
            if (libName != null && !libName.isEmpty()) meta.putString("android.app.lib_name", libName);
            String funcName = System.getenv("ALR_APP_FUNC_NAME");
            if (funcName != null && !funcName.isEmpty()) meta.putString("android.app.func_name", funcName);
            ai.metaData = meta;
        }
        return ai;
    }

    static Object installSource(String name) throws Exception {
        if (infoForPackage(name) == null) return null; // -> NameNotFoundException, as for any unknown package
        String installer = name.equals(pkg) ? System.getenv("ALR_INSTALLER_PACKAGE") : Packages.installer(name);
        return Class.forName("android.content.pm.InstallSourceInfo")
                .getDeclaredConstructor(String.class, android.content.pm.SigningInfo.class, String.class, String.class)
                .newInstance(installer, null, null, installer);
    }

    static final String PM = "android.content.pm.IPackageManager";

    /** IPackageManager calls answered here; called after the package binder read the header. */
    static boolean packageCall(String m, Parcel data, Parcel reply) throws Exception {
        if (Packages.packageCall(m, data, reply)) return true;
        switch (m) {
            case "hasSystemFeature": {
                String name = data.readString();
                int version = data.readInt();
                reply.writeNoException();
                reply.writeBoolean(hasFeature(name, version));
                return true;
            }
            case "getSystemAvailableFeatures": {
                List<FeatureInfo> list = new ArrayList<>();
                for (Map.Entry<String, Integer> e : FEATURES.entrySet()) {
                    FeatureInfo fi = new FeatureInfo();
                    fi.name = e.getKey();
                    fi.version = e.getValue();
                    list.add(fi);
                }
                FeatureInfo gl = new FeatureInfo();
                gl.reqGlEsVersion = 0x00030002;
                list.add(gl);
                reply.writeNoException();
                writeSlice(reply, list);
                return true;
            }
            case "getSystemSharedLibraryNames": {
                reply.writeNoException();
                String[] names = new String[LIBRARIES.length];
                for (int i = 0; i < names.length; i++) names[i] = LIBRARIES[i][0];
                reply.writeStringArray(names);
                return true;
            }
            case "getSystemSharedLibraryNamesAndPaths": {
                reply.writeNoException();
                reply.writeInt(LIBRARIES.length);
                for (String[] l : LIBRARIES) { reply.writeString(l[0]); reply.writeString(l[1]); }
                return true;
            }
            case "checkPermission": { // (permName, pkgName, userId)
                String perm = data.readString();
                String owner = data.readString();
                reply.writeNoException();
                reply.writeInt(permission(perm, owner));
                return true;
            }
            case "getComponentEnabledSetting": { // (component, userId)
                int state = ServiceBinding.enabledSetting(data.readTypedObject(ComponentName.CREATOR));
                reply.writeNoException();
                reply.writeInt(state);
                return true;
            }
            case "setComponentEnabledSetting": { // (component, newState, flags, userId, callingPackage)
                ServiceBinding.setEnabled(data.readTypedObject(ComponentName.CREATOR), data.readInt());
                reply.writeNoException();
                return true;
            }
            case "setComponentEnabledSettings": { // (List<ComponentEnabledSetting>, userId, callingPackage)
                Class<?> type = Class.forName("android.content.pm.PackageManager$ComponentEnabledSetting");
                List<?> all = data.createTypedArrayList((android.os.Parcelable.Creator<?>) type.getField("CREATOR").get(null));
                for (Object s : all) if (type.getMethod("getComponentName").invoke(s) instanceof ComponentName c)
                    ServiceBinding.setEnabled(c, (Integer) type.getMethod("getEnabledState").invoke(s));
                reply.writeNoException();
                return true;
            }
            case "checkUidPermission": { // (permName, uid)
                String perm = data.readString();
                int uid = data.readInt();
                reply.writeNoException();
                reply.writeInt(permission(perm, packageForUid(uid)));
                return true;
            }
            case "checkSignatures": {
                String a = data.readString(), b = data.readString();
                reply.writeNoException();
                reply.writeInt(checkSignatures(a, b));
                return true;
            }
            case "checkUidSignatures": {
                String a = packageForUid(data.readInt()), b = packageForUid(data.readInt());
                reply.writeNoException();
                reply.writeInt(checkSignatures(a, b));
                return true;
            }
            case "getInstallSourceInfo": {
                String name = data.readString();
                reply.writeNoException();
                reply.writeTypedObject((android.os.Parcelable) installSource(name), 0);
                return true;
            }
            case "getInstallerPackageName": {
                String name = data.readString();
                reply.writeNoException();
                reply.writeString(name != null && name.equals(pkg) ? System.getenv("ALR_INSTALLER_PACKAGE") : Packages.installer(name));
                return true;
            }
            case "getActivityInfo": {
                ComponentName cn = data.readTypedObject(ComponentName.CREATOR);
                reply.writeNoException();
                reply.writeTypedObject(activityInfo(cn), 0);
                return true;
            }
            default:
                return false;
        }
    }

    // ---------------------------------------------------------------- activity manager

    static final String AM = "android.app.IActivityManager";

    private static final class Registered {
        final IBinder receiver;
        final IntentFilter filter;
        final String owner;
        Registered(IBinder receiver, IntentFilter filter, String owner) {
            this.receiver = receiver;
            this.filter = filter;
            this.owner = owner;
        }
    }

    private static final Map<IBinder, Registered> receivers = new ConcurrentHashMap<>();

    /** Sticky state the system always has: battery (mains powered, full). */
    static Intent sticky(IntentFilter filter) {
        if (filter == null || !filter.hasAction(Intent.ACTION_BATTERY_CHANGED)) return null;
        Intent i = new Intent(Intent.ACTION_BATTERY_CHANGED);
        i.putExtra("present", true);
        i.putExtra("level", 100);
        i.putExtra("scale", 100);
        i.putExtra("status", 5);       // BATTERY_STATUS_FULL
        i.putExtra("health", 2);       // BATTERY_HEALTH_GOOD
        i.putExtra("plugged", 1);      // BATTERY_PLUGGED_AC
        i.putExtra("voltage", 4200);
        i.putExtra("temperature", 250);
        i.putExtra("technology", "Li-ion");
        return i;
    }

    static void deliver(Intent intent, IBinder resultTo, int code, String resultData, Bundle extras, String caller) {
        ServiceBinding.broadcast(intent, caller, code, resultData, extras);
        List<IBinder> targets = new ArrayList<>();
        String only = intent.getPackage();
        // One sent to a component by name is for that component alone.
        if (intent.getComponent() == null) for (Registered r : receivers.values()) {
            if (only != null && !only.equals(r.owner)) continue;
            if (r.filter.match(intent.getAction(), intent.getType(), intent.getScheme(), intent.getData(),
                    intent.getCategories(), "ALR") >= 0) targets.add(r.receiver);
        }
        if (resultTo != null) targets.add(resultTo);
        for (IBinder t : targets) {
            try {
                Object rcv = Class.forName("android.content.IIntentReceiver$Stub")
                        .getMethod("asInterface", IBinder.class).invoke(null, t);
                Class.forName("android.content.IIntentReceiver")
                        .getMethod("performReceive", Intent.class, int.class, String.class, Bundle.class,
                                boolean.class, boolean.class, int.class)
                        .invoke(rcv, new Intent(intent), code, resultData, extras, false, false, 0);
            } catch (Throwable e) {
                Log.w(TAG, "broadcast delivery failed: " + e);
            }
        }
    }

    static long[] meminfo() {
        long total = 0, avail = 0;
        try (BufferedReader r = new BufferedReader(new FileReader("/proc/meminfo"))) {
            String line;
            while ((line = r.readLine()) != null) {
                String[] f = line.split("\\s+");
                if (f.length < 2) continue;
                if (f[0].equals("MemTotal:")) total = Long.parseLong(f[1]) * 1024;
                else if (f[0].equals("MemAvailable:")) avail = Long.parseLong(f[1]) * 1024;
            }
        } catch (Exception ignored) {}
        if (total <= 0) total = 4L << 30;
        if (avail <= 0) avail = total / 2;
        return new long[] {total, avail};
    }

    private static android.app.ActivityManager.RunningAppProcessInfo process(String name, int pid) {
        android.app.ActivityManager.RunningAppProcessInfo info =
                new android.app.ActivityManager.RunningAppProcessInfo(name, pid, new String[] {name});
        info.uid = name.equals(MiniRuntime.GMS_PACKAGE) ? MiniRuntime.GMS_UID : MiniRuntime.hostedUid();
        info.importance = android.app.ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND;
        return info;
    }

    /** IActivityManager calls answered here (the activity binder handles the rest). */
    static boolean activityCall(String m, Parcel data, Parcel reply) throws Exception {
        if (PendingIntents.activityCall(m, data, reply) || ServiceBinding.activityCall(m, data, reply)) return true;
        switch (m) {
            case "registerReceiverWithFeature": {
                data.readStrongBinder();                 // caller
                String owner = data.readString();        // callerPackage
                data.readString();                       // feature
                data.readString();                       // receiverId
                IBinder receiver = data.readStrongBinder();
                IntentFilter filter = data.readTypedObject(IntentFilter.CREATOR);
                if (receiver != null && filter != null) receivers.put(receiver, new Registered(receiver, filter, owner));
                reply.writeNoException();
                reply.writeTypedObject(sticky(filter), 0);
                return true;
            }
            case "unregisterReceiver": {
                IBinder receiver = data.readStrongBinder();
                if (receiver != null) receivers.remove(receiver);
                reply.writeNoException();
                return true;
            }
            case "broadcastIntentWithFeature": {
                data.readStrongBinder();                 // caller
                data.readString();                       // feature
                Intent intent = data.readTypedObject(Intent.CREATOR);
                data.readString();                       // resolvedType
                IBinder resultTo = data.readStrongBinder();
                int code = data.readInt();
                String resultData = data.readString();
                Bundle extras = data.readTypedObject(Bundle.CREATOR);
                if (intent != null) deliver(intent, resultTo, code, resultData, extras, ServiceBinding.callerPackage());
                reply.writeNoException();
                reply.writeInt(0); // BROADCAST_SUCCESS
                return true;
            }
            case "checkPermission": case "checkPermissionForDevice": { // (perm, pid, uid[, deviceId])
                String perm = data.readString();
                data.readInt();
                int uid = data.readInt();
                reply.writeNoException();
                reply.writeInt(permission(perm, packageForUid(uid)));
                return true;
            }
            case "getMemoryInfo": {
                long[] mem = meminfo();
                android.app.ActivityManager.MemoryInfo mi = new android.app.ActivityManager.MemoryInfo();
                mi.totalMem = mem[0];
                mi.availMem = mem[1];
                mi.threshold = Math.min(256L << 20, mem[0] / 16);
                mi.lowMemory = mi.availMem < mi.threshold;
                reply.writeNoException();
                reply.writeTypedObject(mi, 1 /* PARCELABLE_WRITE_RETURN_VALUE */);
                return true;
            }
            // Everything here runs under one kernel uid, so this is how microG tells its callers apart. Like on
            // a device, an app only sees itself.
            case "getRunningAppProcesses": {
                List<android.app.ActivityManager.RunningAppProcessInfo> all = new ArrayList<>();
                all.add(process(pkg, android.os.Process.myPid()));
                for (String owner : ServiceBinding.providerCaller() ? List.of(pkg, MiniRuntime.GMS_PACKAGE) : List.of(pkg))
                    ServiceBinding.sideProcesses(owner).forEach((pid, name) -> {
                        android.app.ActivityManager.RunningAppProcessInfo side = process(owner, pid);
                        side.processName = name;
                        all.add(side);
                    });
                reply.writeNoException();
                reply.writeTypedList(all, 1);
                return true;
            }
            case "getMyMemoryState": {
                boolean gms = ServiceBinding.providerCaller();
                android.app.ActivityManager.RunningAppProcessInfo info = process(
                        gms ? MiniRuntime.GMS_PACKAGE : pkg, Binder.getCallingPid());
                if (ServiceBinding.sideProcess() != null) info.processName = ServiceBinding.sideProcess();
                info.lastTrimLevel = 0;
                reply.writeNoException();
                reply.writeTypedObject(info, 1);
                return true;
            }
            default:
                return false;
        }
    }

    // ---------------------------------------------------------------- whole services

    /** IStorageManager calls answered here (the mount binder keeps getVolumeList). */
    static boolean storageCall(String m, Parcel data, Parcel reply) {
        switch (m) {
            case "getAllocatableBytes": { // (volumeUuid, flags, callingPackage)
                reply.writeNoException();
                reply.writeLong(new File("/data").getUsableSpace());
                return true;
            }
            case "getCacheQuotaBytes": {
                reply.writeNoException();
                reply.writeLong(Math.min(new File("/data").getUsableSpace() / 10, 512L << 20));
                return true;
            }
            default:
                return false;
        }
    }

    /** Native IResourceManagerService ("media.resource_manager"). Every MediaCodec waits for it, then
     *  reports the decoders it uses, so that a needier app can take them. One app runs here and the
     *  codecs are software: nothing is ever reclaimed. */
    static Binder mediaResourceManager() {
        return new Binder() {
            { attachInterface(null, "android.media.IResourceManagerService"); }
            @Override
            protected boolean onTransact(int code, android.os.Parcel data, android.os.Parcel reply, int flags)
                    throws android.os.RemoteException {
                if (code > LAST_CALL_TRANSACTION) return super.onTransact(code, data, reply, flags);
                if (reply != null) {
                    reply.writeNoException();
                    reply.writeInt(0); // reclaimResource: false. The others return nothing.
                }
                return true;
            }
        };
    }

    /** Native IPermissionController ("permission"). Native code such as SensorManager asks it, and
     *  sleeps five seconds in getService() when it is not registered. */
    static Binder nativePermissionController() {
        return new Binder() {
            @Override
            protected boolean onTransact(int code, android.os.Parcel data, android.os.Parcel reply, int flags)
                    throws android.os.RemoteException {
                if (code > 5 || reply == null) return super.onTransact(code, data, reply, flags);
                data.enforceInterface("android.os.IPermissionController");
                String name = code == 3 ? null : data.readString();
                reply.writeNoException();
                switch (code) {
                    case 1: // checkPermission (name, pid, uid)
                        data.readInt();
                        reply.writeInt(permission(name, packageForUid(data.readInt())) == GRANTED ? 1 : 0);
                        break;
                    case 2: reply.writeInt(0); break; // noteOp: MODE_ALLOWED
                    case 3: reply.writeInt(0); break; // getPackagesForUid: none
                    case 4: // isRuntimePermission
                        reply.writeInt(name.startsWith("android.permission.")
                                && RUNTIME.contains(name.substring("android.permission.".length())) ? 1 : 0);
                        break;
                    default: reply.writeInt(android.os.Process.myUid()); // getPackageUid
                }
                return true;
            }
        };
    }

    static Binder permissionManager() {
        return service("permissionmgr", "android.permission.IPermissionManager", (m, data, reply) -> {
            switch (m) {
                case "checkPermission": { // (packageName, permissionName, persistentDeviceId, userId)
                    String owner = data.readString();
                    String perm = data.readString();
                    reply.writeNoException();
                    reply.writeInt(permission(perm, owner));
                    return true;
                }
                case "checkUidPermission": { // (uid, permissionName, deviceId)
                    int uid = data.readInt();
                    String perm = data.readString();
                    reply.writeNoException();
                    reply.writeInt(permission(perm, packageForUid(uid)));
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    /** The built-in virtual keyboard that key events come from, and the host's controller. */
    static Binder input() {
        return service("input", "android.hardware.input.IInputManager", (m, data, reply) -> {
            android.view.InputDevice keyboard = KeyMaps.virtualKeyboard();
            switch (m) {
                case "getInputDeviceIds":
                    reply.writeNoException();
                    reply.writeIntArray(java.util.stream.Stream.of(keyboard, HostInput.pad())
                            .filter(d -> d != null).mapToInt(d -> d.getId()).toArray());
                    return true;
                case "hasKeys": { // the answer must be as long as the question, or the caller throws
                    int device = data.readInt();
                    data.readInt(); // source mask
                    int[] codes = data.createIntArray();
                    boolean[] has = new boolean[Math.max(0, data.readInt())];
                    boolean pad = HostInput.pad() != null && device == HostInput.pad().getId();
                    for (int i = 0; i < has.length && codes != null && i < codes.length; i++)
                        has[i] = pad ? HostInput.padHas(codes[i])
                                : keyboard != null && device == keyboard.getId() && !android.view.KeyEvent.isGamepadButton(codes[i]);
                    reply.writeNoException();
                    reply.writeInt(1);
                    reply.writeBooleanArray(has);
                    return true;
                }
                case "getKeyCodeForKeyLocation": { // US layout: every key is where its name says
                    data.readInt();
                    int code = data.readInt();
                    reply.writeNoException();
                    reply.writeInt(code);
                    return true;
                }
                case "registerInputDevicesChangedListener":
                    HostInput.listen(data.readStrongBinder());
                    reply.writeNoException();
                    return true;
                case "getInputDevice": {
                    int id = data.readInt();
                    reply.writeNoException();
                    android.view.InputDevice pad = HostInput.pad();
                    reply.writeTypedObject(keyboard != null && keyboard.getId() == id ? keyboard
                            : pad != null && pad.getId() == id ? pad : null, 1);
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    /** No input method is installed: lists are empty, never null. */
    static Binder inputMethod() {
        return service("input_method", "com.android.internal.view.IInputMethodManager", (m, data, reply) -> {
            switch (m) {
                case "getInputMethodList":
                case "getEnabledInputMethodList": {
                    Object empty = Class.forName("com.android.internal.inputmethod.InputMethodInfoSafeList")
                            .getMethod("empty").invoke(null);
                    reply.writeNoException();
                    reply.writeTypedObject((android.os.Parcelable) empty, 1);
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    /** No throttling, ever. A listener is told the current status when it registers, as on a device. */
    static Binder thermal() {
        return service("thermalservice", "android.os.IThermalService", (m, data, reply) -> {
            switch (m) {
                case "registerThermalStatusListener": {
                    IBinder listener = data.readStrongBinder();
                    reply.writeNoException();
                    reply.writeBoolean(true);
                    Object l = Class.forName("android.os.IThermalStatusListener$Stub")
                            .getMethod("asInterface", IBinder.class).invoke(null, listener);
                    Class.forName("android.os.IThermalStatusListener").getMethod("onStatusChange", int.class)
                            .invoke(l, 0 /* THERMAL_STATUS_NONE */);
                    return true;
                }
                case "unregisterThermalStatusListener":
                case "registerThermalEventListener":
                case "registerThermalEventListenerWithType":
                case "unregisterThermalEventListener":
                case "registerThermalHeadroomListener":
                case "unregisterThermalHeadroomListener":
                    reply.writeNoException();
                    reply.writeBoolean(true);
                    return true;
                default:
                    return false;
            }
        });
    }

    /** WebViewFactory asks which package implements WebView and waits for it to be prepared. */
    static Binder webViewUpdate() {
        return service("webviewupdate", "android.webkit.IWebViewUpdateService", (m, data, reply) -> {
            PackageInfo pi = MiniRuntime.webViewPackageInfo();
            switch (m) {
                case "waitForAndGetProvider": {
                    java.lang.reflect.Constructor<?> c = Class.forName("android.webkit.WebViewProviderResponse")
                            .getDeclaredConstructor(PackageInfo.class, int.class);
                    c.setAccessible(true);
                    reply.writeNoException();
                    reply.writeTypedObject((android.os.Parcelable) c.newInstance(pi,
                            pi == null ? 4 /* STATUS_FAILED_LISTING_WEBVIEW_PACKAGES */ : 0 /* STATUS_SUCCESS */), 1);
                    return true;
                }
                case "getCurrentWebViewPackage":
                    reply.writeNoException();
                    reply.writeTypedObject(pi, 1);
                    return true;
                case "getCurrentWebViewPackageName":
                    reply.writeNoException();
                    reply.writeString(pi == null ? null : pi.packageName);
                    return true;
                default:
                    return false;
            }
        });
    }

    static Binder permissionChecker() {
        return service("permission_checker", "android.permission.IPermissionChecker", (m, data, reply) -> {
            if (!"checkPermission".equals(m)) return false;
            String perm = data.readString();
            String owner = pkg;
            try {
                Object src = data.readTypedObject((android.os.Parcelable.Creator<?>)
                        MiniRuntime.getStatic(Class.forName("android.content.AttributionSourceState"), "CREATOR"));
                Object name = src == null ? null : src.getClass().getField("packageName").get(src);
                if (name != null) owner = (String) name;
            } catch (Throwable ignored) {}
            reply.writeNoException();
            reply.writeInt(permission(perm, owner) == GRANTED ? 0 /* GRANTED */ : 2 /* HARD_DENIED */);
            return true;
        });
    }

    /** What native code asks about packages. Audio encoders wait for this service until it is there. */
    static Binder packageNative() {
        return service("package_native", "android.content.pm.IPackageManagerNative", (m, data, reply) -> {
            switch (m) {
                case "getNamesForUids": {
                    int[] uids = data.createIntArray();
                    String[] names = new String[uids == null ? 0 : uids.length];
                    for (int i = 0; i < names.length; i++) names[i] = packageForUid(uids[i]);
                    reply.writeNoException();
                    reply.writeStringArray(names);
                    return true;
                }
                case "getTargetSdkVersionForPackage": case "getVersionCodeForPackage": case "isPackageDebuggable": {
                    PackageInfo pi = infoForPackage(data.readString());
                    if (pi == null || pi.applicationInfo == null) throw new IllegalArgumentException("no such package");
                    reply.writeNoException();
                    if (m.startsWith("getVersion")) reply.writeLong(pi.getLongVersionCode());
                    else if (m.startsWith("getTarget")) reply.writeInt(pi.applicationInfo.targetSdkVersion);
                    else reply.writeBoolean((pi.applicationInfo.flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0);
                    return true;
                }
                case "hasSystemFeature": {
                    Integer version = FEATURES.get(data.readString());
                    reply.writeNoException();
                    reply.writeBoolean(version != null && version >= data.readInt());
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    static Binder audio() {
        return service("audio", "android.media.IAudioService", (m, data, reply) -> {
            switch (m) {
                case "getStreamMaxVolume": case "getStreamVolume": case "getStreamMinVolume": {
                    int stream = data.readInt();
                    // AOSP defaults: voice call 5, system/ring/alarm/notification 7, everything else 15.
                    int max = stream == 0 ? 5 : (stream == 1 || stream == 2 || stream == 4 || stream == 5) ? 7 : 15;
                    int v = m.equals("getStreamMaxVolume") ? max
                            : m.equals("getStreamMinVolume") ? (stream == 0 ? 1 : 0) : (max + 1) / 2;
                    reply.writeNoException();
                    reply.writeInt(v);
                    return true;
                }
                case "requestAudioFocus": case "abandonAudioFocus":
                    reply.writeNoException();
                    reply.writeInt(1); // AUDIOFOCUS_REQUEST_GRANTED
                    return true;
                case "getRingerModeExternal": case "getRingerModeInternal":
                    reply.writeNoException();
                    reply.writeInt(2); // RINGER_MODE_NORMAL
                    return true;
                case "getNativeInterface": // AudioRecord aborts without one
                    reply.writeNoException();
                    reply.writeStrongBinder(service("audio.native", "android.media.IAudioManagerNative", null));
                    return true;
                default:
                    return false;
            }
        });
    }

    static Binder power() {
        return service("power", "android.os.IPowerManager", (m, data, reply) -> {
            switch (m) {
                case "isInteractive": case "isDisplayInteractive": case "isWakeLockLevelSupported":
                    reply.writeNoException();
                    reply.writeBoolean(true);
                    return true;
                default:
                    return false;
            }
        });
    }

    static Binder window() {
        return service("window", "android.view.IWindowManager", (m, data, reply) -> {
            switch (m) {
                case "getCurrentAnimatorScale": case "getAnimationScale":
                    reply.writeNoException();
                    reply.writeFloat(1f);
                    return true;
                case "getAnimationScales":
                    reply.writeNoException();
                    reply.writeFloatArray(new float[] {1f, 1f, 1f});
                    return true;
                default:
                    return false;
            }
        });
    }

    static Binder notification() {
        return service("notification", "android.app.INotificationManager", (m, data, reply) -> {
            switch (m) {
                case "areNotificationsEnabled": case "areNotificationsEnabledForPackage": {
                    String owner = data.readString();
                    reply.writeNoException();
                    reply.writeBoolean(notificationsEnabled(owner));
                    return true;
                }
                default:
                    return Toasts.call(m, data, reply) || Desktop.notificationCall(m, data, reply);
            }
        });
    }

    static Binder uiMode() {
        return service("uimode", "android.app.IUiModeManager", (m, data, reply) -> {
            switch (m) {
                case "getCurrentModeType":
                    reply.writeNoException();
                    reply.writeInt(1); // UI_MODE_TYPE_NORMAL
                    return true;
                case "getNightMode":
                    reply.writeNoException();
                    reply.writeInt(1); // MODE_NIGHT_NO
                    return true;
                default:
                    return false;
            }
        });
    }

    static Binder game() {
        return service("game", "android.app.IGameManagerService", (m, data, reply) -> {
            if (!"getGameMode".equals(m)) return false;
            reply.writeNoException();
            reply.writeInt(1); // GAME_MODE_STANDARD
            return true;
        });
    }

    /** Service name -> AIDL descriptor, for services whose neutral answers are right. */
    static final String[][] NEUTRAL = {
        {"netstats", "android.net.INetworkStatsService"},
        {"overlay", "android.content.om.IOverlayManager"},
        {"graphicsstats", "android.view.IGraphicsStats"},
        {"telephony.registry", "com.android.internal.telephony.ITelephonyRegistry"},
        {"location", "android.location.ILocationManager"},
        {"deviceidle", "android.os.IDeviceIdleController"},
        {"usagestats", "android.app.usage.IUsageStatsManager"},
        {"accessibility", "android.view.accessibility.IAccessibilityManager"},
        {"vibrator_manager", "android.os.IVibratorManagerService"},
        {"trust", "android.app.trust.ITrustManager"},
        {"media_router", "android.media.IMediaRouterService"},
        {"media.camera", "android.hardware.ICameraService"},
        // Previously absent: lookups returned null and callers crashed on the manager.
        {"role", "android.app.role.IRoleManager"},
        {"uri_grants", "android.app.IUriGrantsManager"},
        {"device_policy", "android.app.admin.IDevicePolicyManager"},
        {"batterystats", "com.android.internal.app.IBatteryStats"},
        {"textservices", "com.android.internal.textservice.ITextServicesManager"}, // no spelling checker
        {"legacy_permission", "android.permission.ILegacyPermissionManager"},
        {"usb", "android.hardware.usb.IUsbManager"},
        {"statusbar", "com.android.internal.statusbar.IStatusBarService"}, // no quick settings
        {"wallpaper", "android.app.IWallpaperManager"}, // isWallpaperSupported: no
        {"appwidget", "com.android.internal.appwidget.IAppWidgetService"}, // no home screen: no widgets
        {"blob_store", "android.app.blob.IBlobStoreManager"},
        {"crossprofileapps", "android.content.pm.ICrossProfileApps"},
        {"launcherapps", "android.content.pm.ILauncherApps"}, // no home screen: nothing to list
        {"domain_verification", "android.content.pm.verify.domain.IDomainVerificationManager"},
        {"dropbox", "com.android.internal.os.IDropBoxManagerService"},
        {"grammatical_inflection", "android.app.IGrammaticalInflectionManager"},
        {"people", "android.app.people.IPeopleManager"},
        {"search", "android.app.ISearchManager"},
        {"sensor_privacy", "android.hardware.ISensorPrivacyManager"},
        {"slice", "android.app.slice.ISliceManager"},
        {"vpn_management", "android.net.IVpnManager"},
        {"color_display", "android.hardware.display.IColorDisplayManager"},
        {"system_update", "android.os.ISystemUpdateManager"},
        {"file_integrity", "android.security.IFileIntegrityService"},
    };

    /** Languages an app chose for itself. Kept while it runs; the texts stay in the system's language. */
    private static Binder locales() {
        final android.os.LocaleList[] chosen = {android.os.LocaleList.getEmptyLocaleList()};
        return service("locale", "android.app.ILocaleManager", (m, data, reply) -> {
            switch (m) {
                case "getApplicationLocales": break;
                case "getSystemLocales":
                    reply.writeNoException();
                    reply.writeTypedObject(android.os.LocaleList.getDefault(), 1);
                    return true;
                case "setApplicationLocales": {
                    data.readString();
                    data.readInt();
                    android.os.LocaleList to = data.readTypedObject(android.os.LocaleList.CREATOR);
                    chosen[0] = to == null ? android.os.LocaleList.getEmptyLocaleList() : to;
                    reply.writeNoException();
                    return true;
                }
                default: return false;
            }
            reply.writeNoException();
            reply.writeTypedObject(chosen[0], 1);
            return true;
        });
    }

    /** What an employer forbids: nothing. */
    private static Binder restrictions() {
        return service("restrictions", "android.content.IRestrictionsManager", (m, data, reply) -> {
            if (!m.equals("getApplicationRestrictions")) return false;
            reply.writeNoException();
            reply.writeTypedObject(new android.os.Bundle(), 1);
            return true;
        });
    }

    /** A phone without a SIM card. Text that is not known is empty, never null. */
    private static Binder phone() {
        return service("phone", "com.android.internal.telephony.ITelephony", (m, data, reply) -> {
            if (!m.equals("getNetworkCountryIsoForPhone")) return false;
            reply.writeNoException();
            reply.writeString("");
            return true;
        });
    }

    /** Fingerprint and face. The neutral 0 would mean that there is a sensor ready to use. */
    private static Binder auth() {
        return service("auth", "android.hardware.biometrics.IAuthService", (m, data, reply) -> {
            if (!m.equals("canAuthenticate")) return false;
            reply.writeNoException();
            reply.writeInt(12); // BIOMETRIC_ERROR_NO_HARDWARE
            return true;
        });
    }

    /** BatteryManager's numbers: full, as ACTION_BATTERY_CHANGED says. */
    private static Binder battery() {
        return service("batteryproperties", "android.os.IBatteryPropertiesRegistrar", (m, data, reply) -> {
            if (!m.equals("getProperty")) return false;
            int id = data.readInt();
            long value = id == 4 /* CAPACITY, % */ ? 100 : id == 6 /* STATUS */ ? android.os.BatteryManager.BATTERY_STATUS_FULL : Long.MIN_VALUE;
            reply.writeNoException();
            reply.writeInt(value == Long.MIN_VALUE ? -1 : 0);
            reply.writeInt(1); // the BatteryProperty
            reply.writeLong(value);
            reply.writeString(null);
            return true;
        });
    }

    private static Binder storageStats() {
        return service("storagestats", "android.app.usage.IStorageStatsManager", (m, data, reply) -> {
            File at = new File("/data");
            switch (m) {
                case "getTotalBytes": reply.writeNoException(); reply.writeLong(at.getTotalSpace()); return true;
                case "getFreeBytes": reply.writeNoException(); reply.writeLong(at.getUsableSpace()); return true;
                case "getCacheQuotaBytes": reply.writeNoException(); reply.writeLong(Math.min(at.getUsableSpace() / 10, 512L << 20)); return true;
                case "queryStatsForPackage": case "queryStatsForUid": case "queryStatsForUser": {
                    java.lang.reflect.Constructor<?> c = Class.forName("android.app.usage.StorageStats").getDeclaredConstructor();
                    c.setAccessible(true);
                    reply.writeNoException();
                    reply.writeTypedObject((android.os.Parcelable) c.newInstance(), 1); // zeros
                    return true;
                }
                default: return false;
            }
        });
    }

    /** NsdManager. Nothing is found and nothing is announced. */
    private static Binder discovery() {
        return service("servicediscovery", "android.net.nsd.INsdManager", (m, data, reply) -> {
            if (!m.equals("connect")) return false;
            reply.writeNoException();
            reply.writeStrongBinder(service("nsd", "android.net.connectivity.android.net.nsd.INsdServiceConnector", null));
            return true;
        });
    }

    static void register(Method add) throws Exception {
        add.invoke(null, "permissionmgr", permissionManager());
        add.invoke(null, "permission_checker", permissionChecker());
        add.invoke(null, "audio", audio());
        add.invoke(null, "power", power());
        add.invoke(null, "window", window());
        add.invoke(null, "notification", notification());
        add.invoke(null, "alarm", Schedule.alarms());
        add.invoke(null, "jobscheduler", Schedule.jobs());
        add.invoke(null, "clipboard", Desktop.clipboard());
        add.invoke(null, "shortcut", Shortcuts.service());
        add.invoke(null, "locale", locales());
        add.invoke(null, "restrictions", restrictions());
        add.invoke(null, "auth", auth());
        add.invoke(null, "phone", phone());
        add.invoke(null, "batteryproperties", battery());
        // Apps are told that they are on Wi-Fi, so there has to be a connection, if one without a name or address.
        add.invoke(null, "wifi", service("wifi", "android.net.wifi.IWifiManager", (m, data, reply) -> {
            switch (m) {
                case "getConnectionInfo":
                    reply.writeNoException();
                    reply.writeTypedObject(new android.net.wifi.WifiInfo.Builder().build(), 1);
                    return true;
                case "getDhcpInfo":
                    reply.writeNoException();
                    reply.writeTypedObject(new android.net.DhcpInfo(), 1);
                    return true;
                case "getWifiEnabledState":
                    reply.writeNoException();
                    reply.writeInt(android.net.wifi.WifiManager.WIFI_STATE_ENABLED);
                    return true;
                default: return false;
            }
        }));
        // Undoing updates: there is never anything to undo.
        add.invoke(null, "rollback", service("rollback", "android.content.rollback.IRollbackManager", (m, data, reply) -> {
            if (!m.equals("getAvailableRollbacks") && !m.equals("getRecentlyCommittedRollbacks")) return false;
            reply.writeNoException();
            writeSlice(reply, List.of());
            return true;
        }));
        add.invoke(null, "account", service("account", "android.accounts.IAccountManager", Accounts.SELF));
        add.invoke(null, "storagestats", storageStats());
        add.invoke(null, "servicediscovery", discovery());
        add.invoke(null, "uimode", uiMode());
        add.invoke(null, "media_session", MediaSessions.manager());
        add.invoke(null, "game", game());
        add.invoke(null, "webviewupdate", webViewUpdate());
        add.invoke(null, "thermalservice", thermal());
        add.invoke(null, "input_method", inputMethod());
        add.invoke(null, "input", input());
        for (String[] s : NEUTRAL) add.invoke(null, s[0], service(s[0], s[1], null));
    }
}
