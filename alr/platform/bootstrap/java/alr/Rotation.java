package alr;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Rect;
import android.os.IBinder;
import android.util.Log;
import android.view.View;
import java.io.File;
import java.io.FileOutputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;

/** Turns the frame when an activity asks for the other orientation, as a phone with auto-rotate does:
 *  full-screen video, games. The window follows frame.size. ALR_AUTO_ROTATE=0 keeps the frame as it is. */
final class Rotation {
    private static final String TAG = "ALRMini";
    private static final boolean ON = !"0".equals(System.getenv("ALR_AUTO_ROTATE"));
    /** How the frame was asked for: what an activity without a preference gets. */
    private static final boolean NATURAL_LANDSCAPE = MiniRuntime.frameW > MiniRuntime.frameH;
    private static Configuration config; // the one in force
    private static int seq = 1;
    private static Activity front;
    private static final java.util.Map<IBinder, Integer> asked = new java.util.WeakHashMap<>();

    /** Whether the frame is on its side. */
    static boolean turned() { return MiniRuntime.frameW > MiniRuntime.frameH != NATURAL_LANDSCAPE; }

    /** The frame-dependent fields of a configuration. */
    static void describeFrame(Configuration c, int density) {
        int w = MiniRuntime.frameW, h = MiniRuntime.frameH;
        c.densityDpi = density;
        c.screenWidthDp = w * 160 / density;
        c.screenHeightDp = h * 160 / density;
        c.smallestScreenWidthDp = Math.min(w, h) * 160 / density;
        c.orientation = w > h ? Configuration.ORIENTATION_LANDSCAPE : Configuration.ORIENTATION_PORTRAIT;
        try { // what WindowMetrics are made of
            Object wc = Configuration.class.getField("windowConfiguration").get(c);
            Rect all = new Rect(0, 0, w, h);
            for (String set : new String[] {"setBounds", "setAppBounds", "setMaxBounds"})
                wc.getClass().getMethod(set, Rect.class).invoke(wc, all);
            wc.getClass().getMethod("setDisplayRotation", int.class).invoke(wc, turned() ? 1 : 0);
        } catch (ReflectiveOperationException e) { Log.w(TAG, "window configuration: " + e); }
    }

    static void inForce(Configuration c) { config = c; }

    private static boolean wantsLandscape(int orientation) {
        switch (orientation) {
            case ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE:
            case ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE:
            case ActivityInfo.SCREEN_ORIENTATION_REVERSE_LANDSCAPE:
            case ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE:
                return true;
            case ActivityInfo.SCREEN_ORIENTATION_PORTRAIT:
            case ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT:
            case ActivityInfo.SCREEN_ORIENTATION_REVERSE_PORTRAIT:
            case ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT:
                return false;
            case ActivityInfo.SCREEN_ORIENTATION_LOCKED:
            case ActivityInfo.SCREEN_ORIENTATION_BEHIND:
                return MiniRuntime.frameW > MiniRuntime.frameH;
            default:
                return NATURAL_LANDSCAPE;
        }
    }

    /** Before anything is shown: start the way the manifest says, unless a frame size was asked for. */
    static void launch(ActivityInfo activity) {
        if (ON && activity != null && System.getenv("ALR_FRAME_CHOSEN") == null
                && wantsLandscape(activity.screenOrientation) != MiniRuntime.frameW > MiniRuntime.frameH) swap();
    }

    /** Activity.setRequestedOrientation(). Runs inside the caller's binder call: the turn comes later. */
    static void request(IBinder token, int orientation) {
        Log.i(TAG, "orientation " + orientation + " requested");
        synchronized (asked) { asked.put(token, orientation); }
        MiniRuntime.mainHandler().post(() -> { if (token == BackStack.top()) turn(token, wantsLandscape(orientation)); });
    }

    /** Activity.getRequestedOrientation(), null for one that never asked: its manifest decides. */
    static Integer requested(IBinder token) {
        synchronized (asked) { return asked.get(token); }
    }

    /** Main thread, before each draw: another activity may have come to the front. */
    static void follow(Activity a) {
        if (a == front) return;
        boolean first = front == null;
        front = a;
        try {
            IBinder token = (IBinder) Activity.class.getMethod("getActivityToken").invoke(a);
            Integer want = requested(token);
            if (want == null && (first || System.getenv("ALR_FRAME_CHOSEN") != null)) return;
            turn(token, wantsLandscape(want != null ? want : a.getRequestedOrientation()));
        } catch (ReflectiveOperationException e) { Log.w(TAG, "activity orientation: " + e); }
    }

    private static void swap() {
        int w = MiniRuntime.frameW;
        MiniRuntime.frameW = MiniRuntime.frameH;
        MiniRuntime.frameH = w;
        Log.i(TAG, "frame turned to " + MiniRuntime.frameW + "x" + MiniRuntime.frameH);
        File tmp = new File("/dev/alr-frames/frame.size.tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write((MiniRuntime.frameW + "x" + MiniRuntime.frameH + "\n").getBytes(StandardCharsets.US_ASCII));
        } catch (java.io.IOException e) {
            Log.w(TAG, "frame size not published: " + e);
            return;
        }
        tmp.renameTo(new File("/dev/alr-frames/frame.size"));
    }

    private static void turn(IBinder token, boolean landscape) {
        if (!ON || config == null || landscape == MiniRuntime.frameW > MiniRuntime.frameH) return;
        swap();
        try {
            Configuration c = new Configuration(config);
            describeFrame(c, c.densityDpi);
            Configuration.class.getField("seq").setInt(c, ++seq);
            config = c;
            Class<?> dmg = Class.forName("android.hardware.display.DisplayManagerGlobal");
            call(dmg.getMethod("getInstance").invoke(null), "handleDisplayEvent", 0, 2 /* changed */, false);

            Object thread = Class.forName("android.app.ActivityThread").getMethod("currentActivityThread").invoke(null);
            call(thread, "handleConfigurationChanged", c, 0);
            Field f = thread.getClass().getDeclaredField("mActivities");
            f.setAccessible(true);
            Object record = ((java.util.Map<?, ?>) f.get(thread)).get(token);
            if (record == null) return;
            f = record.getClass().getDeclaredField("activity");
            f.setAccessible(true);
            Activity activity = (Activity) f.get(record);
            // Reported even to an activity that would rather be recreated: it is laid out again below.
            call(thread, "handleActivityConfigurationChanged", record, c, -1, MiniRuntime.makeActivityWindowInfo());
            View decor = activity == null ? null : activity.getWindow().peekDecorView();
            if (decor == null) return;
            if (decor instanceof android.view.ViewGroup) { // the decor itself is not attached, so tell its children
                android.view.ViewGroup g = (android.view.ViewGroup) decor;
                for (int i = 0; i < g.getChildCount(); i++) {
                    g.getChildAt(i).dispatchConfigurationChanged(c);
                    Object root = View.class.getMethod("getViewRootImpl").invoke(g.getChildAt(i));
                    if (root != null) SubWindows.setFrames(root, MiniRuntime.frameW, MiniRuntime.frameH);
                }
            }
            decor.requestLayout();
        } catch (Throwable t) { Log.e(TAG, "turning the frame failed", t); }
    }

    private static void call(Object on, String name, Object... args) throws Exception {
        for (Class<?> c = on.getClass(); c != null; c = c.getSuperclass())
            for (Method m : c.getDeclaredMethods()) {
                if (!m.getName().equals(name) || m.getParameterCount() != args.length) continue;
                m.setAccessible(true);
                m.invoke(on, args);
                return;
            }
        throw new NoSuchMethodException(name);
    }
}
