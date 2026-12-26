package alr;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.util.Log;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Map;

/** PendingIntents. Only those the hosted app made for its own components do anything when sent. */
final class PendingIntents {
    private static final String TAG = "ALRPendingIntent";
    private static final int BROADCAST = 1, ACTIVITY = 2, SERVICE = 4; // ActivityManager.INTENT_SENDER_*
    private static final Map<Object, Sender> SENDERS = new HashMap<>();

    private static final class Sender {
        final Object key;
        final int type, uid = Binder.getCallingUid(), flags;
        final String owner;
        volatile Intent[] intents;
        final Binder binder = SystemStubs.service("intent sender", "android.content.IIntentSender", (m, data, reply) -> {
            if (!m.equals("send")) return false; // (code, intent, resolvedType, token, receiver, permission, options)
            int code = data.readInt();
            Intent fill = data.readTypedObject(Intent.CREATOR);
            data.readString();
            data.readStrongBinder();
            send(code, fill, data.readStrongBinder());
            return true;
        });

        Sender(Object key, int type, String owner, Intent[] intents, int flags) {
            this.key = key;
            this.type = type;
            this.owner = owner;
            this.intents = intents;
            this.flags = flags;
        }

        void send(int code, Intent fill, IBinder finished) throws Exception {
            if ((flags & PendingIntent.FLAG_ONE_SHOT) != 0) synchronized (SENDERS) {
                if (SENDERS.remove(key) == null) return;
            }
            if (intents == null || intents.length == 0) return;
            Intent intent = new Intent(intents[intents.length - 1]);
            if (fill != null && (flags & PendingIntent.FLAG_IMMUTABLE) == 0) intent.fillIn(fill, 0);
            String to = intent.getComponent() != null ? intent.getComponent().getPackageName() : intent.getPackage();
            if (!SystemStubs.pkg.equals(owner) || type != BROADCAST && !owner.equals(to)) {
                Log.i(TAG, "not sent: type " + type + " from " + owner + " to " + to);
                return;
            }
            switch (type) {
                case BROADCAST: SystemStubs.deliver(intent, finished, code, null, null, owner); break;
                case SERVICE: ServiceBinding.start(intent, owner); break;
                case ACTIVITY: MiniRuntime.mainHandler().post(() -> {
                    try {
                        Context app = (Context) Class.forName("android.app.ActivityThread")
                                .getMethod("currentApplication").invoke(null);
                        app.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                    } catch (Throwable t) { Log.w(TAG, "activity not started: " + t); }
                });
                    break;
                default:
            }
        }
    }

    private static Sender find(IBinder binder) {
        synchronized (SENDERS) {
            for (Sender s : SENDERS.values()) if (s.binder == binder) return s;
        }
        return null;
    }

    /** What startIntentSenderForResult() is to start; null when it is neither one of the app's own activities nor Google's sign-in. */
    static Intent activity(IBinder binder, Intent fill) {
        Sender s = find(binder);
        if (s == null || s.type != ACTIVITY || s.intents == null || s.intents.length == 0) return null;
        // Of microG's, only the one there is a window for.
        if (!SystemStubs.pkg.equals(s.owner) && !(MiniRuntime.GMS_PACKAGE.equals(s.owner) && GoogleSignIn.asked(s.intents[s.intents.length - 1])))
            return null;
        if ((s.flags & PendingIntent.FLAG_ONE_SHOT) != 0) synchronized (SENDERS) { SENDERS.remove(s.key); }
        Intent intent = new Intent(s.intents[s.intents.length - 1]);
        if (fill != null && (s.flags & PendingIntent.FLAG_IMMUTABLE) == 0) intent.fillIn(fill, 0);
        return intent;
    }

    /** IActivityManager calls about intent senders; false for anything else. */
    static boolean activityCall(String m, Parcel data, Parcel reply) throws Exception {
        switch (m) {
            case "getIntentSenderWithFeature": {
                int type = data.readInt();
                String owner = data.readString();
                data.readString();                      // feature
                data.readStrongBinder();                // activity token
                String who = data.readString();
                int request = data.readInt();
                Intent[] intents = data.createTypedArray(Intent.CREATOR);
                data.createStringArray();               // resolved types
                int flags = data.readInt();
                // As in PendingIntentRecord.Key: the same request, and an intent that filters the same.
                Object key = Arrays.asList(type, owner, who, request, Binder.getCallingUid(),
                        intents == null || intents.length == 0 ? null
                                : new Intent.FilterComparison(intents[intents.length - 1]));
                Sender s;
                synchronized (SENDERS) {
                    s = SENDERS.get(key);
                    if (s != null && (flags & PendingIntent.FLAG_CANCEL_CURRENT) != 0) { SENDERS.remove(key); s = null; }
                    if (s != null && (flags & PendingIntent.FLAG_UPDATE_CURRENT) != 0) s.intents = intents;
                    if (s == null && (flags & PendingIntent.FLAG_NO_CREATE) == 0)
                        SENDERS.put(key, s = new Sender(key, type, owner, intents, flags));
                }
                reply.writeNoException();
                reply.writeStrongBinder(s == null ? null : s.binder);
                return true;
            }
            case "sendIntentSender": {
                data.readStrongBinder();                // caller
                Sender s = find(data.readStrongBinder());
                data.readStrongBinder();
                int code = data.readInt();
                Intent fill = data.readTypedObject(Intent.CREATOR);
                data.readString();
                if (s != null) s.send(code, fill, data.readStrongBinder());
                reply.writeNoException();
                reply.writeInt(s == null ? -96 /* START_CANCELED */ : 0);
                return true;
            }
            case "cancelIntentSender": {
                Sender s = find(data.readStrongBinder());
                if (s != null) synchronized (SENDERS) { SENDERS.remove(s.key); }
                reply.writeNoException();
                return true;
            }
            case "getInfoForIntentSender": {
                Sender s = find(data.readStrongBinder());
                reply.writeNoException();
                reply.writeTypedObject((android.os.Parcelable) Class.forName("android.app.ActivityManager$PendingIntentInfo")
                        .getConstructor(String.class, int.class, boolean.class, int.class)
                        .newInstance(s == null ? null : s.owner, s == null ? -1 : s.uid,
                                s != null && (s.flags & PendingIntent.FLAG_IMMUTABLE) != 0, s == null ? 0 : s.type), 1);
                return true;
            }
            default:
                return false;
        }
    }
}
