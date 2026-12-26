package alr;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ComponentName;
import android.content.Intent;
import android.os.IBinder;
import android.util.Log;
import android.view.View;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * The activity task manager's back stack: which activity is on screen, and what happens when one
 * finishes. A finished activity is destroyed, its result goes to the activity that asked for it, and
 * the one below is on screen again. The last activity stays for a while, as a splash activity may finish before
 * the next one has been started. Then the app ends, unless a service of it goes on: a phone would show the launcher.
 */
final class BackStack {
    private static final String TAG = "ALRMini";

    private static final class Entry {
        final IBinder token, resultTo;
        final String who;
        final int request;
        boolean finished, started, resumed, asking;
        Entry(IBinder token, IBinder resultTo, String who, int request) {
            this.token = token; this.resultTo = resultTo; this.who = who; this.request = request;
        }
    }

    /** Bottom to top. */
    private static final List<Entry> stack = new ArrayList<>();

    static synchronized void push(IBinder token, IBinder resultTo, String who, int request) {
        stack.add(new Entry(token, resultTo, who, request));
        hearRecreate();
        for (Entry e : stack) if (e.finished) destroyLater(e); // was kept as the last one
    }

    /** Token of the activity on screen. */
    static synchronized IBinder top() {
        Entry e = topEntry();
        return e == null ? null : e.token;
    }

    private static Entry topEntry() {
        for (int i = stack.size() - 1; i >= 0; i--) if (!stack.get(i).finished) return stack.get(i);
        return stack.isEmpty() ? null : stack.get(stack.size() - 1);
    }

    private static Entry find(IBinder token) {
        for (Entry e : stack) if (e.token == token) return e;
        return null;
    }

    static synchronized Activity activityOf(IBinder token) throws Exception {
        return token == null || find(token) == null ? null : activity(record(token));
    }

    private static synchronized Entry find(Activity a) throws Exception {
        for (Entry e : stack) if (activity(record(e.token)) == a) return e;
        return null;
    }

    /**
     * Called for the activity on screen before each frame. When it has just come there, pause the one that was,
     * and start or resume it: apps save in onPause, and refresh or go on in onResume. The covered activity is
     * not stopped, because it may still show through. True the first time an activity is shown.
     */
    static boolean show(Activity a) {
        try {
            Entry shown = find(a);
            if (Navigation.away || shown == null || shown.resumed || shown.finished || shown.asking && shown.started || a.isFinishing()) return false;
            List<Entry> covered = new ArrayList<>();
            synchronized (BackStack.class) {
                for (Entry e : stack) if (e != shown && e.resumed) covered.add(e);
            }
            for (Entry e : covered) pause(e);
            boolean first = !shown.started;
            shown.started = shown.resumed = true;
            Log.i(TAG, "on screen: " + a.getClass().getName());
            if (first) start(a);
            else resume(a);
            if (shown.asking) pause(shown); // asked while being created: the dialog comes over it only now
            return first;
        } catch (Throwable t) {
            Log.e(TAG, "java lifecycle failed", t);
            return false;
        }
    }

    private static void pause(Entry e) throws Exception {
        if (!e.resumed) return;
        e.resumed = false;
        Activity a = activity(record(e.token));
        if (a == null || a.isDestroyed()) return;
        perform(a, "performTopResumedActivityChanged", new Class<?>[] {boolean.class, String.class}, false, "alr");
        perform(a, "performPause", new Class<?>[0]);
    }

    /** Nothing is on screen any more: the window was minimised. show() resumes the top one when it is back. */
    static void hide() {
        try {
            List<Entry> all;
            synchronized (BackStack.class) { all = new ArrayList<>(stack); }
            for (Entry e : all) pause(e);
        } catch (Throwable t) { Log.e(TAG, "java lifecycle failed", t); }
    }

    /** Whether nothing is below this activity. */
    static synchronized boolean first(IBinder token) {
        for (Entry e : stack) if (!e.finished) return e.token == token;
        return true;
    }

    private static void resume(Activity a) throws Exception {
        perform(a, "performResume", new Class<?>[] {boolean.class, String.class}, false, "alr");
        perform(a, "performTopResumedActivityChanged", new Class<?>[] {boolean.class, String.class}, true, "alr");
    }

    /**
     * Activity.requestPermissions(). ALR asks the user about what it can give (see Packages.permit). The
     * activity is paused meanwhile as behind the real dialog, since many go on in the onResume that follows.
     */
    static void permissions(Activity a, int request, String[] names) {
        try {
            Entry e = find(a);
            if (e != null) {
                e.asking = true;
                pause(e);
            }
            Packages.permit(names, () -> MiniRuntime.mainHandler().postDelayed(() -> {
                try {
                    if (e != null) e.asking = false; // show() resumes it
                    Log.i(TAG, "permission answer for " + a.getClass().getName() + (a.isDestroyed() ? ", which is gone" : ""));
                    if (a.isDestroyed()) return;
                    int[] results = new int[names.length];
                    for (int n = 0; n < names.length; n++) results[n] = SystemStubs.permission(names[n], SystemStubs.pkg);
                    Intent result = new Intent();
                    result.putExtra("android.content.pm.extra.REQUEST_PERMISSIONS_NAMES", names);
                    result.putExtra("android.content.pm.extra.REQUEST_PERMISSIONS_RESULTS", results);
                    perform(a, "dispatchRequestPermissionsResult", new Class<?>[] {int.class, Intent.class}, request, result);
                } catch (Throwable t) { Log.e(TAG, "permission result failed", t); }
            }, 200));
        } catch (Throwable t) { Log.e(TAG, "permission request failed", t); }
    }

