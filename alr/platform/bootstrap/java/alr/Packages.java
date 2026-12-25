package alr;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentSender;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.net.Uri;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.Parcelable;
import android.util.Log;
import java.io.File;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Other packages: installing, removing, looking them up and opening them. The registry is outside
 * the sandbox; requests go to ALR's package desk (manager/src/packages.rs), which checks signatures
 * and asks the user. Nothing here decides anything.
 */
final class Packages {
    private static final String TAG = "ALRPackages";
    static final File DIR = new File("/data/alr-framework/packages");
    private static final File SHOWN = new File("/data/alr-framework/packages-shown");
    static final boolean ON = "1".equals(System.getenv("ALR_PACKAGES"));
    private static final int FIRST_UID = 10200;

    // ------------------------------------------------------------------ the desk

    private static int requests;

    /** Ask the desk and wait. {"ok", package} or {"aborted" | "failed", message}. */
    private static String[] ask(String... words) { return ask(50, words); }

    /** As above, looking for the answer every `every` ms. */
    static String[] ask(int every, String... words) {
        try {
            String id;
            synchronized (Packages.class) { id = String.valueOf(++requests); }
            for (int i = 0; i < words.length; i++) words[i] = words[i] == null ? "" : words[i].replaceAll("[\\t\\n]", " ");
            File draft = new File(DIR, "in/" + id + ".new"), answer = new File(DIR, "out/" + id);
            Files.write(draft.toPath(), String.join("\t", words).getBytes("UTF-8"));
            Files.move(draft.toPath(), new File(DIR, "in/" + id).toPath(), StandardCopyOption.ATOMIC_MOVE);
            while (true) {
                Thread.sleep(every);
                if (!answer.exists()) continue;
                String text = new String(Files.readAllBytes(answer.toPath()), "UTF-8");
                if (!text.endsWith("\n")) continue;
                answer.delete();
                Log.i(TAG, words[0] + ": " + text.trim());
                return text.trim().split("\t", 2);
            }
        } catch (Exception e) {
            return new String[] {"failed", e.toString()};
        }
    }

    /** Ask the user for those of `names` the app does not have yet, then do `then`. The desk remembers the answer
     *  for later runs, and says no by itself to what ALR has nothing to give for, such as a camera. */
    static void permit(String[] names, Runnable then) {
        List<String> missing = new ArrayList<>();
        for (String n : names) if (n != null && SystemStubs.permission(n, SystemStubs.pkg) != SystemStubs.GRANTED) missing.add(n);
        if (!ON || missing.isEmpty()) { then.run(); return; }
        async(() -> {
            String[] said = ask(50, "permit", String.join(",", missing));
            if (said[0].equals("ok") && said.length > 1) SystemStubs.allow(said[1].split(","));
            then.run();
        });
    }

    /** A page of the phone's settings where the user could allow something: ask for that right away. */
    static boolean settings(Intent i, Runnable then) {
        String a = i == null || i.getAction() == null ? "" : i.getAction();
        String files = "android.permission.MANAGE_EXTERNAL_STORAGE", notify = "android.permission.POST_NOTIFICATIONS";
        switch (a) {
            case "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION": case "android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION":
                permit(new String[] {files}, then);
                return true;
            case "android.settings.APP_NOTIFICATION_SETTINGS": case "android.settings.CHANNEL_NOTIFICATION_SETTINGS":
                permit(new String[] {notify}, then);
                return true;
            case "android.settings.APPLICATION_DETAILS_SETTINGS":
                PackageInfo own = SystemStubs.infoForPackage(SystemStubs.pkg);
                permit(own == null || own.requestedPermissions == null ? new String[0] : own.requestedPermissions, then);
                return true;
            default: return false;
        }
    }

    // ------------------------------------------------------------------ installed packages

    private static final class Entry {
        String name, launcher, installer;
        File apk;
        int uid;
        long updated;
        PackageInfo info; // parsed when first asked for
    }

    private static final Map<String, Entry> SEEN = new ConcurrentHashMap<>();
    private static String listed = "";

