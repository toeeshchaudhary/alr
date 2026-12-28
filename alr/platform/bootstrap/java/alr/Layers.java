package alr;

import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.media.ImageReader;
import android.os.Parcel;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceControl;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Screen layers an app makes itself: SurfaceControl, as video players do to have a video ready before there is a view
 * for it. On a device the app draws into the layer's Surface and hangs the layer below a SurfaceView's with
 * a Transaction, for SurfaceFlinger to show. Here the Surface feeds an ImageReader and SurfaceFeed draws the picture.
 *
 * The compositor's stand-in (MiniRuntime) only numbers layers. surface_alr.c puts the natives of Surface and
 * SurfaceControl that matter here in place of the framework's. A change counts at once instead of with
 * Transaction.apply(); drawing waits a moment, so that changes made together are seen together. Left out:
 * translucent layers, turned layers, layers drawn with setBuffer(), and those of native code (ASurfaceControl).
 */
final class Layers {
    private static final String TAG = "ALRMini";
    static final int HIDDEN = 1; // layer_state_t::eLayerHidden

    static final class Layer {
        final int id;
        int parent; // another layer, or a SurfaceView's; 0: not on screen
        int w, h, z;
        long since; // later ones cover earlier ones of the same z
        float x, y, sx = 1, sy = 1, alpha = 1;
        boolean hidden = true; // as SurfaceControl.Builder makes them
        Rect crop;
        SurfaceFeed.Queue queue;
        int unused; // references to its Surface when the app has none
        Layer(int id) { this.id = id; }
    }

    private static final Map<Integer, Layer> layers = new HashMap<>();
    private static final Map<Integer, SurfaceFeed.Feed> views = new HashMap<>(); // by the number of a SurfaceView's layer
    private static Method numberOf, write;
    private static long changes;
    private static boolean ready, sweeping;

    private static native boolean install(Class<?> layers, Class<?> surface, Class<?> control);
    private static native int references(Surface s);
    private static native boolean connected(Surface s);

    /** Before any app code runs. */
    static void start() {
        try {
            if (!SurfaceFeed.NATIVE) return;
            numberOf = SurfaceControl.class.getDeclaredMethod("nativeGetLayerId", long.class);
            write = SurfaceControl.class.getDeclaredMethod("nativeWriteToParcel", long.class, Parcel.class);
            numberOf.setAccessible(true);
            write.setAccessible(true);
            ready = install(Layers.class, Surface.class, SurfaceControl.class);
        } catch (Throwable t) { Log.w(TAG, "layers: " + t); }
    }

    /** What the compositor's stand-in tells about a new layer has to fit in its name. */
    static String name(String name, int id, int parent) { return name + "#" + id + "<" + parent; }

    /** Callers hold the lock. */
    private static Layer layer(long control) throws ReflectiveOperationException {
        int id = (Integer) numberOf.invoke(null, control);
        Layer l = layers.get(id);
        if (l != null) return l;
        l = new Layer(id);
        Parcel p = Parcel.obtain();
        try { // SurfaceControl::writeToParcel
            write.invoke(null, control, p);
            p.setDataPosition(0);
            p.readStrongBinder();
            p.readStrongBinder();
            p.readInt();
            String name = p.readString();
            p.readInt();
            l.w = p.readInt();
            l.h = p.readInt();
            l.parent = Integer.parseInt(name.substring(name.lastIndexOf('<') + 1));
        } catch (RuntimeException e) { Log.w(TAG, "layer " + id + ": " + e); }
        finally { p.recycle(); }
        layers.put(id, l);
        return l;
    }

    // From native code, on the app's threads. Nothing may be thrown.

    static Surface surface(long control) {
        try {
            synchronized (Layers.class) {
                Layer l = layer(control);
                if (l.queue == null) {
                    ImageReader reader = SurfaceFeed.reader(Math.max(1, l.w), Math.max(1, l.h));
                    l.queue = new SurfaceFeed.Queue(reader);
                    SurfaceFeed.setDefaults(l.queue.surface, 0, 0, PixelFormat.RGBA_8888);
                    l.unused = references(l.queue.surface);
                    l.queue.listen();
                    Log.i(TAG, "layer " + l.id + " has a surface, " + l.w + "x" + l.h);
                }
                sweepSoon();
                return l.queue.surface;
            }
        } catch (Throwable t) {
            Log.w(TAG, "layer surface: " + t);
            return null;
        }
    }

    static void reparent(long control, long parent) {
        try {
            synchronized (Layers.class) {
                Layer l = layer(control);
                int to = parent == 0 ? 0 : (Integer) numberOf.invoke(null, parent);
                if (l.parent == to) return;
                l.parent = to;
                l.since = ++changes;
                if (to == 0) sweepSoon();
            }
            SurfaceFeed.refreshSoon();
        } catch (Throwable t) { Log.w(TAG, "layer parent: " + t); }
    }

