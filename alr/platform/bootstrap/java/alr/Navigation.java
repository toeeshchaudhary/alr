package alr;

import android.app.Activity;
import android.app.NativeActivity;
import android.graphics.Rect;
import android.os.IBinder;
import android.os.SystemClock;
import android.util.Log;
import android.util.Pair;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;

import java.io.File;
import java.io.FileOutputStream;
import java.lang.reflect.Field;
import java.util.List;

/**
 * Back and home. The host window recognises the swipes (gestures.rs) and sends what they mean; here back reaches the
 * app the way it asked for it: as a callback, or as the key. The other way, the window is told where it must
 * leave the edges alone. Main thread.
 */
final class Navigation {
    private static final String TAG = "ALRMini", DIR = "/dev/alr-frames/";
    static final int RECORD = 6;
    private static final int BACK = 0, AWAY = 1, HERE = 2;

    private static String told;
    /** The window is minimised: nothing is on screen. */
    static boolean away;

    static void record(int action, Activity act) {
        if (action == BACK && act != null) back(act);
        else if (action == AWAY && act != null && !(act instanceof NativeActivity)) { away = true; BackStack.hide(); }
        else if (action == HERE && away) { away = false; DecorLoop.request(); } // the next frame resumes it
    }

    /** Escape goes to the app first. When nobody wants it, it is back, as on a phone with a keyboard. */
    static boolean escape(KeyEvent up, boolean handled, Activity act) {
        if (up.getKeyCode() != KeyEvent.KEYCODE_ESCAPE || handled) return false;
        back(act);
        return true;
    }

    static void back(Activity act) {
        try {
            View root = SubWindows.focusRoot();
            if (root == null) root = act.getWindow().getDecorView();
            Window window = windowOf(root);
            Runnable callback = window == null ? null : callback(window);
            Log.i(TAG, "back: " + (callback != null ? "callback" : "key") + " for " + root.getClass().getSimpleName() + " of " + act.getClass().getName());
            if (callback != null) { callback.run(); return; }
            long now = SystemClock.uptimeMillis();
            for (int action = 0; action < 2; action++) {
                KeyEvent key = key(action, now);
                if (!SubWindows.key(key)) act.dispatchKeyEvent(key);
            }
        } catch (Throwable t) { Log.e(TAG, "back failed", t); }
    }

    static KeyEvent key(int action, long now) {
        return new KeyEvent(now, now, action, KeyEvent.KEYCODE_BACK, 0, 0, KeyCharacterMap.VIRTUAL_KEYBOARD, 0,
                KeyEvent.FLAG_FROM_SYSTEM | KeyEvent.FLAG_VIRTUAL_HARD_KEY, InputDevice.SOURCE_KEYBOARD);
    }

    private static Window windowOf(View root) {
        try {
            Object w = field(root, "mWindow"); // DecorView
            return w instanceof Window ? (Window) w : null;
        } catch (ReflectiveOperationException e) { return null; }
    }

    /** The OnBackInvokedCallback on top, null when the app does not use them. */
    private static Runnable callback(Window window) throws Exception {
        Object dispatcher = window.getOnBackInvokedDispatcher();
        Object actual = field(dispatcher, "mActualDispatcher");
        Object top = null;
        if (actual != null) {
            java.lang.reflect.Method m = actual.getClass().getDeclaredMethod("getTopCallback");
            m.setAccessible(true);
            top = m.invoke(actual);
        } else { // still in the window's own list, waiting for a ViewRootImpl to take them over
            int best = Integer.MIN_VALUE;
            for (Object entry : (List<?>) field(dispatcher, "mCallbacks")) {
                Pair<?, ?> p = (Pair<?, ?>) entry;
                if ((Integer) p.second >= best) { best = (Integer) p.second; top = p.first; } // among equals the latest
            }
        }
        android.window.OnBackInvokedCallback c = (android.window.OnBackInvokedCallback) top;
        return c == null ? null : c::onBackInvoked;
    }

    private static Object field(Object of, String name) throws ReflectiveOperationException {
        Field f = of.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(of);
    }

    /** Activity.onBackPressed() at its end asks the system. The first screen leaves for the launcher, others finish. */
    static void pressed(IBinder token, IBinder answer) {
        if (BackStack.first(token)) {
            MiniRuntime.mainHandler().post(() -> publish("window.home", "back"));
            return;
        }
        try {
            Object callback = Class.forName("android.app.IRequestFinishCallback$Stub").getMethod("asInterface", IBinder.class).invoke(null, answer);
            callback.getClass().getMethod("requestFinish").invoke(callback);
        } catch (Throwable t) { Log.e(TAG, "back: finish", t); }
    }

    /** Activity.moveTaskToBack(): apps that handle back on their first screen themselves leave this way. */
    static boolean toBack(IBinder token, boolean fromAny) {
        if (!fromAny && !BackStack.first(token)) return false;
        MiniRuntime.mainHandler().post(() -> publish("window.home", "back"));
        return true;
    }

    /** Tell the window where the app wants the edges for itself: views it named, and all of a full-screen app. */
    static void tellEdges(Activity act, View decor) {
        StringBuilder s = new StringBuilder(fullScreen(act.getWindow(), decor) ? "full\n" : "\n");
        exclusions(decor, s, new int[2]);
        if (s.toString().equals(told)) return;
        told = s.toString();
        publish("window.edges", told);
    }

    private static boolean fullScreen(Window w, View decor) {
        if ((decor.getWindowSystemUiVisibility() & View.SYSTEM_UI_FLAG_HIDE_NAVIGATION) != 0) return true;
        try {
            Object c = decor.getWindowInsetsController();
            if (c == null) return false;
            int visible = (Integer) Class.forName("android.view.WindowInsetsController").getMethod("getRequestedVisibleTypes").invoke(c);
            return (visible & WindowInsets.Type.navigationBars()) == 0;
        } catch (Throwable t) { return false; }
    }

    private static void exclusions(View v, StringBuilder out, int[] at) {
        if (v.getVisibility() != View.VISIBLE) return;
        List<Rect> rects = v.getSystemGestureExclusionRects();
        if (!rects.isEmpty()) {
            v.getLocationInWindow(at);
            for (Rect r : rects) out.append(at[0] + r.left).append(' ').append(at[1] + r.top).append(' ')
                    .append(at[0] + r.right).append(' ').append(at[1] + r.bottom).append('\n');
        }
        if (v instanceof ViewGroup) {
            ViewGroup g = (ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) { View c = g.getChildAt(i); if (c != null) exclusions(c, out, at); }
        }
    }

    private static void publish(String name, String text) {
        File part = new File(DIR + name + ".tmp");
        try (FileOutputStream out = new FileOutputStream(part)) {
            out.write(text.getBytes());
        } catch (java.io.IOException e) { return; } // no window
        part.renameTo(new File(DIR + name));
    }
}