    private static synchronized List<Entry> entries() {
        List<Entry> out = new ArrayList<>();
        if (!ON) return out;
        try {
            String text = new String(Files.readAllBytes(new File(DIR, "list").toPath()), "UTF-8");
            if (!text.equals(listed)) {
                Map<String, Entry> now = new java.util.HashMap<>();
                for (String line : text.split("\n")) {
                    String[] f = line.split("\t", -1);
                    if (f.length < 6) continue;
                    Entry e = SEEN.get(f[0]);
                    if (e == null || !e.apk.getName().equals(f[1])) {
                        int uid = e == null ? FIRST_UID + SEEN.size() + now.size() : e.uid;
                        e = new Entry();
                        e.uid = uid;
                    }
                    e.name = f[0];
                    e.apk = new File(SHOWN, f[1]);
                    e.launcher = f[3];
                    e.installer = f[4].isEmpty() ? null : f[4];
                    e.updated = Long.parseLong(f[5]) * 1000;
                    now.put(e.name, e);
                }
                SEEN.keySet().retainAll(now.keySet());
                SEEN.putAll(now);
                listed = text;
            }
        } catch (java.io.IOException e) { // being replaced: what we knew still holds
        }
        out.addAll(SEEN.values());
        return out;
    }

    private static Entry entry(String name) {
        for (Entry e : entries()) if (e.name.equals(name)) return e;
        return null;
    }

    static PackageInfo info(String name) {
        if (ON && Desktop.PKG.equals(name)) return Desktop.info();
        Entry e = entry(name);
        return e == null ? null : info(e);
    }

    private static PackageInfo info(Entry e) {
        synchronized (e) {
            if (e.info != null) return e.info;
            PackageManager pm = MiniRuntime.packageManagerForArchive();
            if (pm == null) return null;
            PackageInfo pi = pm.getPackageArchiveInfo(e.apk.getPath(), PackageManager.GET_SIGNING_CERTIFICATES
                    | PackageManager.GET_SIGNATURES | PackageManager.GET_PERMISSIONS | PackageManager.GET_ACTIVITIES
                    | PackageManager.GET_META_DATA);
            if (pi == null || pi.applicationInfo == null) { Log.w(TAG, "unreadable: " + e.apk); return null; }
            ApplicationInfo ai = pi.applicationInfo;
            ai.sourceDir = ai.publicSourceDir = e.apk.getPath();
            ai.dataDir = "/data/data/" + e.name;
            ai.uid = e.uid;
            ai.enabled = true;
            ai.flags |= ApplicationInfo.FLAG_INSTALLED;
            if (pi.activities != null) for (ActivityInfo a : pi.activities) a.applicationInfo = ai;
            pi.firstInstallTime = pi.lastUpdateTime = e.updated;
            return e.info = pi;
        }
    }

    static List<PackageInfo> all() {
        List<PackageInfo> out = new ArrayList<>();
        for (Entry e : entries()) { PackageInfo i = info(e); if (i != null) out.add(i); }
        return out;
    }

    static String[] forUid(int uid) {
        for (Entry e : entries()) if (e.uid == uid) return new String[] {e.name};
        return null;
    }

    static String installer(String name) {
        Entry e = entry(name);
        return e == null ? null : e.installer;
    }

    /** Launcher activities matching a query for them, the hosted app's own included, and the desktop for links. */
    private static List<ResolveInfo> launchers(Intent intent) {
        List<ResolveInfo> out = new ArrayList<>();
        ActivityInfo desktop = Desktop.handler(intent);
        if (desktop != null) out.add(resolved(desktop, intent));
        ComponentName named = intent == null ? null : intent.getComponent();
        if (named != null && named.getPackageName().equals(SystemStubs.pkg)) { // a screen of its own, by name
            ActivityInfo own = SystemStubs.activityInfo(named);
            if (own != null) out.add(resolved(own, intent));
            return out;
        }
        if (intent == null || !Intent.ACTION_MAIN.equals(intent.getAction()) || !intent.hasCategory(Intent.CATEGORY_LAUNCHER)) return out;
        String only = intent.getComponent() != null ? intent.getComponent().getPackageName() : intent.getPackage();
        if (only == null || only.equals(SystemStubs.pkg)) {
            ActivityInfo own = SystemStubs.activityInfo(new ComponentName(SystemStubs.pkg, SystemStubs.act));
            if (own != null) out.add(resolved(own, intent));
        }
        for (Entry e : entries()) {
            if (e.launcher.isEmpty() || only != null && !only.equals(e.name)) continue;
            PackageInfo pi = info(e);
            if (pi == null) continue;
            ActivityInfo a = null;
            if (pi.activities != null) for (ActivityInfo x : pi.activities) if (x.name.equals(e.launcher)) a = x;
            if (a == null) { // an alias
                a = new ActivityInfo();
                a.packageName = e.name;
                a.name = e.launcher;
                a.applicationInfo = pi.applicationInfo;
            }
            a.exported = a.enabled = true;
            out.add(resolved(a, intent));
        }
        return out;
    }