    /** `what` is numbered in surface_alr.c. */
    static void set(int what, long control, float a, float b, float c, float d) {
        try {
            synchronized (Layers.class) {
                Layer l = layer(control);
                switch (what) {
                    case 0: l.x = a; l.y = b; break;
                    case 1: l.sx = a; l.sy = b; break;
                    case 2: if (((int) b & HIDDEN) != 0) l.hidden = ((int) a & HIDDEN) != 0; break;
                    case 3: l.z = (int) a; l.since = ++changes; break;
                    case 4: l.alpha = a; break;
                    case 5: l.crop = c > a && d > b ? new Rect((int) a, (int) b, (int) c, (int) d) : null; break;
                    case 6:
                        if (l.w == (int) a && l.h == (int) b) return;
                        l.w = (int) a;
                        l.h = (int) b;
                        if (l.queue != null && l.w > 0 && l.h > 0) SurfaceFeed.setDefaults(l.queue.surface, l.w, l.h, PixelFormat.RGBA_8888);
                        break;
                    default: return;
                }
                if (l.parent == 0) return;
            }
            SurfaceFeed.refreshSoon();
        } catch (Throwable t) { Log.w(TAG, "layer state: " + t); }
    }

    static void geometry(long control, Rect from, Rect to) {
        try {
            synchronized (Layers.class) {
                Layer l = layer(control);
                boolean cut = from != null && !from.isEmpty();
                l.crop = cut ? new Rect(from) : null;
                if (to != null && !to.isEmpty()) {
                    int w = cut ? from.width() : l.w, h = cut ? from.height() : l.h;
                    l.sx = w > 0 ? (float) to.width() / w : 1;
                    l.sy = h > 0 ? (float) to.height() / h : 1;
                    l.x = to.left - (cut ? from.left * l.sx : 0);
                    l.y = to.top - (cut ? from.top * l.sy : 0);
                }
            }
            SurfaceFeed.refreshSoon();
        } catch (Throwable t) { Log.w(TAG, "layer geometry: " + t); }
    }

    // For SurfaceFeed.

    /** The layer of a SurfaceView, to hang others below. Null without the natives. */
    static SurfaceControl view(SurfaceFeed.Feed f) throws ReflectiveOperationException {
        if (!ready) return null;
        SurfaceControl c = new SurfaceControl.Builder().setName("SurfaceView").build();
        java.lang.reflect.Field at = SurfaceControl.class.getDeclaredField("mNativeObject");
        at.setAccessible(true);
        synchronized (Layers.class) { views.put(f.layer = (Integer) numberOf.invoke(null, at.getLong(c)), f); }
        return c;
    }

    static synchronized void gone(SurfaceFeed.Feed f) {
        views.remove(f.layer);
        layers.remove(f.layer);
        sweepSoon();
    }

    /** The view a queue's picture is shown in now, or null. */
    static synchronized SurfaceFeed.Feed shownIn(SurfaceFeed.Queue q) {
        for (Layer l : layers.values()) if (l.queue == q) return place(l, new float[4]);
        return null;
    }

    /** Where the layer is in its view: position and scale. Null when it is not on screen. */
    private static SurfaceFeed.Feed place(Layer l, float[] at) {
        at[0] = at[1] = 0;
        at[2] = at[3] = 1;
        for (int depth = 0; l != null && depth < 16; depth++) {
            if (l.hidden || l.alpha <= 0) return null;
            at[0] = l.x + at[0] * l.sx;
            at[1] = l.y + at[1] * l.sy;
            at[2] *= l.sx;
            at[3] *= l.sy;
            SurfaceFeed.Feed f = views.get(l.parent);
            if (f != null) return f;
            l = layers.get(l.parent);
        }
        return null;
    }

    private static boolean attached(Layer l) {
        for (int depth = 0; l != null && depth < 16; depth++) {
            if (views.containsKey(l.parent)) return true;
            l = layers.get(l.parent);
        }
        return false;
    }

    /** Whether a picture in a layer could be on screen. */
    static synchronized boolean any() {
        for (Layer l : layers.values()) if (l.queue != null && l.queue.last != null && place(l, new float[4]) != null) return true;
        return false;
    }

    /** The pictures of a view's layers, the lowest first. Frame thread. */
    static synchronized void collect(SurfaceFeed.Feed f, List<SurfaceFeed.Picture> out) {
        List<Layer> found = new ArrayList<>();
        float[] at = new float[4];
        for (Layer l : layers.values())
            if (l.queue != null && l.queue.last != null && place(l, at) == f) found.add(l);
        found.sort((a, b) -> a.z != b.z ? Integer.compare(a.z, b.z) : Long.compare(a.since, b.since));
        for (Layer l : found) {
            place(l, at);
            SurfaceFeed.Picture p = new SurfaceFeed.Picture(l.queue, f);
            p.x = at[0];
            p.y = at[1];
            p.sx = at[2];
            p.sy = at[3];
            p.w = l.w;
            p.h = l.h;
            p.crop = l.crop;
            out.add(p);
        }
    }

    /** Players come and go with every video, and each holds a few frames. */
    private static void sweepSoon() {
        if (sweeping) return;
        sweeping = true;
        SurfaceFeed.thread().postDelayed(Layers::sweep, 1500);
    }

    /** Frame thread: let go of what the app can neither draw into nor see any more. */
    private static synchronized void sweep() {
        sweeping = false;
        boolean idle = false;
        for (Layer l : layers.values()) {
            if (l.queue == null || attached(l)) continue;
            if (references(l.queue.surface) > l.unused || connected(l.queue.surface)) {
                idle = true;
                continue;
            }
            l.queue.close();
            l.queue = null;
            Log.i(TAG, "layer " + l.id + " let go");
        }
        if (idle) { // no call tells when a Surface is released
            sweeping = true;
            SurfaceFeed.thread().postDelayed(Layers::sweep, 5000);
        }
    }
}
