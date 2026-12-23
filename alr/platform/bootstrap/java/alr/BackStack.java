package alr;

import android.app.Activity;
import android.app.Instrumentation;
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
 * the one below is on screen again. The last activity stays: there is no launcher to return to, and
 * a splash activity may finish before the next one has been started. ALR_CLOSE_WHEN_DONE ends the app instead.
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
            if (shown == null || shown.resumed || shown.finished || shown.asking && shown.started || a.isFinishing()) return false;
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
        if (e.resultTo != null && e.request >= 0) MiniRuntime.mainHandler().post(() -> deliver(e, code, data));
        if (topEntry() != e) destroyLater(e);
        else if (System.getenv("ALR_CLOSE_WHEN_DONE") != null) // started for this one screen
            MiniRuntime.mainHandler().postDelayed(() -> { if (top() == token) System.exit(0); }, 1500);
        return true;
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
        new Instrumentation().callActivityOnPostCreate(a, null);
        resume(a);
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
            if (decor != null && decor.isAttachedToWindow()) { // by MiniRuntime.attachDecor
                Method detach = View.class.getDeclaredMethod("dispatchDetachedFromWindow");
                detach.setAccessible(true);
                detach.invoke(decor);
            }
            Log.i(TAG, "activity finished: " + a.getClass().getName());
        } catch (Throwable t) { Log.e(TAG, "activity destroy failed", t); }
    }
}
