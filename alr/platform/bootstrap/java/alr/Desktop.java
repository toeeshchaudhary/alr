package alr;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationChannelGroup;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.net.Uri;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;
import android.service.notification.StatusBarNotification;
import android.util.Log;
import java.io.File;
import java.io.InputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * What apps hand to the rest of the phone: the clipboard, notifications, links and things to share.
 * The clipboard is the app's own. The others go to the computer's desktop through ALR's package desk
 * (manager/src/packages.rs), which asks the user before it opens or saves anything.
 */
final class Desktop {
    private static final String TAG = "ALRDesktop";
    /** The package that seems to own the browser and the share target. */
    static final String PKG = "alr.desktop";

    // ------------------------------------------------------------------ clipboard

    private static ClipData clip;
    private static final Map<IBinder, IBinder> CLIP_LISTENERS = new ConcurrentHashMap<>();

    static Binder clipboard() {
        return SystemStubs.service("clipboard", "android.content.IClipboard", (m, data, reply) -> {
            switch (m) {
                case "setPrimaryClip": case "setPrimaryClipAsPackage":
                    changeClip(data.readTypedObject(ClipData.CREATOR));
                    reply.writeNoException();
                    return true;
                case "clearPrimaryClip":
                    changeClip(null);
                    reply.writeNoException();
                    return true;
                case "getPrimaryClip": {
                    ClipData now = clip();
                    reply.writeNoException();
                    reply.writeTypedObject(now, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "getPrimaryClipDescription": {
                    ClipData now = clip();
                    reply.writeNoException();
                    reply.writeTypedObject(now == null ? null : now.getDescription(), Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "hasPrimaryClip":
                    reply.writeNoException();
                    reply.writeBoolean(clip() != null);
                    return true;
                case "hasClipboardText": {
                    ClipData now = clip();
                    CharSequence text = now == null || now.getItemCount() == 0 ? null : now.getItemAt(0).getText();
                    reply.writeNoException();
                    reply.writeBoolean(text != null && text.length() > 0);
                    return true;
                }
                case "addPrimaryClipChangedListener": case "removePrimaryClipChangedListener": {
                    IBinder listener = data.readStrongBinder();
                    if (listener != null && m.startsWith("add")) CLIP_LISTENERS.put(listener, listener);
                    else if (listener != null) CLIP_LISTENERS.remove(listener);
                    reply.writeNoException();
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    private static synchronized ClipData clip() { return clip; }

    private static void changeClip(ClipData to) throws Exception {
        synchronized (Desktop.class) { clip = to; }
        for (IBinder l : CLIP_LISTENERS.keySet()) {
            if (!l.isBinderAlive()) { CLIP_LISTENERS.remove(l); continue; }
            Object listener = Class.forName("android.content.IOnPrimaryClipChangedListener$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, l);
            Class.forName("android.content.IOnPrimaryClipChangedListener").getMethod("dispatchPrimaryClipChanged").invoke(listener);
        }
    }

    // ------------------------------------------------------------------ notifications

    private static final Map<List<Object>, StatusBarNotification> SHOWN = new LinkedHashMap<>();
    private static final Map<String, NotificationChannel> CHANNELS = new LinkedHashMap<>();
    private static final Map<String, NotificationChannelGroup> GROUPS = new LinkedHashMap<>();

    /** INotificationManager calls of the hosted app; microG's are accepted and shown to nobody. */
    static boolean notificationCall(String m, Parcel data, Parcel reply) throws Exception {
        if (ServiceBinding.providerCaller()) return false;
        switch (m) {
            case "enqueueNotificationWithTag": { // (package, opPackage, tag, id, notification, user)
                String owner = data.readString(), op = data.readString(), tag = data.readString();
                int id = data.readInt();
                Notification n = data.readTypedObject(Notification.CREATOR);
                reply.writeNoException();
                if (n != null && SystemStubs.notificationsEnabled(owner)) post(owner, op, tag, id, n);
                return true;
            }
            case "cancelNotificationWithTag": { // (package, opPackage, tag, id, user)
                data.readString();
                data.readString();
                String tag = data.readString();
                cancel(tag, data.readInt());
                reply.writeNoException();
                return true;
            }
            case "cancelAllNotifications": {
                List<StatusBarNotification> all;
                synchronized (SHOWN) { all = new ArrayList<>(SHOWN.values()); }
                for (StatusBarNotification s : all)
                    if ((s.getNotification().flags & Notification.FLAG_FOREGROUND_SERVICE) == 0) cancel(s.getTag(), s.getId());
                reply.writeNoException();
                return true;
            }
            case "getActiveNotifications": case "getActiveNotificationsWithAttribution": {
                StatusBarNotification[] all;
                synchronized (SHOWN) { all = SHOWN.values().toArray(new StatusBarNotification[0]); }
                reply.writeNoException();
                reply.writeTypedArray(all, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            case "getAppActiveNotifications": {
                List<StatusBarNotification> all;
                synchronized (SHOWN) { all = new ArrayList<>(SHOWN.values()); }
                reply.writeNoException();
                SystemStubs.writeSlice(reply, all);
                return true;
            }
            case "createNotificationChannels": {
                data.readString();
                synchronized (SHOWN) {
                    for (Object c : slice(data)) {
                        NotificationChannel now = (NotificationChannel) c, old = CHANNELS.get(now.getId());
                        // The settings of a channel that exists are the user's; only its texts change.
                        if (old == null) CHANNELS.put(now.getId(), now);
                        else { old.setName(now.getName()); old.setDescription(now.getDescription()); }
                    }
                }
                reply.writeNoException();
                return true;
            }
            case "createNotificationChannelGroups": {
                data.readString();
                synchronized (SHOWN) {
                    for (Object g : slice(data)) GROUPS.put(((NotificationChannelGroup) g).getId(), (NotificationChannelGroup) g);
                }
                reply.writeNoException();
                return true;
            }
            case "getNotificationChannel": case "getConversationNotificationChannel": { // (package, user, target, id, ...)
                data.readString();
                data.readInt();
                data.readString();
                NotificationChannel found;
                synchronized (SHOWN) { found = CHANNELS.get(data.readString()); }
                reply.writeNoException();
                reply.writeTypedObject(found, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            case "getNotificationChannels": {
                List<NotificationChannel> all;
                synchronized (SHOWN) { all = new ArrayList<>(CHANNELS.values()); }
                reply.writeNoException();
                SystemStubs.writeSlice(reply, all);
                return true;
            }
            case "getNotificationChannelGroup": {
                data.readString();
                NotificationChannelGroup found;
                synchronized (SHOWN) { found = GROUPS.get(data.readString()); }
                reply.writeNoException();
                reply.writeTypedObject(found, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                return true;
            }
            case "getNotificationChannelGroups": {
                List<NotificationChannelGroup> all;
                synchronized (SHOWN) { all = new ArrayList<>(GROUPS.values()); }
                reply.writeNoException();
                SystemStubs.writeSlice(reply, all);
                return true;
            }
            case "deleteNotificationChannel": case "deleteNotificationChannelGroup": {
                data.readString();
                String id = data.readString();
                synchronized (SHOWN) { (m.endsWith("Group") ? GROUPS : CHANNELS).remove(id); }
                reply.writeNoException();
                return true;
            }
            case "getPackageImportance":
                data.readString();
                reply.writeNoException();
                reply.writeInt(NotificationManager.IMPORTANCE_DEFAULT);
                return true;
            default:
                return false;
        }
    }

    static List<?> slice(Parcel data) throws Exception {
        Class<?> type = Class.forName("android.content.pm.ParceledListSlice");
        Object slice = data.readTypedObject((Parcelable.Creator<?>) type.getField("CREATOR").get(null));
        return slice == null ? new ArrayList<>() : (List<?>) type.getMethod("getList").invoke(slice);
    }

    @SuppressWarnings("deprecation")
    private static void post(String owner, String op, String tag, int id, Notification n) {
        List<Object> key = List.of(String.valueOf(tag), id);
        StatusBarNotification s = new StatusBarNotification(owner, op, id, tag, MiniRuntime.hostedUid(),
                android.os.Process.myPid(), 0, n, android.os.Process.myUserHandle(), System.currentTimeMillis());
        boolean update;
        NotificationChannel channel;
        synchronized (SHOWN) {
            update = SHOWN.put(key, s) != null;
            channel = CHANNELS.get(n.getChannelId());
        }
        // Players, transfers and services that say they run belong in a list, which a desktop does not have.
        boolean quiet = (n.flags & (Notification.FLAG_ONGOING_EVENT | Notification.FLAG_FOREGROUND_SERVICE | Notification.FLAG_GROUP_SUMMARY)) != 0
                || n.extras.getInt(Notification.EXTRA_PROGRESS_MAX) > 0 || n.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE)
                || channel != null && channel.getImportance() <= NotificationManager.IMPORTANCE_LOW
                || update && (n.flags & Notification.FLAG_ONLY_ALERT_ONCE) != 0;
        CharSequence title = n.extras.getCharSequence(Notification.EXTRA_TITLE), text = n.extras.getCharSequence(Notification.EXTRA_TEXT);
        if (quiet || !Packages.ON || title == null && text == null) return;
        String name = "n" + Integer.toHexString(key.hashCode());
        Thread wait = new Thread(() -> {
            // Answered when the user has clicked it, it was replaced, or it is gone.
            String[] answer = Packages.ask(500, "notify", name, title == null ? "" : title.toString(), text == null ? "" : text.toString());
            if (!answer[0].equals("ok") || !answer[1].equals("clicked")) return;
            try {
                if (n.contentIntent != null) n.contentIntent.send();
                if ((n.flags & Notification.FLAG_AUTO_CANCEL) != 0) synchronized (SHOWN) { SHOWN.remove(key, s); }
            } catch (PendingIntent.CanceledException e) { Log.i(TAG, "the notification's intent was cancelled"); }
        }, "alr-notification");
        wait.setDaemon(true);
        wait.start();
    }

    private static void cancel(String tag, int id) {
        List<Object> key = List.of(String.valueOf(tag), id);
        synchronized (SHOWN) { if (SHOWN.remove(key) == null) return; }
        if (Packages.ON) Packages.async(() -> Packages.ask(500, "unnotify", "n" + Integer.toHexString(key.hashCode())));
    }

    // ------------------------------------------------------------------ links and sharing

    private static boolean link(Intent i) {
        String scheme = i.getScheme();
        return Intent.ACTION_VIEW.equals(i.getAction()) && ("https".equals(scheme) || "http".equals(scheme) || "mailto".equals(scheme))
                || Intent.ACTION_SENDTO.equals(i.getAction()) && "mailto".equals(scheme);
    }

    private static boolean share(Intent i) {
        String a = i.getAction();
        return Intent.ACTION_SEND.equals(a) || Intent.ACTION_SEND_MULTIPLE.equals(a)
                || Intent.ACTION_VIEW.equals(a) && "content".equals(i.getScheme());
    }

    /** The desktop as an activity that handles `i`, or null. */
    static ActivityInfo handler(Intent i) {
        if (!Packages.ON || i == null || i.getComponent() != null || i.getPackage() != null && !i.getPackage().equals(PKG)) return null;
        boolean link = link(i), files = PickedFiles.kind(i) != null;
        if (!link && !files && !share(i)) return null;
        ActivityInfo a = new ActivityInfo();
        a.packageName = PKG;
        a.name = PKG + (link ? ".Browser" : files ? ".Files" : ".Share");
        a.nonLocalizedLabel = link ? "Desktop browser" : files ? "Files" : "Desktop";
        a.exported = a.enabled = true;
        a.applicationInfo = application();
        return a;
    }

    private static ApplicationInfo application() {
        ApplicationInfo app = new ApplicationInfo();
        app.packageName = PKG;
        app.nonLocalizedLabel = "Desktop";
        app.flags = ApplicationInfo.FLAG_SYSTEM | ApplicationInfo.FLAG_INSTALLED;
        app.enabled = true;
        app.targetSdkVersion = 36;
        return app;
    }

    /** The desktop as a package: apps look up the browser they were told about before they open a page in it. */
    static android.content.pm.PackageInfo info() {
        android.content.pm.PackageInfo p = new android.content.pm.PackageInfo();
        p.packageName = PKG;
        p.versionName = "1";
        p.applicationInfo = application();
        p.signatures = new android.content.pm.Signature[0]; // signed by nobody
        return p;
    }

    private static boolean elsewhere(Intent i) {
        return i.getComponent() != null ? !i.getComponent().getPackageName().equals(PKG)
                : i.getPackage() != null && !i.getPackage().equals(PKG);
    }

    /** startActivityForResult() for a file; false when `i` is for something else. */
    @SuppressWarnings("deprecation")
    static boolean pick(Intent i, PickedFiles.Answer answer) {
        if (!Packages.ON || i == null) return false;
        if (Intent.ACTION_CHOOSER.equals(i.getAction())) i = i.getParcelableExtra(Intent.EXTRA_INTENT);
        return i != null && !elsewhere(i) && PickedFiles.start(i, answer);
    }

    /** startActivity() for something only the desktop can do; false when it cannot either. */
    @SuppressWarnings("deprecation")
    static boolean startActivity(Intent i) {
        if (!Packages.ON || i == null) return false;
        if (Intent.ACTION_CHOOSER.equals(i.getAction())) {
            Intent inner = i.getParcelableExtra(Intent.EXTRA_INTENT);
            return inner != null && !Intent.ACTION_CHOOSER.equals(inner.getAction()) && startActivity(inner);
        }
        if (elsewhere(i)) return false;
        if (link(i)) {
            String uri = i.getDataString();
            Packages.async(() -> Packages.ask(50, "open", uri));
            return true;
        }
        if (!share(i)) return false;
        List<Uri> files = new ArrayList<>();
        if (Intent.ACTION_VIEW.equals(i.getAction())) files.add(i.getData());
        else if (Intent.ACTION_SEND_MULTIPLE.equals(i.getAction())) {
            List<Uri> all = i.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (all != null) files.addAll(all);
        } else if (i.getParcelableExtra(Intent.EXTRA_STREAM) instanceof Uri) files.add(i.getParcelableExtra(Intent.EXTRA_STREAM));
        CharSequence text = i.getCharSequenceExtra(Intent.EXTRA_TEXT);
        if (files.isEmpty() && text == null) return false;
        Packages.async(() -> {
            for (Uri u : files) save(u);
            if (files.isEmpty()) hand("copy", "text", new java.io.ByteArrayInputStream(text.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8)));
        });
        return true;
    }

    private static void save(Uri uri) {
        try {
            android.content.ContentResolver from = Packages.context().getContentResolver();
            String name = uri.getLastPathSegment();
            try (android.database.Cursor c = from.query(uri, new String[] {android.provider.OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (c != null && c.moveToFirst() && c.getString(0) != null) name = c.getString(0);
            } catch (RuntimeException e) { Log.i(TAG, "no name for a shared file: " + e); }
            hand("save", name == null ? "file" : name, from.openInputStream(uri));
        } catch (Exception e) { Log.w(TAG, "cannot read what is shared: " + e); }
    }

    private static int handed;

    /** Give the desk some bytes and say what they are for. */
    private static void hand(String what, String name, InputStream bytes) {
        String id;
        synchronized (Desktop.class) { id = String.valueOf(++handed); }
        File file = new File(Packages.DIR, "files/" + id);
        try (InputStream in = bytes) {
            Files.copy(in, file.toPath());
            Packages.ask(50, what, id, name);
        } catch (Exception e) { Log.w(TAG, "cannot hand over what is shared: " + e); }
        file.delete();
    }
}
