package alr;

import android.app.PendingIntent;
import android.content.Intent;
import android.media.AudioAttributes;
import android.media.MediaMetadata;
import android.media.Rating;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;
import android.os.ResultReceiver;
import android.text.TextUtils;
import android.util.Log;
import android.view.KeyEvent;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.concurrent.CopyOnWriteArraySet;

/** ISessionManager: a media session holds what the player publishes, tells its controllers, and hands
 *  their transport commands to the player. */
final class MediaSessions {
    private static final String TAG = "ALRMediaSession";
    private static final String SESSION = "android.media.session.ISession";
    private static final String CONTROLLER = "android.media.session.ISessionController";

    static Binder manager() {
        return SystemStubs.service("media_session", "android.media.session.ISessionManager", (m, data, reply) -> {
            if (!m.equals("createSession")) return false;
            String owner = data.readString();
            IBinder callback = data.readStrongBinder();
            String tag = data.readString();
            Bundle info = data.readTypedObject(Bundle.CREATOR);
            reply.writeNoException();
            reply.writeStrongBinder(new Session(owner, callback, tag, info).session);
            return true;
        });
    }

    private static final class Session {
        final String owner, tag;
        final IBinder callback;
        final Bundle info;
        final int uid = Binder.getCallingUid();
        final Set<IBinder> controllers = new CopyOnWriteArraySet<>();
        final Binder session = SystemStubs.service("session", SESSION, this::session);
        final Binder controller = SystemStubs.service("session controller", CONTROLLER, this::controller);
        volatile MediaMetadata metadata;
        volatile PlaybackState state;
        volatile PendingIntent launch;
        volatile Bundle extras;
        volatile List<?> queue;
        volatile CharSequence queueTitle;
        volatile long flags;
        volatile int ratingType;
        volatile AudioAttributes audio = new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build();

        Session(String owner, IBinder callback, String tag, Bundle info) {
            this.owner = owner;
            this.callback = callback;
            this.tag = tag;
            this.info = info;
        }

        private boolean session(String m, Parcel data, Parcel reply) throws Exception {
            switch (m) {
                case "getController":
                    reply.writeNoException();
                    reply.writeStrongBinder(controller);
                    return true;
                case "getBinderForSetQueue": {
                    Class<?> item = Class.forName("android.media.session.MediaSession$QueueItem");
                    java.util.function.Consumer<List<?>> set = q -> { queue = q; tell("onQueueChanged", slice(q)); };
                    reply.writeNoException();
                    reply.writeStrongBinder((IBinder) Class.forName("android.media.session.ParcelableListBinder")
                            .getConstructor(Class.class, java.util.function.Consumer.class).newInstance(item, set));
                    return true;
                }
                case "setMetadata": tell("onMetadataChanged", metadata = data.readTypedObject(MediaMetadata.CREATOR)); break;
                case "setPlaybackState": tell("onPlaybackStateChanged", state = data.readTypedObject(PlaybackState.CREATOR)); break;
                case "setExtras": tell("onExtrasChanged", extras = data.readTypedObject(Bundle.CREATOR)); break;
                case "setQueueTitle":
                    queueTitle = data.readInt() == 0 ? null : TextUtils.CHAR_SEQUENCE_CREATOR.createFromParcel(data);
                    tell("onQueueTitleChanged", queueTitle);
                    break;
                case "resetQueue": queue = null; tell("onQueueChanged", (Object) null); break;
                case "sendEvent": tell("onEvent", data.readString(), data.readTypedObject(Bundle.CREATOR)); break;
                case "destroySession": tell("onSessionDestroyed"); controllers.clear(); break;
                case "setLaunchPendingIntent": launch = data.readTypedObject(PendingIntent.CREATOR); break;
                case "setFlags": flags = data.readInt(); break;
                case "setRatingType": ratingType = data.readInt(); break;
                case "setPlaybackToLocal": {
                    AudioAttributes a = data.readTypedObject(AudioAttributes.CREATOR);
                    if (a != null) audio = a;
                    break;
                }
                default: return false;
            }
            reply.writeNoException();
            return true;
        }

