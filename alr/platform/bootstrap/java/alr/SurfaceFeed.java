package alr;

import android.graphics.Bitmap;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.media.Image;
import android.media.ImageReader;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import java.io.FileOutputStream;
import java.lang.reflect.Field;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * SurfaceView composition without SurfaceFlinger.
 *
 * Every visible SurfaceView in the on-screen decor gets an ImageReader-backed Surface (a real
 * BufferQueue, so GLES/Vulkan/Canvas producers all work) and its registered SurfaceHolder.Callbacks
 * see surfaceCreated/surfaceChanged as on a device. Each produced buffer is scaled into the
 * SurfaceView's rectangle and the latest Java decor (dialogs, overlays, SDK UI) is blended on top,
 * through the hole the SurfaceView punches in its window. The result is the published frame.
 */
final class SurfaceFeed {
    private static final String TAG = "ALRMini";
    private static final String FRAME = "/dev/alr-frames/frame.rgba";

    private static final class Feed {
        final SurfaceView view;
        final ImageReader reader;
        final Rect area;
        final int bw, bh;
        final Set<SurfaceHolder.Callback> told = java.util.Collections.newSetFromMap(new IdentityHashMap<>());
        volatile int frames;
        Feed(SurfaceView view, ImageReader reader, Rect area, int bw, int bh) {
            this.view = view; this.reader = reader; this.area = area; this.bw = bw; this.bh = bh;
        }
    }

    private static final Map<SurfaceView, Feed> feeds = new IdentityHashMap<>();
    private static volatile Feed current;
    private static volatile int[] decor;          // ARGB, frame-sized; last Java decor draw
    private static volatile boolean decorPunched; // the decor really is transparent over the surface

    /** True once a SurfaceView produced a frame: the surface publisher owns frame.rgba from then on. */
    static boolean active() {
        Feed f = current;
        return f != null && f.frames > 0;
    }

    /** Main thread, after each decor draw: hook new SurfaceViews, notify late callbacks, keep the decor. */
    static void update(View root, Bitmap drawn, int fw, int fh) {
        List<SurfaceView> found = new ArrayList<>();
        collect(root, found);
        for (SurfaceView sv : found) {
            Feed f = feeds.get(sv);
            if (f == null) {
                if (sv.getWidth() <= 0 || sv.getHeight() <= 0 || !visible(sv)) continue;
                try {
                    f = hook(sv, fw, fh);
                } catch (Throwable t) {
                    Log.w(TAG, "surfaceview hook failed: " + t);
                    feeds.put(sv, null);
                    continue;
                }
                feeds.put(sv, f);
                if (current == null) current = f;
            }
            if (f != null) notifyCallbacks(f);
        }
        Feed f = current;
        if (f != null && drawn != null) {
            int[] px = new int[fw * fh];
            drawn.getPixels(px, 0, fw, 0, 0, fw, fh);
            Rect a = f.area;
            int cx = Math.min(fw - 1, Math.max(0, a.centerX())), cy = Math.min(fh - 1, Math.max(0, a.centerY()));
            decorPunched = (px[cy * fw + cx] >>> 24) < 255;
            decor = px;
        }
    }

    /** View.isShown() needs a ViewRootImpl parent, which this decor does not have. */
    private static boolean visible(View v) {
        for (Object p = v; p instanceof View; p = ((View) p).getParent())
            if (((View) p).getVisibility() != View.VISIBLE) return false;
        return true;
    }

    private static void collect(View v, List<SurfaceView> out) {
        if (v instanceof SurfaceView) out.add((SurfaceView) v);
        if (v instanceof ViewGroup) {
            ViewGroup g = (ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) collect(g.getChildAt(i), out);
        }
    }

