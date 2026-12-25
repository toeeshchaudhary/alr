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

    /** surface_alr.c */
    private static final boolean NATIVE = load();
    private static boolean load() {
        try {
            System.load("/data/alr-framework/libalr_surface.so");
            return true;
        } catch (Throwable t) {
            Log.w(TAG, "no native surface helper, video will not show: " + t);
            return false;
        }
    }
    private static native int setDefaults(Surface surface, int width, int height, int format);
    private static native int rowBytes(android.hardware.HardwareBuffer b);
    private static native ByteBuffer lock(android.hardware.HardwareBuffer b);
    private static native void unlock(android.hardware.HardwareBuffer b);
    private static native int rgbToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);
    private static native int yuvToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);

    private static final class Feed {
        final SurfaceView view;
        final ImageReader reader;
        volatile Rect area;
        volatile int bw, bh; // what the callbacks were told
        final Set<SurfaceHolder.Callback> told = java.util.Collections.newSetFromMap(new IdentityHashMap<>());
        volatile int frames;
        volatile long published; // uptime of the last composite
        android.os.Handler thread;
        final FrameFile files = new FrameFile(); // frame thread
        Image last;           // frame thread: the newest frame, kept to compose with a changed decor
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
        final int width;
        final int[] left, right; // non-transparent columns of each row: [left, right)
        final boolean punched;   // blend the decor over the surface; otherwise the surface wins its rectangle
        Decor(int[] px, int fw, int fh, Feed f, boolean own) {
            this.px = px;
            width = fw;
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

    /** Whether the window has a SurfaceView, whose frames are composed with a software-drawn decor. */
    static boolean present(View root) {
        if (active()) return true;
        List<SurfaceView> found = new ArrayList<>();
        collect(root, found);
        return !found.isEmpty();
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
            if (f == null) continue;
            Rect now = area(sv); // it scrolls, or its page moves
            if (!now.isEmpty() && !now.equals(f.area)) f.area = now;
            resize(f);
            notifyCallbacks(f);
        }
        Feed f = current;
        if (f != null && drawn != null) {
            int[] px = spare != null ? spare : new int[fw * fh];
            drawn.getPixels(px, 0, fw, 0, 0, fw, fh);
            Decor old = decor;
            if (old != null && old.width == fw && java.util.Arrays.equals(old.px, px)) {
                spare = px;
            } else {
                spare = null;
                decor = new Decor(px, fw, fh, f, found.contains(f.view));
                // A playing video brings the new decor along; a paused one does not.
                if (f.frames > 0 && f.thread != null) f.thread.postDelayed(() -> {
                    if (current == f && android.os.SystemClock.uptimeMillis() - f.published >= 40) publish(f, false);
                }, 50);
            }
        }
    }

    /** Main thread: the window of `root` is going away, and its surfaces with it. */
    static void forget(View root) {
        List<SurfaceView> gone = new ArrayList<>();
        collect(root, gone);
        for (SurfaceView sv : gone) drop(sv);
        DecorLoop.forgetShown(); // the last frame on screen was not a decor frame
    }

    private static void drop(SurfaceView sv) {
        Feed f = feeds.remove(sv);
        if (f == null) return;
        f.reader.setOnImageAvailableListener(null, null);
        f.thread.post(() -> {
            if (f.last != null) f.last.close();
            f.last = null;
            f.files.close();
            f.thread.getLooper().quitSafely();
        });
        for (SurfaceHolder.Callback cb : f.told) {
            try { cb.surfaceDestroyed(sv.getHolder()); }
            catch (Throwable t) { Log.w(TAG, "surfaceDestroyed failed: " + t); }
        }
        if (current != f) return;
        current = null; // the next surface takes over
        for (Feed other : feeds.values()) if (other != null) { current = other; break; }
        DecorLoop.forgetShown();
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

    private static Rect area(SurfaceView sv) {
        int[] loc = new int[2];
        sv.getLocationInWindow(loc);
        return new Rect(loc[0], loc[1], loc[0] + sv.getWidth(), loc[1] + sv.getHeight());
    }

    private static Feed hook(SurfaceView sv, int fw, int fh) throws Exception {
        Rect area = area(sv);
        // setFixedSize() picks the buffer size; otherwise the buffers match the view.
        int rw = field("mRequestedWidth").getInt(sv), rh = field("mRequestedHeight").getInt(sv);
        int bw = rw > 0 ? rw : sv.getWidth(), bh = rh > 0 ? rh : sv.getHeight();
        // PRIVATE takes whatever the producer makes; a reader for RGBA refuses a decoder's YUV.
        ImageReader reader = NATIVE
                ? ImageReader.newInstance(bw, bh, android.graphics.ImageFormat.PRIVATE, 4 + FrameFile.HELD,
                        android.hardware.HardwareBuffer.USAGE_CPU_READ_OFTEN)
                : ImageReader.newInstance(bw, bh, PixelFormat.RGBA_8888, 4);
        Surface surface = reader.getSurface();
        if (NATIVE) setDefaults(surface, 0, 0, PixelFormat.RGBA_8888);
        field("mSurface").set(sv, surface);
        ((Rect) field("mSurfaceFrame").get(sv)).set(0, 0, bw, bh);
        try { field("mSurfaceWidth").setInt(sv, bw); field("mSurfaceHeight").setInt(sv, bh); } catch (Throwable ignored) {}
        // A device composites the SurfaceView below its window; the window shows it through a hole
        // SurfaceView punches once drawing has finished.
        try { field("mDrawFinished").setBoolean(sv, true); } catch (Throwable ignored) {}
        keepSurface(sv);
        final Feed f = new Feed(sv, reader, area, bw, bh);
        android.os.HandlerThread t = new android.os.HandlerThread("alr-surface-frames");
        t.start();
        f.thread = new android.os.Handler(t.getLooper());
        reader.setOnImageAvailableListener(r -> publish(f, true), f.thread);
        Log.i(TAG, "surfaceview " + sv.getClass().getName() + " fed by ImageReader " + bw + "x" + bh + " at " + area);
        return f;
    }

    /** SurfaceView.updateSurface() runs on every layout and pre-draw. With a ViewRootImpl whose own
     *  Surface is invalid (ours never gets one from a compositor) it destroys and releases the
     *  SurfaceView's surface. It does nothing while the view has no frame, which only its pre-draw
     *  listener ever says it has. */
    private static void keepSurface(SurfaceView sv) throws Exception {
        sv.getViewTreeObserver().removeOnPreDrawListener(
                (android.view.ViewTreeObserver.OnPreDrawListener) field("mDrawListener").get(sv));
        field("mHaveFrame").setBoolean(sv, false);
        sv.addOnAttachStateChangeListener(new View.OnAttachStateChangeListener() {
            @Override public void onViewAttachedToWindow(View v) {}
            @Override public void onViewDetachedFromWindow(View v) {
                v.removeOnAttachStateChangeListener(this);
                drop(sv); // hooked again when it comes back
            }
        });
    }

    /** SurfaceHolder.setFixedSize(), or a view without a fixed size that was laid out again. */
    private static void resize(Feed f) {
        if (!NATIVE) return;
        try {
            int rw = field("mRequestedWidth").getInt(f.view), rh = field("mRequestedHeight").getInt(f.view);
            int w = rw > 0 ? rw : f.view.getWidth(), h = rh > 0 ? rh : f.view.getHeight();
            if (w <= 0 || h <= 0 || w == f.bw && h == f.bh) return;
            f.bw = w;
            f.bh = h;
            setDefaults(f.view.getHolder().getSurface(), w, h, PixelFormat.RGBA_8888);
            ((Rect) field("mSurfaceFrame").get(f.view)).set(0, 0, w, h);
            field("mSurfaceWidth").setInt(f.view, w);
            field("mSurfaceHeight").setInt(f.view, h);
            for (SurfaceHolder.Callback cb : f.told) cb.surfaceChanged(f.view.getHolder(), PixelFormat.RGBA_8888, w, h);
            Log.i(TAG, "surfaceview resized to " + w + "x" + h);
        } catch (Throwable t) { Log.w(TAG, "surfaceview resize: " + t); }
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

    private static ByteBuffer video; // direct, RGBA of the last frame that was in another format; frame thread only
    private static ByteBuffer out; // direct, frame-sized; frame thread only

    /** The next frame, once the GPU has finished it. Not acquireLatestImage(): that gives a finished frame
     *  back for one that has only been queued and waits for it, so frames went missing and came late. Frames
     *  are skipped only when this thread has fallen behind. */
    private static Image next(ImageReader reader) {
        Image img = reader.acquireNextImage();
        for (int i = 0; img != null && i < 3; i++) {
            long age = System.nanoTime() - img.getTimestamp();
            if (age < 60_000_000L || age > 1_000_000_000L) break; // an app may give its own time stamps
            Image newer = reader.acquireNextImage();
            if (newer == null) break;
            img.close();
            img = newer;
        }
        return img;
    }

    /** Frame thread: next buffer, or the last one again unless a `fresh` one is due, scaled into the
     *  SurfaceView rect, decor on top, publish. */
    private static void publish(Feed f, boolean fresh) {
        Image img = null;
        android.hardware.HardwareBuffer hw = null, locked = null;
        try {
            img = next(f.reader);
            if (img != null) {
                if (f.last != null) f.files.retire(f.last);
                f.last = img;
            } else {
                if (fresh) return; // an earlier call has shown it
                img = f.last;
            }
            if (img == null) return;
            f.published = android.os.SystemClock.uptimeMillis();
            ByteBuffer buf = null;
            // The frame may have just turned: go by the decor it is composed with.
            Decor d = decor;
            int fw = d == null ? MiniRuntime.frameW : d.width, fh = d == null ? MiniRuntime.frameH : d.right.length;
            Rect a = f.area;
            boolean punched = d == null || d.punched, whole = a.left <= 0 && a.top <= 0 && a.right >= fw && a.bottom >= fh;
            boolean plain = d == null || !punched;
            for (int y = 0; !plain && y < fh && d.left[y] >= d.right[y]; y++) plain = y == fh - 1;
            plain &= whole && a.width() == fw && a.height() == fh;
            boolean linked = false;
            int stride, iw, ih, size = fw * fh * 4;
            if (NATIVE) {
                hw = img.getHardwareBuffer();
                try (android.hardware.SyncFence fence = img.getFence()) { // a descriptor of its own
                    fence.awaitForever();
                }
                iw = hw.getWidth();
                ih = hw.getHeight();
                int format = hw.getFormat();
                boolean yuv = format == 0x23 || format == 0x36 || format == 0x32315659;
                if (yuv || format == 3 || format == 4 || format == 0x2b) {
                    Rect crop = img.getCropRect(); // decoders pad to whole blocks
                    if (yuv && crop.right > 0 && crop.bottom > 0) {
                        iw = Math.min(iw, crop.right);
                        ih = Math.min(ih, crop.bottom);
                    }
                    if (video == null || video.capacity() != iw * ih * 4) video = ByteBuffer.allocateDirect(iw * ih * 4);
                    int r = yuv ? yuvToRgba(hw, video, iw, ih) : rgbToRgba(hw, video, iw, ih);
                    if (r != 0) throw new IllegalStateException("cannot read a frame of format " + format + ": " + r);
                    buf = video;
                    stride = iw * 4;
                } else if (plain && iw == fw && ih == fh && f.files.show(hw, fw, fh)) {
                    linked = true; // the surface is the frame
                    stride = 0;
                } else {
                    buf = lock(hw);
                    if (buf == null) throw new IllegalStateException("cannot read a frame of format " + format);
                    locked = hw;
                    stride = rowBytes(hw);
                }
            } else {
                Image.Plane plane = img.getPlanes()[0];
                buf = plane.getBuffer();
                stride = plane.getRowStride();
                iw = img.getWidth();
                ih = img.getHeight();
            }
            if (!linked) {
                ByteBuffer frame;
                if (plain && iw == fw && ih == fh && stride == fw * 4) {
                    frame = buf; // the surface is the frame
                } else {
                    if (out == null || out.capacity() != size) out = ByteBuffer.allocateDirect(size).order(java.nio.ByteOrder.LITTLE_ENDIAN);
                    compose(buf, stride, iw, ih, a, d, punched, fw, fh);
                    frame = out;
                }
                frame.limit(size).position(0);
                try (FileOutputStream fo = new FileOutputStream(FRAME + ".stmp")) {
                    java.nio.channels.FileChannel ch = fo.getChannel();
                    while (frame.hasRemaining()) ch.write(frame);
                }
                android.system.Os.rename(FRAME + ".stmp", FRAME);
            }
            int n = ++f.frames;
            MiniRuntime.everRendered = true;
            if (n == 1 || n % 60 == 0)
                Log.i(TAG, "rendered frame " + fw + "x" + fh + " view=SurfaceView(" + iw + "x" + ih + ") frames=" + n
                        + (punched ? "" : " (decor has no hole)"));
        } catch (Throwable t) {
            if (f.frames == 0) Log.w(TAG, "surfaceview frame publication: " + t);
        } finally {
            if (locked != null) unlock(locked);
            if (hw != null) hw.close();
        }
    }
}