        private boolean controller(String m, Parcel data, Parcel reply) throws Exception {
            switch (m) {
                case "registerCallback":
                case "unregisterCallback": {
                    if (m.equals("registerCallback")) data.readString();
                    IBinder c = data.readStrongBinder();
                    if (c != null && m.equals("registerCallback")) controllers.add(c); else controllers.remove(c);
                    reply.writeNoException();
                    return true;
                }
                case "getMetadata": return typed(reply, metadata);
                case "getPlaybackState": return typed(reply, state);
                case "getExtras": return typed(reply, extras);
                case "getSessionInfo": return typed(reply, info == null ? new Bundle() : info);
                case "getLaunchPendingIntent": return typed(reply, launch);
                case "getQueue": return typed(reply, (Parcelable) slice(queue));
                case "getVolumeAttributes": return typed(reply, (Parcelable) Class
                        .forName("android.media.session.MediaController$PlaybackInfo")
                        .getConstructor(int.class, int.class, int.class, int.class, AudioAttributes.class, String.class)
                        .newInstance(1 /* local */, 2 /* absolute */, 15, 15, audio, null));
                case "getQueueTitle":
                    reply.writeNoException();
                    reply.writeInt(queueTitle == null ? 0 : 1);
                    if (queueTitle != null) TextUtils.writeToParcel(queueTitle, reply, 1);
                    return true;
                case "getPackageName": reply.writeNoException(); reply.writeString(owner); return true;
                case "getTag": reply.writeNoException(); reply.writeString(tag); return true;
                case "getFlags": reply.writeNoException(); reply.writeLong(flags); return true;
                case "getRatingType": reply.writeNoException(); reply.writeInt(ratingType); return true;
                case "adjustVolume": case "setVolumeTo": return false; // local playback: the host's volume
                case "sendMediaButton": {
                    String from = data.readString();
                    KeyEvent key = data.readTypedObject(KeyEvent.CREATOR);
                    command("onMediaButton", from, new Intent(Intent.ACTION_MEDIA_BUTTON)
                            .putExtra(Intent.EXTRA_KEY_EVENT, key), 0, null);
                    reply.writeNoException();
                    reply.writeBoolean(true);
                    return true;
                }
                default: // play, seekTo, sendCustomAction, ...: the player's callback takes the same arguments
                    String on = m.equals("skipToQueueItem") ? "onSkipToTrack"
                            : "on" + (m.startsWith("send") ? m.substring(4)
                                    : Character.toUpperCase(m.charAt(0)) + m.substring(1));
                    Method target = method("android.media.session.ISessionCallback", on);
                    if (target == null) return false;
                    String from = data.readString();
                    Class<?>[] types = target.getParameterTypes(); // (package, pid, uid, ...)
                    Object[] args = new Object[types.length - 3];
                    for (int i = 0; i < args.length; i++) args[i] = read(data, types[i + 3]);
                    command(on, from, args);
                    reply.writeNoException();
                    return true;
            }
        }

        private void command(String method, String from, Object... args) {
            Object[] all = new Object[args.length + 3];
            all[0] = from;
            all[1] = Binder.getCallingPid();
            all[2] = Binder.getCallingUid();
            System.arraycopy(args, 0, all, 3, args.length);
            call("android.media.session.ISessionCallback", callback, method, all);
        }

        private void tell(String method, Object... args) {
            for (IBinder c : controllers)
                if (!call("android.media.session.ISessionControllerCallback", c, method, args)) controllers.remove(c);
        }
    }

    private static boolean typed(Parcel reply, Parcelable value) {
        reply.writeNoException();
        reply.writeTypedObject(value, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
        return true;
    }

    private static Object slice(List<?> items) {
        if (items == null) return null;
        try {
            return Class.forName("android.content.pm.ParceledListSlice").getConstructor(List.class)
                    .newInstance(new ArrayList<>(items));
        } catch (ReflectiveOperationException e) { return null; }
    }

    private static Object read(Parcel p, Class<?> type) {
        if (type == String.class) return p.readString();
        if (type == long.class) return p.readLong();
        if (type == float.class) return p.readFloat();
        if (type == int.class) return p.readInt();
        if (type == Bundle.class) return p.readTypedObject(Bundle.CREATOR);
        if (type == Uri.class) return p.readTypedObject(Uri.CREATOR);
        if (type == Rating.class) return p.readTypedObject(Rating.CREATOR);
        if (type == ResultReceiver.class) return p.readTypedObject(ResultReceiver.CREATOR);
        throw new IllegalArgumentException(type.getName());
    }

    private static Method method(String iface, String name) throws ClassNotFoundException {
        for (Method m : Class.forName(iface).getMethods()) if (m.getName().equals(name)) return m;
        return null;
    }

    /** False when the other side is gone. */
    private static boolean call(String iface, IBinder target, String method, Object... args) {
        if (target == null) return true;
        try {
            Object proxy = Class.forName(iface + "$Stub").getMethod("asInterface", IBinder.class).invoke(null, target);
            method(iface, method).invoke(proxy, args);
        } catch (java.lang.reflect.InvocationTargetException e) {
            Log.w(TAG, method + " failed: " + e.getCause());
            return !(e.getCause() instanceof android.os.DeadObjectException);
        } catch (Exception e) { Log.w(TAG, method + " failed: " + e); }
        return true;
    }
}