    private static Field field(String name) throws NoSuchFieldException {
        Field f = SurfaceView.class.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static Feed hook(SurfaceView sv, int fw, int fh) throws Exception {
        int[] loc = new int[2];
        sv.getLocationInWindow(loc);
        Rect area = new Rect(loc[0], loc[1], loc[0] + sv.getWidth(), loc[1] + sv.getHeight());
        // setFixedSize() picks the buffer size; otherwise the buffers match the view.
        int rw = field("mRequestedWidth").getInt(sv), rh = field("mRequestedHeight").getInt(sv);
        int bw = rw > 0 ? rw : sv.getWidth(), bh = rh > 0 ? rh : sv.getHeight();
        ImageReader reader = ImageReader.newInstance(bw, bh, PixelFormat.RGBA_8888, 3);
        Surface surface = reader.getSurface();
        field("mSurface").set(sv, surface);
        ((Rect) field("mSurfaceFrame").get(sv)).set(0, 0, bw, bh);
        try { field("mSurfaceWidth").setInt(sv, bw); field("mSurfaceHeight").setInt(sv, bh); } catch (Throwable ignored) {}
        // A device composites the SurfaceView below its window; the window shows it through a hole
        // SurfaceView punches once drawing has finished.
        try { field("mDrawFinished").setBoolean(sv, true); } catch (Throwable ignored) {}
        hideViewRoot(sv);
        final Feed f = new Feed(sv, reader, area, bw, bh);
        android.os.HandlerThread t = new android.os.HandlerThread("alr-surface-frames");
        t.start();
        reader.setOnImageAvailableListener(r -> publish(f, fw, fh), new android.os.Handler(t.getLooper()));
        Log.i(TAG, "surfaceview " + sv.getClass().getName() + " fed by ImageReader " + bw + "x" + bh + " at " + area);
        return f;
    }

    /** SurfaceView.updateSurface() runs on every layout and pre-draw. With a ViewRootImpl whose own
     *  Surface is invalid (ours never gets one from a compositor) it destroys and releases the
     *  SurfaceView's surface. Give the view a private AttachInfo copy without a ViewRootImpl: it
     *  stays attached, and updateSurface() returns at its first check. */
    private static void hideViewRoot(SurfaceView sv) {
        try {
            Field fai = View.class.getDeclaredField("mAttachInfo");
            fai.setAccessible(true);
            Object ai = fai.get(sv);
            if (ai == null) return;
            Class<?> c = ai.getClass();
            Class<?> unsafeC = Class.forName("sun.misc.Unsafe");
            Field uf = unsafeC.getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            Object unsafe = uf.get(null);
            Object copy = unsafeC.getMethod("allocateInstance", Class.class).invoke(unsafe, c);
            for (Field x : c.getDeclaredFields()) {
                if (java.lang.reflect.Modifier.isStatic(x.getModifiers())) continue;
                x.setAccessible(true);
                x.set(copy, x.getName().equals("mViewRootImpl") ? null : x.get(ai));
            }
            fai.set(sv, copy);
            Log.i(TAG, "surfaceview " + sv.getClass().getName() + " detached from ViewRootImpl updates");
        } catch (Throwable t) {
            Log.e(TAG, "surfaceview: cannot hide ViewRootImpl", t);
        }
    }

    @SuppressWarnings("unchecked")
    private static void notifyCallbacks(Feed f) {
        List<SurfaceHolder.Callback> cbs;
        try {
            Object list = field("mCallbacks").get(f.view);
            synchronized (list) { cbs = new ArrayList<>((List<SurfaceHolder.Callback>) list); }
        } catch (Throwable t) { return; }
        SurfaceHolder holder = f.view.getHolder();
        for (SurfaceHolder.Callback cb : cbs) {
            if (!f.told.add(cb)) continue;
            try {
                cb.surfaceCreated(holder);
                cb.surfaceChanged(holder, PixelFormat.RGBA_8888, f.bw, f.bh);
                if (cb instanceof SurfaceHolder.Callback2) ((SurfaceHolder.Callback2) cb).surfaceRedrawNeeded(holder);
                Log.i(TAG, "surfaceview callback " + cb.getClass().getName() + " created " + f.bw + "x" + f.bh);
            } catch (Throwable t) {
                Log.w(TAG, "surfaceview callback " + cb.getClass().getName() + " failed: " + t);
            }
        }
    }

    private static byte[] out;

    /** Frame thread: newest buffer, scaled into the SurfaceView rect, decor on top, publish. */
    private static void publish(Feed f, int fw, int fh) {
        Image img = null;
        try {
            img = f.reader.acquireLatestImage();
            if (img == null) return;
            Image.Plane plane = img.getPlanes()[0];
            ByteBuffer buf = plane.getBuffer();
            int stride = plane.getRowStride(), ps = plane.getPixelStride();
            int iw = img.getWidth(), ih = img.getHeight();
            if (out == null) out = new byte[fw * fh * 4];
            byte[] o = out;
            int[] d = decor;
            boolean punched = decorPunched;
            Rect a = f.area;
            int aw = Math.max(1, a.width()), ah = Math.max(1, a.height());
            int[] colSrc = new int[fw];
            for (int x = 0; x < fw; x++) colSrc[x] = Math.min(iw - 1, Math.max(0, (x - a.left) * iw / aw)) * ps;
            for (int y = 0; y < fh; y++) {
                boolean rowIn = y >= a.top && y < a.bottom;
                int srcRow = rowIn ? Math.min(ih - 1, (y - a.top) * ih / ah) * stride : 0;
                for (int x = 0, p = y * fw * 4; x < fw; x++, p += 4) {
                    boolean in = rowIn && x >= a.left && x < a.right;
                    int dc = d == null ? 0xff000000 : d[y * fw + x];
                    int da = dc >>> 24;
                    if (in && !punched) da = 0; // no hole in the decor: the surface wins its rectangle
                    int r, g, b;
                    if (in) {
                        int i = srcRow + colSrc[x];
                        r = buf.get(i) & 0xff; g = buf.get(i + 1) & 0xff; b = buf.get(i + 2) & 0xff;
                    } else { r = g = b = 0; }
                    if (da == 255 || (!in && d != null)) {
                        r = (dc >> 16) & 0xff; g = (dc >> 8) & 0xff; b = dc & 0xff;
                    } else if (da > 0) {
                        int ia = 255 - da;
                        r = (((dc >> 16) & 0xff) * da + r * ia) / 255;
                        g = (((dc >> 8) & 0xff) * da + g * ia) / 255;
                        b = ((dc & 0xff) * da + b * ia) / 255;
                    }
                    o[p] = (byte) r; o[p + 1] = (byte) g; o[p + 2] = (byte) b; o[p + 3] = (byte) 0xff;
                }
            }
            try (FileOutputStream fo = new FileOutputStream(FRAME + ".stmp")) { fo.write(o); }
            android.system.Os.rename(FRAME + ".stmp", FRAME);
            int n = ++f.frames;
            MiniRuntime.everRendered = true;
            if (n == 1 || n % 60 == 0)
                Log.i(TAG, "rendered frame " + fw + "x" + fh + " view=SurfaceView(" + iw + "x" + ih + ") frames=" + n
                        + (punched ? "" : " (decor has no hole)"));
        } catch (Throwable t) {
            if (f.frames == 0) Log.w(TAG, "surfaceview frame publication: " + t);
        } finally {
            if (img != null) try { img.close(); } catch (Throwable ignored) {}
        }
    }
}
