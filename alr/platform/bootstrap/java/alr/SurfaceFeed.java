package alr;

import android.graphics.Bitmap;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.media.Image;
import android.media.ImageReader;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceControl;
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
 * through the hole the SurfaceView punches in its window. The result is the published frame. Layers an app
 * hangs below a SurfaceView (Layers) are more pictures in the same rectangle.
 */
final class SurfaceFeed {
    private static final String TAG = "ALRMini";
    private static final String FRAME = "/dev/alr-frames/frame.rgba";

    /** surface_alr.c */
    static final boolean NATIVE = load();
    private static boolean load() {
        try {
            System.load("/data/alr-framework/libalr_surface.so");
            return true;
        } catch (Throwable t) {
            Log.w(TAG, "no native surface helper, video will not show: " + t);
            return false;
        }
    }
    static native int setDefaults(Surface surface, int width, int height, int format);
    private static native int rowBytes(android.hardware.HardwareBuffer b);
    private static native ByteBuffer lock(android.hardware.HardwareBuffer b);
    private static native void unlock(android.hardware.HardwareBuffer b);
    private static native int rgbToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);
    private static native int yuvToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);

    /** What an app draws into, and its newest picture. */
    static final class Queue {
        final ImageReader reader;
        final Surface surface;
        final FrameFile files = new FrameFile(); // frame thread, like the rest
        Image last;         // the newest frame, kept to compose with a changed decor
        boolean finished;   // the GPU is done with it
        ByteBuffer rgba;    // it, when it came in another format
        boolean converted;
        volatile Feed view; // the SurfaceView it is the surface of; a layer's can change
        Queue(ImageReader reader) { this.reader = reader; surface = reader.getSurface(); }

        void listen() { reader.setOnImageAvailableListener(r -> arrived(this), thread()); }

        void close() {
            reader.setOnImageAvailableListener(null, null);
            if (last != null) last.close();
            last = null;
            rgba = null;
            files.close();
            reader.close();
        }
    }

    static final class Feed {
        final SurfaceView view;
        final Queue queue;
        volatile Rect area;
        volatile boolean on = true; // in the window on screen, and not hidden
        volatile int bw, bh; // what the callbacks were told
        int layer; // its number in Layers
        final Set<SurfaceHolder.Callback> told = java.util.Collections.newSetFromMap(new IdentityHashMap<>());
        volatile int frames;
        boolean holeSeen; // main thread: its window has been transparent over it at least once
        Feed(SurfaceView view, Queue queue, Rect area, int bw, int bh) {
            this.view = view; this.queue = queue; this.area = area; this.bw = bw; this.bh = bh;
        }
    }

    /** A queue's newest frame and where it goes. */
    static final class Picture {
        final Queue queue;
        final Feed feed;
        float x, y, sx = 1, sy = 1; // in the view
        int w, h;                   // its size there before scaling; 0: that of the frame
        Rect crop;                  // the part to show, in the same measure
        Rect to, clip;              // on screen: where all of it would be, and what shows of it
        ByteBuffer pixels;
        int stride, iw, ih;
        android.hardware.HardwareBuffer locked;
        Picture(Queue queue, Feed feed) { this.queue = queue; this.feed = feed; }

        /** False when nothing of it is on screen. */
        boolean place(int fw, int fh) {
            Rect a = feed.area;
            if (queue == feed.queue) to = a;
            else {
                float pw = (w > 0 && h > 0 ? w : iw) * sx, ph = (w > 0 && h > 0 ? h : ih) * sy;
                int l = a.left + Math.round(x), t = a.top + Math.round(y);
                to = new Rect(l, t, l + Math.round(pw), t + Math.round(ph));
            }
            clip = new Rect(a);
            if (!clip.intersect(0, 0, fw, fh) || !clip.intersect(to)) return false;
            return crop == null || clip.intersect(to.left + Math.round(crop.left * sx), to.top + Math.round(crop.top * sy),
                    to.left + Math.round(crop.right * sx), to.top + Math.round(crop.bottom * sy));
        }
    }

    private static final Map<SurfaceView, Feed> feeds = new IdentityHashMap<>();
    private static volatile Feed current;
    private static volatile Feed[] all = {}; // the same feeds for the frame thread, the lowest first
    private static volatile long published;  // uptime of the last composite
    private static android.os.Handler frames;
    private static volatile Decor decor; // last Java decor draw
    private static int[] spare;          // main thread: pixels to read the next decor draw into

    /** An immutable copy of the decor, with the extent of what it draws in each row: usually nothing,
     *  so that composing a frame touches few pixels. */
    private static final class Decor {
        final int[] px;          // ARGB, frame-sized
        final int width;
        final int[] left, right; // non-transparent columns of each row: [left, right)
        final List<Feed> solid = new ArrayList<>(2); // the decor is not blended over these: the surface wins its rectangle
        Decor(int[] px, int fw, int fh, Feed[] feeds) {
            this.px = px;
            width = fw;
            left = new int[fh];
            right = new int[fh];
            // Opaque pixels over the surface are a missing hole only in the surface's own window, and
            // only until that window has shown one. Otherwise they are content on top of it: another
            // activity, or an opaque view such as a web page.
            for (Feed f : feeds) {
                if (!f.on || f.holeSeen) continue;
                int cx = Math.min(fw - 1, Math.max(0, f.area.centerX())), cy = Math.min(fh - 1, Math.max(0, f.area.centerY()));
                if ((px[cy * fw + cx] >>> 24) < 255) f.holeSeen = true;
                else solid.add(f);
            }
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
        for (Feed f : all) if (f.frames > 0) return true;
        return false;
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
                sv.invalidate(); // this draw was still without its hole
            }
            if (f == null) continue;
            Rect now = area(sv); // it scrolls, or its page moves
            if (!now.isEmpty() && !now.equals(f.area)) f.area = now;
            resize(f);
            notifyCallbacks(f);
        }
        boolean moved = order(found);
        if (current != null && drawn != null) {
            int[] px = spare != null ? spare : new int[fw * fh];
            drawn.getPixels(px, 0, fw, 0, 0, fw, fh);
            Decor old = decor;
            if (old != null && old.width == fw && java.util.Arrays.equals(old.px, px)) {
                spare = px;
                if (moved && active()) refreshSoon();
            } else {
                spare = null;
                decor = new Decor(px, fw, fh, all);
                // A playing video brings the new decor along; a paused one does not.
                if (active()) thread().postDelayed(() -> {
                    if (android.os.SystemClock.uptimeMillis() - published >= 40) show(null);
                }, 50);
            }
        }
    }

    /** Main thread: which feeds the window shows, in which order. True when that has changed. */
    private static boolean order(List<SurfaceView> found) {
        List<Feed> now = new ArrayList<>();
        boolean changed = false;
        for (Map.Entry<SurfaceView, Feed> e : feeds.entrySet()) {
            Feed f = e.getValue();
            if (f == null || found.contains(e.getKey())) continue;
            changed |= f.on;
            f.on = false; // another activity's
            now.add(f);
        }
        for (SurfaceView sv : found) {
            Feed f = feeds.get(sv);
            if (f == null) continue;
            boolean on = visible(sv);
            changed |= f.on != on;
            f.on = on;
            now.add(f);
        }
        all = now.toArray(new Feed[0]);
        return changed;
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
        List<Feed> left = new ArrayList<>(java.util.Arrays.asList(all));
        left.remove(f);
        all = left.toArray(new Feed[0]);
        Layers.gone(f);
        thread().post(f.queue::close);
        for (SurfaceHolder.Callback cb : f.told) {
            try { cb.surfaceDestroyed(sv.getHolder()); }
            catch (Throwable t) { Log.w(TAG, "surfaceDestroyed failed: " + t); }
        }
        if (current == f) { // the next surface takes over
            current = null;
            for (Feed other : feeds.values()) if (other != null) { current = other; break; }
        }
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
        Queue queue = new Queue(reader(bw, bh));
        Surface surface = queue.surface;
        if (NATIVE) setDefaults(surface, 0, 0, PixelFormat.RGBA_8888);
        field("mSurface").set(sv, surface);
        ((Rect) field("mSurfaceFrame").get(sv)).set(0, 0, bw, bh);
        try { field("mSurfaceWidth").setInt(sv, bw); field("mSurfaceHeight").setInt(sv, bh); } catch (Throwable ignored) {}
        // A device composites the SurfaceView below its window; the window shows it through a hole
        // SurfaceView punches once drawing has finished.
        try { field("mDrawFinished").setBoolean(sv, true); } catch (Throwable ignored) {}
        keepSurface(sv);
        Feed f = new Feed(sv, queue, area, bw, bh);
        queue.view = f;
        try { // for layers the app hangs below it
            SurfaceControl layer = Layers.view(f);
            if (layer != null) field("mSurfaceControl").set(sv, layer);
        } catch (Throwable t) { Log.w(TAG, "surfaceview layer: " + t); }
        queue.listen();
        Log.i(TAG, "surfaceview " + sv.getClass().getName() + " fed by ImageReader " + bw + "x" + bh + " at " + area);
        return f;
    }

    static ImageReader reader(int w, int h) {
        // PRIVATE takes whatever the producer makes; a reader for RGBA refuses a decoder's YUV.
        return NATIVE ? ImageReader.newInstance(w, h, android.graphics.ImageFormat.PRIVATE, 4 + FrameFile.HELD,
                android.hardware.HardwareBuffer.USAGE_CPU_READ_OFTEN) : ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 4);
    }

    /** Takes in and composes the frames of every queue. */
    static synchronized android.os.Handler thread() {
        if (frames == null) {
            android.os.HandlerThread t = new android.os.HandlerThread("alr-surface-frames");
            t.start();
            frames = new android.os.Handler(t.getLooper());
        }
        return frames;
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

    /** Fill `out`: the pictures (scaled when their size differs from their place's), black around them, decor on top. */
    private static void compose(List<Picture> pictures, Decor d, int fw, int fh) {
        java.nio.IntBuffer to = out.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
        int n = pictures.size();
        int[] row = new int[fw];
        int[][] src = new int[n][], col = new int[n][];
        int[] have = new int[n];
        java.nio.IntBuffer[] from = new java.nio.IntBuffer[n];
        for (int i = 0; i < n; i++) {
            Picture p = pictures.get(i);
            from[i] = p.pixels.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
            src[i] = new int[p.stride / 4];
            col[i] = new int[fw];
            have[i] = -1;
            for (int x = p.clip.left; x < p.clip.right; x++)
                col[i][x] = Math.min(p.iw - 1, (int) ((long) (x - p.to.left) * p.iw / p.to.width()));
        }
        for (int y = 0; y < fh; y++) {
            java.util.Arrays.fill(row, 0xff000000);
            for (int i = 0; i < n; i++) {
                Picture p = pictures.get(i);
                if (y < p.clip.top || y >= p.clip.bottom) continue;
                int sy = Math.min(p.ih - 1, (int) ((long) (y - p.to.top) * p.ih / p.to.height())), x0 = p.clip.left, x1 = p.clip.right;
                if (sy != have[i]) {
                    from[i].position(sy * (p.stride / 4));
                    from[i].get(src[i], 0, Math.min(p.iw, from[i].remaining()));
                    have[i] = sy;
                }
                if (p.iw == p.to.width()) System.arraycopy(src[i], x0 - p.to.left, row, x0, x1 - x0);
                else for (int x = x0; x < x1; x++) row[x] = src[i][col[i][x]];
            }
            if (d != null) {
                for (int x = d.left[y], p = y * fw + x; x < d.right[y]; x++, p++) {
                    int dc = d.px[p];
                    if (dc >>> 24 != 0 && (d.solid.isEmpty() || !covered(d.solid, x, y))) row[x] = over(dc, row[x]);
                }
            }
            to.put(row);
        }
    }

    /** Without a hole in the decor the surface wins its rectangle. */
    private static boolean covered(List<Feed> solid, int x, int y) {
        for (Feed f : solid) if (f.area.contains(x, y)) return true;
        return false;
    }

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

    /** Frame thread: something was drawn into `q`. */
    private static void arrived(Queue q) {
        try {
            Image img = next(q.reader);
            if (img == null) return; // an earlier call has taken it
            if (q.last != null) q.files.retire(q.last);
            q.last = img;
            q.finished = q.converted = false;
        } catch (Throwable t) { // IllegalStateException: the reader has just been closed
            Log.w(TAG, "surface frame: " + t);
            return;
        }
        Feed f = q.view != null ? q.view : Layers.shownIn(q);
        if (f != null) show(f);
    }

    private static final Runnable REFRESH = () -> { if (active() || Layers.any()) show(null); };

    /** Compose again with the frames there are. Any thread; what else changes in the next moment is drawn along. */
    static void refreshSoon() {
        android.os.Handler h = thread();
        h.removeCallbacks(REFRESH);
        h.postDelayed(REFRESH, 3);
    }

    /** Read a queue's newest frame into p: its size, and its pixels unless `show` can take the buffer as it is. */
    private static void open(Picture p, android.hardware.HardwareBuffer hw) {
        Queue q = p.queue;
        Image img = q.last;
        if (!NATIVE) {
            Image.Plane plane = img.getPlanes()[0];
            p.pixels = plane.getBuffer();
            p.stride = plane.getRowStride();
            return;
        }
        int format = hw.getFormat();
        if (converts(format)) {
            if (!q.converted) {
                if (q.rgba == null || q.rgba.capacity() != p.iw * p.ih * 4) q.rgba = ByteBuffer.allocateDirect(p.iw * p.ih * 4);
                int r = yuv(format) ? yuvToRgba(hw, q.rgba, p.iw, p.ih) : rgbToRgba(hw, q.rgba, p.iw, p.ih);
                if (r != 0) throw new IllegalStateException("cannot read a frame of format " + format + ": " + r);
                q.converted = true;
            }
            p.pixels = q.rgba;
            p.stride = p.iw * 4;
            return;
        }
        p.pixels = lock(hw);
        if (p.pixels == null) throw new IllegalStateException("cannot read a frame of format " + format);
        p.locked = hw;
        p.stride = rowBytes(hw);
    }

    private static boolean yuv(int format) { return format == 0x23 || format == 0x36 || format == 0x32315659; }
    private static boolean converts(int format) { return yuv(format) || format == 3 || format == 4 || format == 0x2b; }

    /** Once the GPU has finished it: the size of a queue's newest frame. */
    private static void measure(Picture p, android.hardware.HardwareBuffer hw) throws Exception {
        Image img = p.queue.last;
        if (hw == null) {
            p.iw = img.getWidth();
            p.ih = img.getHeight();
            return;
        }
        if (!p.queue.finished) {
            try (android.hardware.SyncFence fence = img.getFence()) { // a descriptor of its own
                fence.awaitForever();
            }
            p.queue.finished = true;
        }
        p.iw = hw.getWidth();
        p.ih = hw.getHeight();
        Rect crop = img.getCropRect(); // decoders pad to whole blocks
        if (yuv(hw.getFormat()) && crop.right > 0 && crop.bottom > 0) {
            p.iw = Math.min(p.iw, crop.right);
            p.ih = Math.min(p.ih, crop.bottom);
        }
    }

    /** What is on screen, the lowest first. `changed` alone when no view is: its window may be on its way. */
    private static List<Picture> pictures(Feed changed, int fw, int fh) {
        List<Picture> found = new ArrayList<>();
        boolean any = false;
        for (Feed f : all) {
            if (!f.on || !Rect.intersects(f.area, new Rect(0, 0, fw, fh))) continue;
            any = true;
            add(f, found);
        }
        if (!any && changed != null) add(changed, found);
        return found;
    }

    private static void add(Feed f, List<Picture> to) {
        if (f.queue.last != null) to.add(new Picture(f.queue, f));
        Layers.collect(f, to);
    }

    /** Frame thread: scale the pictures into their places, decor on top, publish. `changed` has a new one; null: all as before. */
    private static void show(Feed changed) {
        List<Picture> found = null;
        List<android.hardware.HardwareBuffer> buffers = new ArrayList<>();
        try {
            // The frame may have just turned: go by the decor it is composed with.
            Decor d = decor;
            int fw = d == null ? MiniRuntime.frameW : d.width, fh = d == null ? MiniRuntime.frameH : d.right.length, size = fw * fh * 4;
            found = pictures(changed, fw, fh);
            if (changed != null) { // out of sight, beside the ones on screen
                boolean seen = false;
                for (Picture p : found) seen |= p.feed == changed;
                if (!seen) return;
            }
            published = android.os.SystemClock.uptimeMillis();
            for (int i = found.size() - 1; i >= 0; i--) {
                Picture p = found.get(i);
                android.hardware.HardwareBuffer hw = NATIVE ? p.queue.last.getHardwareBuffer() : null;
                buffers.add(0, hw);
                measure(p, hw);
                boolean seen = p.place(fw, fh);
                for (int k = i + 1; seen && k < found.size(); k++) seen = !found.get(k).clip.contains(p.clip);
                if (seen) continue;
                found.remove(i);
                buffers.remove(0);
                if (hw != null) hw.close();
            }
            Picture only = found.size() == 1 ? found.get(0) : null;
            boolean plain = only != null && only.to.equals(new Rect(0, 0, fw, fh)) && only.clip.equals(only.to);
            for (int y = 0; plain && d != null && d.solid.isEmpty() && y < fh; y++) plain = d.left[y] >= d.right[y];
            plain &= only != null && only.iw == fw && only.ih == fh;
            android.hardware.HardwareBuffer whole = plain ? buffers.get(0) : null;
            if (whole == null || converts(whole.getFormat()) || !only.queue.files.show(whole, fw, fh)) { // otherwise the surface is the frame
                for (int i = 0; i < found.size(); i++) open(found.get(i), buffers.get(i));
                ByteBuffer frame;
                if (plain && only.stride == fw * 4) {
                    frame = only.pixels; // the same, copied
                } else {
                    if (out == null || out.capacity() != size) out = ByteBuffer.allocateDirect(size).order(java.nio.ByteOrder.LITTLE_ENDIAN);
                    compose(found, d, fw, fh);
                    frame = out;
                }
                frame.limit(size).position(0);
                try (FileOutputStream fo = new FileOutputStream(FRAME + ".stmp")) {
                    java.nio.channels.FileChannel ch = fo.getChannel();
                    while (frame.hasRemaining()) ch.write(frame);
                }
                android.system.Os.rename(FRAME + ".stmp", FRAME);
            }
            MiniRuntime.everRendered = true;
            Feed last = null;
            for (Picture p : found) {
                if (p.feed == last || changed != null && p.feed != changed) continue;
                last = p.feed;
                int n = ++p.feed.frames;
                if (n == 1 || n % 60 == 0)
                    Log.i(TAG, "rendered frame " + fw + "x" + fh + " view=SurfaceView(" + p.iw + "x" + p.ih + ") frames=" + n
                            + (p.queue == p.feed.queue ? "" : " from a layer") + (d != null && d.solid.contains(p.feed) ? " (decor has no hole)" : ""));
            }
        } catch (Throwable t) {
            if (changed == null || changed.frames == 0) Log.w(TAG, "surfaceview frame publication: " + t);
        } finally {
            if (found != null) for (Picture p : found) if (p.locked != null) unlock(p.locked);
            for (android.hardware.HardwareBuffer hw : buffers) if (hw != null) hw.close();
        }
    }
}