    /** Activity.finish(). Runs inside the caller's binder call, so the work is posted. */
    static synchronized boolean finish(IBinder token, int code, Intent data) {
        Entry e = find(token);
        if (e == null || e.finished) return false;
        e.finished = true;
        if (e.resultTo == null && stack.indexOf(e) == 0) GoogleSignIn.finished(code, data);
        if (e.resultTo != null && e.request >= 0) MiniRuntime.mainHandler().post(() -> deliver(e, code, data));
        if (topEntry() != e) destroyLater(e);
        else closeLater(token, System.getenv("ALR_CLOSE_WHEN_DONE") != null ? 1500 : 5000); // the former: started for this one screen
        return true;
    }

    /** The activity that wants the result of this one, null when nobody does. */
    static ComponentName caller(IBinder token) {
        try {
            Entry e;
            boolean first;
            synchronized (BackStack.class) { e = find(token); first = e != null && stack.indexOf(e) == 0; }
            if (e == null) return null;
            if (e.resultTo == null) return first ? GoogleSignIn.caller() : null;
            Activity a = activity(record(e.resultTo));
            return a == null ? null : a.getComponentName();
        } catch (Exception x) { Log.w(TAG, "caller unknown: " + x); return null; }
    }

    private static void closeLater(IBinder token, long ms) {
        MiniRuntime.mainHandler().postDelayed(() -> {
            if (top() != token) return;
            if (Toasts.any() || ServiceBinding.working()) {
                closeLater(token, 1000);
                return;
            }
            Log.i(TAG, "the app closed itself" + (Toasts.last() == null ? "" : ": " + Toasts.last().replace('\n', ' ')));
            System.exit(0);
        }, ms);
    }

    /** An activity ALR does not have was asked for a result: answer as if the user had gone straight back. */
    static void cancelled(IBinder resultTo, String who, int request) {
        if (resultTo == null || request < 0) return;
        MiniRuntime.mainHandler().post(() -> deliver(new Entry(null, resultTo, who, request), Activity.RESULT_CANCELED, null));
    }

    /** The result of something outside the app, for the activity that asked. */
    static void answer(IBinder resultTo, String who, int request, int code, Intent data) {
        if (resultTo == null || request < 0) return;
        MiniRuntime.mainHandler().post(() -> deliver(new Entry(null, resultTo, who, request), code, data));
    }

    /** Activity.finishAffinity(): the activity and everything below it. */
    static synchronized boolean finishAffinity(IBinder token) {
        int i = stack.indexOf(find(token));
        if (i < 0) return false;
        for (Entry e : new ArrayList<>(stack.subList(0, i + 1))) finish(e.token, Activity.RESULT_CANCELED, null);
        for (Entry e : stack) if (e.finished && topEntry() != e) destroyLater(e);
        return true;
    }

    private static void destroyLater(Entry e) {
        MiniRuntime.mainHandler().post(() -> destroy(e));
    }

    private static Object record(IBinder token) throws Exception {
        Object thread = thread();
        Field f = thread.getClass().getDeclaredField("mActivities");
        f.setAccessible(true);
        return ((Map<?, ?>) f.get(thread)).get(token);
    }

    private static Object thread() throws Exception {
        return Class.forName("android.app.ActivityThread").getMethod("currentActivityThread").invoke(null);
    }

    private static Activity activity(Object record) throws Exception {
        if (record == null) return null;
        Field f = record.getClass().getDeclaredField("activity");
        f.setAccessible(true);
        return (Activity) f.get(record);
    }

    private static void deliver(Entry e, int code, Intent data) {
        try {
            Activity to = activity(record(e.resultTo));
            if (to == null || to.isDestroyed()) return;
            if (data != null) data.setExtrasClassLoader(to.getClassLoader());
            Method m = Activity.class.getDeclaredMethod("dispatchActivityResult",
                    String.class, int.class, int.class, Intent.class, String.class);
            m.setAccessible(true);
            m.invoke(to, e.who, e.request, code, data, "finish");
            Log.i(TAG, "activity result " + code + " to " + to.getClass().getName());
        } catch (Throwable t) { Log.e(TAG, "activity result failed", t); }
    }

    private static void perform(Activity a, String method, Class<?>[] types, Object... args) throws Exception {
        Method m = Activity.class.getDeclaredMethod(method, types);
        m.setAccessible(true);
        try {
            m.invoke(a, args);
        } catch (java.lang.reflect.InvocationTargetException e) {
            throw e.getCause() instanceof Exception ? (Exception) e.getCause() : e;
        }
    }

