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
        boolean holeSeen; // main thread: its window has been transparent over it at least once
        Feed(SurfaceView view, ImageReader reader, Rect area, int bw, int bh) {
            this.view = view; this.reader = reader; this.area = area; this.bw = bw; this.bh = bh;
        }
    }

    private static final Map<SurfaceView, Feed> feeds = new IdentityHashMap<>();
    private static volatile Feed current;
    private static volatile Decor decor; // last Java decor draw
    private static int[] spare;          // main thread: pixels to read the next decor draw into

    /** An immutable copy of the decor, with the extent of what it draws in each row: usually nothing,
     *  so that composing a frame touches few pixels. */
    private static final class Decor {
        final int[] px;          // ARGB, frame-sized
        final int[] left, right; // non-transparent columns of each row: [left, right)
        final boolean punched;   // blend the decor over the surface; otherwise the surface wins its rectangle
        Decor(int[] px, int fw, int fh, Feed f, boolean own) {
            this.px = px;
            left = new int[fh];
            right = new int[fh];
            int cx = Math.min(fw - 1, Math.max(0, f.area.centerX())), cy = Math.min(fh - 1, Math.max(0, f.area.centerY()));
            // Opaque pixels over the surface are a missing hole only in the surface's own window, and
            // only until that window has shown one. Otherwise they are content on top of it: another
            // activity, or an opaque view such as a web page.
            if (own && (px[cy * fw + cx] >>> 24) < 255) f.holeSeen = true;
            punched = !own || f.holeSeen;
            for (int y = 0; y < fh; y++) {
                int from = y * fw, l = 0, r = fw;
                while (l < r && px[from + l] >>> 24 == 0) l++;
                while (r > l && px[from + r - 1] >>> 24 == 0) r--;
                left[y] = l;
                right[y] = r;
            }
        }
    }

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
            int[] px = spare != null ? spare : new int[fw * fh];
            drawn.getPixels(px, 0, fw, 0, 0, fw, fh);
            Decor old = decor;
            if (old != null && java.util.Arrays.equals(old.px, px)) {
                spare = px;
            } else {
                spare = null;
                decor = new Decor(px, fw, fh, f, found.contains(f.view));
            }
        }
    }

    /** Main thread: the window of `root` is going away, and its surfaces with it. */
    static void forget(View root) {
        List<SurfaceView> gone = new ArrayList<>();
        collect(root, gone);
        for (SurfaceView sv : gone) {
            Feed f = feeds.remove(sv);
            if (f == null) continue;
            if (current == f) current = null; // the next window with a surface takes over
            f.reader.setOnImageAvailableListener(null, null);
            for (SurfaceHolder.Callback cb : f.told) {
                try { cb.surfaceDestroyed(sv.getHolder()); }
                catch (Throwable t) { Log.w(TAG, "surfaceDestroyed failed: " + t); }
            }
        }
        if (current == null)
            for (Feed f : feeds.values()) if (f != null) { current = f; break; }
        MiniRuntime.publishedDecor = null; // the last frame on screen was not a decor frame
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

    /** ABGR (RGBA bytes) of an ARGB decor pixel over an ABGR surface pixel. */
    private static int over(int dc, int under) {
        int da = dc >>> 24, ia = 255 - da;
        if (da == 255) return 0xff000000 | (dc & 0xff00) | (dc >> 16 & 0xff) | (dc & 0xff) << 16;
        int r = ((dc >> 16 & 0xff) * da + (under & 0xff) * ia) / 255;
        int g = ((dc >> 8 & 0xff) * da + (under >> 8 & 0xff) * ia) / 255;
        int b = ((dc & 0xff) * da + (under >> 16 & 0xff) * ia) / 255;
        return 0xff000000 | b << 16 | g << 8 | r;
    }

    /** Fill `out`: surface (scaled when its size differs from the view's), black around it, decor on top. */
    private static void compose(ByteBuffer buf, int stride, int iw, int ih, Rect a, Decor d, boolean punched, int fw, int fh) {
        java.nio.IntBuffer to = out.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
        java.nio.IntBuffer from = buf.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
        int aw = Math.max(1, a.width()), ah = Math.max(1, a.height()), pitch = stride / 4;
        int x0 = Math.max(0, a.left), x1 = Math.min(fw, a.right);
        int[] row = new int[fw], src = new int[pitch];
        int[] col = new int[fw];
        for (int x = x0; x < x1; x++) col[x] = Math.min(iw - 1, (int) ((long) (x - a.left) * iw / aw));
        int have = -1;
        for (int y = 0; y < fh; y++) {
            boolean in = y >= a.top && y < a.bottom && x0 < x1;
            java.util.Arrays.fill(row, 0xff000000);
            if (in) {
                int sy = Math.min(ih - 1, (int) ((long) (y - a.top) * ih / ah));
                if (sy != have) {
                    from.position(sy * pitch);
                    from.get(src, 0, Math.min(iw, from.remaining()));
                    have = sy;
                }
                if (iw == aw) System.arraycopy(src, x0 - a.left, row, x0, x1 - x0);
                else for (int x = x0; x < x1; x++) row[x] = src[col[x]];
            }
            if (d != null) {
                for (int x = d.left[y], p = y * fw + x; x < d.right[y]; x++, p++) {
                    // Without a hole in the decor the surface wins its rectangle.
                    if (!punched && in && x >= x0 && x < x1) continue;
                    int dc = d.px[p];
                    if (dc >>> 24 != 0) row[x] = over(dc, row[x]);
                }
            }
            to.put(row);
        }
    }

    private static ByteBuffer out; // direct, frame-sized; frame thread only

    /** Frame thread: newest buffer, scaled into the SurfaceView rect, decor on top, publish. */
    private static void publish(Feed f, int fw, int fh) {
        Image img = null;
        try {
            img = f.reader.acquireLatestImage();
            if (img == null) return;
            Image.Plane plane = img.getPlanes()[0];
            ByteBuffer buf = plane.getBuffer();
            int stride = plane.getRowStride(), iw = img.getWidth(), ih = img.getHeight(), size = fw * fh * 4;
            Decor d = decor;
            Rect a = f.area;
            boolean punched = d == null || d.punched, whole = a.left <= 0 && a.top <= 0 && a.right >= fw && a.bottom >= fh;
            boolean plain = d == null || !punched;
            for (int y = 0; !plain && y < fh && d.left[y] >= d.right[y]; y++) plain = y == fh - 1;
            ByteBuffer frame;
            if (plain && whole && iw == fw && ih == fh && a.width() == fw && a.height() == fh && stride == fw * 4) {
                frame = buf; // the surface is the frame
            } else {
                if (out == null) out = ByteBuffer.allocateDirect(size).order(java.nio.ByteOrder.LITTLE_ENDIAN);
                compose(buf, stride, iw, ih, a, d, punched, fw, fh);
                frame = out;
            }
            frame.limit(size).position(0);
            try (FileOutputStream fo = new FileOutputStream(FRAME + ".stmp")) {
                java.nio.channels.FileChannel ch = fo.getChannel();
                while (frame.hasRemaining()) ch.write(frame);
            }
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
