package alr;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.IBinder;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * The activity task manager's back stack: which activity is on screen, and what happens when one
 * finishes. A finished activity is destroyed, its result goes to the activity that asked for it, and
 * the one below is on screen again. The last activity stays: there is no launcher to return to, and
 * a splash activity may finish before the next one has been started.
 */
final class BackStack {
    private static final String TAG = "ALRMini";

    private static final class Entry {
        final IBinder token, resultTo;
        final String who;
        final int request;
        boolean finished, started;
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

    /** True the first time an activity comes on screen: it still needs start and resume. */
    static synchronized boolean start(Activity a) throws Exception {
        if (a.isFinishing()) return false;
        for (Entry e : stack) if (activity(record(e.token)) == a) return !e.started && (e.started = true);
        return false;
    }

    /** Activity.finish(). Runs inside the caller's binder call, so the work is posted. */
    static synchronized boolean finish(IBinder token, int code, Intent data) {
        Entry e = find(token);
        if (e == null || e.finished) return false;
        e.finished = true;
        if (e.resultTo != null && e.request >= 0) MiniRuntime.mainHandler().post(() -> deliver(e, code, data));
        if (topEntry() != e) destroyLater(e);
        return true;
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
    static void resume(Activity a) throws Exception {
        perform(a, "performStart", new Class<?>[] {String.class}, "alr");
        new Instrumentation().callActivityOnPostCreate(a, null);
        perform(a, "performResume", new Class<?>[] {boolean.class, String.class}, false, "alr");
        perform(a, "performTopResumedActivityChanged", new Class<?>[] {boolean.class, String.class}, true, "alr");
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
                perform(a, "performPause", new Class<?>[0]);
                perform(a, "performStop", new Class<?>[] {boolean.class, String.class}, false, "finish");
            }
            if (decor != null) SurfaceFeed.forget(decor);
            for (Method m : thread().getClass().getDeclaredMethods()) {
                if (!m.getName().equals("handleDestroyActivity") || m.getParameterCount() != 4) continue;
                m.setAccessible(true);
                m.invoke(thread(), record, true, false, "finish");
                break;
            }
            // Only the decor's children were attached (MiniRuntime.attachDecor).
            if (decor instanceof ViewGroup) {
                Method detach = View.class.getDeclaredMethod("dispatchDetachedFromWindow");
                detach.setAccessible(true);
                ViewGroup g = (ViewGroup) decor;
                for (int i = 0; i < g.getChildCount(); i++)
                    if (g.getChildAt(i).isAttachedToWindow()) detach.invoke(g.getChildAt(i));
            }
            Log.i(TAG, "activity finished: " + a.getClass().getName());
        } catch (Throwable t) { Log.e(TAG, "activity destroy failed", t); }
    }
}