    /**
     * Bring a created activity to the front the way ActivityThread does. onStart and onResume alone are not
     * enough: the perform methods around them also move fragments on and run the lifecycle callbacks that
     * androidx's Lifecycle (and all that observes it) lives on.
     */
    static void start(Activity a) throws Exception {
        perform(a, "performStart", new Class<?>[] {String.class}, "alr");
        Entry e = find(a);
        Object record = e == null ? null : record(e.token);
        android.os.Bundle saved = record == null ? null : (android.os.Bundle) field(record, "state").get(record); // only after recreate()
        if (saved != null) new Instrumentation().callActivityOnRestoreInstanceState(a, saved);
        new Instrumentation().callActivityOnPostCreate(a, saved);
        resume(a);
        if (saved != null) field(record, "state").set(record, null);
    }

    private static boolean hearing;

    /** Activity.recreate() is a message to ActivityThread's handler, whose own answer needs an activity it started. */
    private static void hearRecreate() {
        if (hearing) return;
        hearing = true;
        try {
            Object handler = field(thread(), "mH").get(thread());
            int recreate = handler.getClass().getField("RELAUNCH_ACTIVITY").getInt(null);
            Field callback = android.os.Handler.class.getDeclaredField("mCallback");
            callback.setAccessible(true);
            callback.set(handler, (android.os.Handler.Callback) m -> {
                if (m.what != recreate) return false;
                recreate((IBinder) m.obj);
                return true;
            });
        } catch (Throwable t) { Log.w(TAG, "recreate() will do nothing: " + t); }
    }

    /** The activity goes, with its state saved, and a new one takes its place; show() starts that as any other. */
    private static void recreate(IBinder token) {
        try {
            Entry e;
            synchronized (BackStack.class) { e = find(token); }
            Object record = record(token);
            Activity a = activity(record);
            if (e == null || e.finished || a == null || a.isFinishing()) return;
            if (a instanceof android.app.NativeActivity) { // its window and input belong to the running one
                Log.i(TAG, "recreate() ignored for " + a.getClass().getName());
                return;
            }
            if (!e.started && top() == token) show(a); // asked for in onCreate: a phone starts it first
            if (e.finished) return;
            pause(e);
            field(record, "paused").setBoolean(record, true);
            field(record, "stopped").setBoolean(record, !e.started);
            field(record, "mPreserveWindow").setBoolean(record, false);
            if (e.started) field(record, "state").set(record, null); // else it still has what was saved before
            View decor = a.getWindow().peekDecorView();
            if (decor != null) SurfaceFeed.forget(decor);
            e.started = e.resumed = false;
            for (Method m : thread().getClass().getDeclaredMethods()) {
                if (!m.getName().equals("handleRelaunchActivityInner")) continue;
                m.setAccessible(true);
                m.invoke(thread(), record, null, null, Class.forName("android.app.servertransaction.PendingTransactionActions")
                        .getConstructor().newInstance(), false, field(record, "overrideConfig").get(record),
                        field(record, "mActivityWindowInfo").get(record), "recreate");
                break;
            }
            detach(decor);
            Log.i(TAG, "activity recreated: " + a.getClass().getName());
            DecorLoop.request();
        } catch (Throwable t) {
            Throwable cause = t instanceof java.lang.reflect.InvocationTargetException ? t.getCause() : t;
            if (cause instanceof RuntimeException) throw (RuntimeException) cause; // the app's own, as on a phone
            Log.e(TAG, "activity recreate failed", cause);
        }
    }

    private static Field field(Object of, String name) throws NoSuchFieldException {
        Field f = of.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static void detach(View decor) throws Exception {
        if (decor == null || !decor.isAttachedToWindow()) return; // by MiniRuntime.attachDecor
        Method detach = View.class.getDeclaredMethod("dispatchDetachedFromWindow");
        detach.setAccessible(true);
        detach.invoke(decor);
    }

    private static void destroy(Entry e) {
        synchronized (BackStack.class) {
            if (!stack.contains(e) || topEntry() == e) return;
            stack.remove(e);
        }
        try {
            Object record = record(e.token);
            Activity a = activity(record);
            if (a == null) return;
            View decor = a.getWindow().peekDecorView();
            if (e.started) { // start and resume ran outside ActivityThread, so it would skip these
                pause(e);
                perform(a, "performStop", new Class<?>[] {boolean.class, String.class}, false, "finish");
            }
            if (decor != null) SurfaceFeed.forget(decor);
            for (Method m : thread().getClass().getDeclaredMethods()) {
                if (!m.getName().equals("handleDestroyActivity") || m.getParameterCount() != 4) continue;
                m.setAccessible(true);
                m.invoke(thread(), record, true, false, "finish");
                break;
            }
            detach(decor);
            Log.i(TAG, "activity finished: " + a.getClass().getName());
        } catch (Throwable t) { Log.e(TAG, "activity destroy failed", t); }
    }
}