    private static ResolveInfo resolved(ActivityInfo a, Intent asked) {
        ResolveInfo r = new ResolveInfo();
        r.activityInfo = a;
        // What it was found by. Apps look here for a browser: one that takes any http and https address.
        r.filter = new android.content.IntentFilter();
        if (asked.getAction() != null) r.filter.addAction(asked.getAction());
        if (asked.getCategories() != null) for (String c : asked.getCategories()) r.filter.addCategory(c);
        String scheme = asked.getScheme();
        if ("http".equals(scheme) || "https".equals(scheme)) {
            r.filter.addDataScheme("http");
            r.filter.addDataScheme("https");
            r.filter.addCategory(Intent.CATEGORY_DEFAULT);
            r.filter.addCategory(Intent.CATEGORY_BROWSABLE);
        } else if (scheme != null) r.filter.addDataScheme(scheme);
        r.isDefault = true;
        r.match = android.content.IntentFilter.MATCH_CATEGORY_EMPTY;
        return r;
    }

    private static ActivityInfo activity(ComponentName c) {
        PackageInfo pi = info(c.getPackageName());
        if (pi != null && pi.activities != null)
            for (ActivityInfo a : pi.activities) if (a.name.equals(c.getClassName())) return a;
        return null;
    }

    /** IPackageManager calls about other packages; false for anything else, with nothing read. */
    static boolean packageCall(String m, Parcel data, Parcel reply) throws Exception {
        if (!ON) return false;
        int at = data.dataPosition();
        switch (m) {
            case "getPackageInstaller":
                reply.writeNoException();
                reply.writeStrongBinder(INSTALLER);
                return true;
            case "canRequestPackageInstalls":
                reply.writeNoException();
                reply.writeBoolean(SystemStubs.permission("android.permission.REQUEST_INSTALL_PACKAGES", data.readString()) == SystemStubs.GRANTED);
                return true;
            case "queryIntentActivities": { // (intent, resolvedType, flags, userId)
                List<ResolveInfo> found = launchers(data.readTypedObject(Intent.CREATOR));
                if (found.isEmpty()) break;
                reply.writeNoException();
                reply.writeTypedObject((Parcelable) slice(found), Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            case "resolveIntent": {
                List<ResolveInfo> found = launchers(data.readTypedObject(Intent.CREATOR));
                if (found.isEmpty()) break;
                reply.writeNoException();
                reply.writeTypedObject(found.get(0), 0);
                return true;
            }
            case "getActivityInfo": {
                ComponentName c = data.readTypedObject(ComponentName.CREATOR);
                ActivityInfo a = c == null || c.getPackageName().equals(SystemStubs.pkg) ? null : activity(c);
                if (a == null) break;
                reply.writeNoException();
                reply.writeTypedObject(a, 0);
                return true;
            }
            case "getInstalledApplications": {
                List<ApplicationInfo> found = new ArrayList<>();
                found.add(MiniRuntime.makeAppInfo(SystemStubs.pkg, SystemStubs.apk));
                for (PackageInfo p : all()) found.add(p.applicationInfo);
                reply.writeNoException();
                reply.writeTypedObject((Parcelable) slice(found), Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            default:
        }
        data.setDataPosition(at);
        return false;
    }

    private static Object slice(List<?> items) throws Exception {
        return Class.forName("android.content.pm.ParceledListSlice").getConstructor(List.class).newInstance(items);
    }

    // ------------------------------------------------------------------ activities of other packages

    /** startActivity for something outside the app. True if it is ours to handle. */
    /** The user is to sign in to Google: this window closes, that one opens and the app starts again. */
    static void signIn() { if (ON) async(() -> ask("signin")); }

    static boolean startActivity(Intent i) {
        if (!ON || i == null) return false;
        String action = i.getAction() == null ? "" : i.getAction();
        ComponentName c = i.getComponent();
        if (Accounts.here() && (action.equals("com.google.android.gms.auth.login.LOGIN")
                || c != null && c.getClassName().equals("org.microg.gms.auth.login.LoginActivity"))) {
            signIn();
            return true;
        }
        // microG is not an app to switch to: what is asked of it belongs to the app that asks.
        if (c != null && !c.getPackageName().equals(SystemStubs.pkg) && !c.getPackageName().equals(MiniRuntime.GMS_PACKAGE)
                && entry(c.getPackageName()) != null) {
            async(() -> ask("launch", c.getPackageName()));
            return true;
        }
        Uri uri = i.getData();
        if (uri == null) return false;
        if (("package".equals(uri.getScheme())) && (action.equals(Intent.ACTION_DELETE) || action.equals(Intent.ACTION_UNINSTALL_PACKAGE))) {
            async(() -> uninstall(uri.getSchemeSpecificPart(), null));
            return true;
        }
        if (action.equals(Intent.ACTION_INSTALL_PACKAGE) || action.equals(Intent.ACTION_VIEW)
                && "application/vnd.android.package-archive".equals(i.getType())) {
            async(() -> {
                Session s = new Session(new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL), SystemStubs.pkg);
                try (InputStream in = context().getContentResolver().openInputStream(uri)) {
                    Files.copy(in, s.file("base.apk").toPath());
                } catch (Exception e) { Log.w(TAG, "cannot read " + uri.getScheme() + " package: " + e); s.discard(); return; }
                s.install(null);
            });
            return true;
        }
        return false;
    }

    // ------------------------------------------------------------------ install sessions

    private static final Map<Integer, Session> SESSIONS = new ConcurrentHashMap<>();
    private static final Map<IBinder, IBinder> CALLBACKS = new ConcurrentHashMap<>();
    private static int lastSession = (int) (System.currentTimeMillis() / 1000 % 1000000) * 1000;

    static Context context() throws Exception {
        return (Context) Class.forName("android.app.ActivityThread").getMethod("currentApplication").invoke(null);
    }

    static void async(Runnable r) { new Thread(r, "alr-packages").start(); }

    /** Tell whoever watches sessions. */
    private static void notify(String method, Class<?>[] types, Object... args) {
        for (IBinder b : CALLBACKS.values()) try {
            Object cb = Class.forName("android.content.pm.IPackageInstallerCallback$Stub").getMethod("asInterface", IBinder.class).invoke(null, b);
            Class.forName("android.content.pm.IPackageInstallerCallback").getMethod(method, types).invoke(cb, args);
        } catch (Throwable t) { CALLBACKS.values().remove(b); }
    }

    private static void send(IntentSender to, int session, String[] answer, String pkg, boolean preapproval) {
        if (to == null) return;
        int status = answer[0].equals("ok") ? PackageInstaller.STATUS_SUCCESS
                : answer[0].equals("aborted") ? PackageInstaller.STATUS_FAILURE_ABORTED : PackageInstaller.STATUS_FAILURE;
        Intent i = new Intent().putExtra(PackageInstaller.EXTRA_STATUS, status)
                .putExtra(PackageInstaller.EXTRA_PACKAGE_NAME, status == 0 ? answer[1] : pkg)
                .putExtra(PackageInstaller.EXTRA_STATUS_MESSAGE, status == 0 ? "INSTALL_SUCCEEDED" : answer.length > 1 ? answer[1] : "")
                .putExtra("android.content.pm.extra.LEGACY_STATUS", status == 0 ? 1 : -110);
        if (session != 0) i.putExtra(PackageInstaller.EXTRA_SESSION_ID, session);
        if (preapproval) i.putExtra(PackageInstaller.EXTRA_PRE_APPROVAL, true);
        try { to.sendIntent(context(), 0, i, null, null); }
        catch (Throwable t) { Log.w(TAG, "status not delivered: " + t); }
    }

    private static void changed(String action, String pkg, boolean replacing) {
        Intent i = new Intent(action, Uri.fromParts("package", pkg, null)).putExtra(Intent.EXTRA_REPLACING, replacing);
        Entry e = entry(pkg);
        if (e != null) i.putExtra(Intent.EXTRA_UID, e.uid);
        SystemStubs.deliver(i, null, 0, null, null, "android");
    }

    private static void uninstall(String pkg, IntentSender status) {
        String[] answer = ask("uninstall", pkg);
        if (answer[0].equals("ok")) {
            changed(Intent.ACTION_PACKAGE_REMOVED, pkg, false);
            changed(Intent.ACTION_PACKAGE_FULLY_REMOVED, pkg, false);
        }
        send(status, 0, answer, pkg, false);
    }

    private static final class Session {
        final int id;
        final PackageInstaller.SessionParams params;
        final String owner;
        final File dir;
        volatile float progress;
        volatile boolean active, sealed;
        Object label, wanted;
        private File metadata; // what a store says about the app (its data safety labels); not part of the app

        Session(PackageInstaller.SessionParams params, String owner) {
            synchronized (SESSIONS) { id = ++lastSession; }
            this.params = params;
            this.owner = owner;
            wanted = field(params, "appPackageName");
            label = field(params, "appLabel");
            dir = new File(DIR, "sessions/" + id);
            dir.mkdirs();
            SESSIONS.put(id, this);
            Packages.notify("onSessionCreated", new Class<?>[] {int.class}, id);
        }

        File file(String name) {
            if (name == null || name.isEmpty() || name.startsWith(".") || name.contains("/")) throw new IllegalArgumentException("bad name " + name);
            return new File(dir, name);
        }

        ParcelFileDescriptor openMetadata() throws java.io.IOException {
            if (metadata == null) metadata = File.createTempFile("app", ".metadata");
            return ParcelFileDescriptor.open(metadata, ParcelFileDescriptor.MODE_READ_WRITE);
        }

        void dropMetadata() {
            if (metadata != null) metadata.delete();
            metadata = null;
        }

        void discard() {
            SESSIONS.remove(id);
            dropMetadata();
            File[] files = dir.listFiles();
            if (files != null) for (File f : files) f.delete();
            dir.delete();
        }

        void install(IntentSender status) {
            sealed = true;
            String[] answer = ask("install", String.valueOf(id));
            boolean ok = answer[0].equals("ok");
            boolean replacing = ok && SEEN.containsKey(answer[1]);
            discard();
            if (ok) {
                if (replacing) changed(Intent.ACTION_PACKAGE_REMOVED, answer[1], true);
                changed(Intent.ACTION_PACKAGE_ADDED, answer[1], replacing);
                if (replacing) changed(Intent.ACTION_PACKAGE_REPLACED, answer[1], true);
            }
            Packages.notify("onSessionFinished", new Class<?>[] {int.class, boolean.class}, id, ok);
            send(status, id, answer, (String) wanted, false);
        }

        PackageInstaller.SessionInfo info() throws Exception {
            java.lang.reflect.Constructor<?> c = PackageInstaller.SessionInfo.class.getDeclaredConstructor();
            c.setAccessible(true);
            PackageInstaller.SessionInfo i = (PackageInstaller.SessionInfo) c.newInstance();
            MiniRuntime.setField(i, "sessionId", id);
            MiniRuntime.setField(i, "installerPackageName", owner);
            MiniRuntime.setField(i, "appPackageName", wanted);
            MiniRuntime.setField(i, "appLabel", label);
            MiniRuntime.setField(i, "progress", progress);
            MiniRuntime.setField(i, "active", active);
            MiniRuntime.setField(i, "sealed", sealed);
            MiniRuntime.setField(i, "mode", PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            return i;
        }

        final Binder binder = SystemStubs.service("install session", "android.content.pm.IPackageInstallerSession", (m, data, reply) -> {
            switch (m) {
                case "setClientProgress": case "addClientProgress":
                    progress = Math.min(1f, (m.startsWith("add") ? progress : 0) + data.readFloat());
                    Packages.notify("onSessionProgressChanged", new Class<?>[] {int.class, float.class}, id(), progress);
                    break;
                case "getNames": {
                    String[] names = dir().list();
                    reply.writeNoException();
                    reply.writeStringArray(names == null ? new String[0] : names);
                    return true;
                }
                case "openWrite": { // (name, offset, length)
                    if (sealed) throw new SecurityException("session is sealed");
                    ParcelFileDescriptor fd = ParcelFileDescriptor.open(file(data.readString()),
                            ParcelFileDescriptor.MODE_READ_WRITE | ParcelFileDescriptor.MODE_CREATE);
                    long offset = data.readLong();
                    if (offset > 0) android.system.Os.lseek(fd.getFileDescriptor(), offset, android.system.OsConstants.SEEK_SET);
                    reply.writeNoException();
                    reply.writeTypedObject(fd, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "openRead": {
                    ParcelFileDescriptor fd = ParcelFileDescriptor.open(file(data.readString()), ParcelFileDescriptor.MODE_READ_ONLY);
                    reply.writeNoException();
                    reply.writeTypedObject(fd, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "openWriteAppMetadata": case "getAppMetadataFd": {
                    ParcelFileDescriptor fd = m.startsWith("open") || hasMetadata() ? openMetadata() : null;
                    reply.writeNoException();
                    reply.writeTypedObject(fd, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "removeAppMetadata": dropMetadata(); break;
                case "removeSplit": file(data.readString()).delete(); break;
                case "requestUserPreapproval": {
                    PackageInstaller.PreapprovalDetails d = data.readTypedObject(PackageInstaller.PreapprovalDetails.CREATOR);
                    IntentSender to = data.readTypedObject(IntentSender.CREATOR);
                    async(() -> send(to, id(), ask("agree", String.valueOf(id()), d.getPackageName(), String.valueOf(d.getLabel())), d.getPackageName(), true));
                    break;
                }
                case "commit": {
                    IntentSender to = data.readTypedObject(IntentSender.CREATOR);
                    async(() -> install(to));
                    break;
                }
                case "abandon":
                    discard();
                    Packages.notify("onSessionFinished", new Class<?>[] {int.class, boolean.class}, id(), false);
                    break;
                case "close": case "seal": case "setChecksums": case "transfer": break;
                default: return false;
            }
            reply.writeNoException();
            return true;
        });

        private boolean hasMetadata() { return metadata != null; }
        private int id() { return id; }
        private File dir() { return dir; }
    }

    private static Object field(Object o, String name) {
        try { return o.getClass().getField(name).get(o); } catch (ReflectiveOperationException e) { return null; }
    }

    private static final Binder INSTALLER = SystemStubs.service("package installer", "android.content.pm.IPackageInstaller", (m, data, reply) -> {
        switch (m) {
            case "createSession": { // (params, installerPackageName, attributionTag, userId)
                PackageInstaller.SessionParams p = data.readTypedObject(PackageInstaller.SessionParams.CREATOR);
                Session s = new Session(p, data.readString());
                reply.writeNoException();
                reply.writeInt(s.id);
                return true;
            }
            case "openSession": {
                Session s = SESSIONS.get(data.readInt());
                if (s == null) throw new SecurityException("no such session");
                s.active = true;
                reply.writeNoException();
                reply.writeStrongBinder(s.binder);
                return true;
            }
            case "abandonSession": {
                Session s = SESSIONS.get(data.readInt());
                if (s != null) s.discard();
                break;
            }
            case "getSessionInfo": {
                Session s = SESSIONS.get(data.readInt());
                reply.writeNoException();
                reply.writeTypedObject(s == null ? null : s.info(), 0);
                return true;
            }
            case "getAllSessions": case "getMySessions": {
                List<Object> out = new ArrayList<>();
                for (Session s : SESSIONS.values()) out.add(s.info());
                reply.writeNoException();
                reply.writeTypedObject((Parcelable) slice(out), Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            case "registerCallback": { IBinder b = data.readStrongBinder(); if (b != null) CALLBACKS.put(b, b); break; }
            case "unregisterCallback": { IBinder b = data.readStrongBinder(); if (b != null) CALLBACKS.remove(b); break; }
            case "updateSessionAppLabel": {
                Session s = SESSIONS.get(data.readInt());
                if (s != null) s.label = data.readString();
                break;
            }
            case "uninstall": { // (versionedPackage, callerPackage, flags, statusReceiver, userId)
                String name = data.readTypedObject(android.content.pm.VersionedPackage.CREATOR).getPackageName();
                data.readString();
                data.readInt();
                IntentSender to = data.readTypedObject(IntentSender.CREATOR);
                async(() -> uninstall(name, to));
                break;
            }
            default: return false;
        }
        reply.writeNoException();
        return true;
    });
}
