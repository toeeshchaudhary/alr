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
import java.util.ArrayDeque;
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
    private static native int setSize(long reader, long surface, int width, int height);
    private static native long address(ByteBuffer b);
    private static native boolean same(long a, long b, long bytes);
    private static native boolean empty(long pixels, int stride, int width, int height);
    private static native void mix(long[] what, int count);

    /** False with a helper from before these: it is only built by `alr framework setup`. */
    static final boolean MIXES = NATIVE && mixes();
    private static boolean mixes() {
        try { return address(ByteBuffer.allocateDirect(4)) != 0; }
        catch (UnsatisfiedLinkError e) {
            Log.w(TAG, "an older native surface helper: video will be slow, run `alr framework setup`");
            return false;
        }
    }
    private static native int rowBytes(android.hardware.HardwareBuffer b);
    private static native ByteBuffer lock(android.hardware.HardwareBuffer b);
    private static native void unlock(android.hardware.HardwareBuffer b);
    private static native int rgbToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);
    private static native int yuvToRgba(android.hardware.HardwareBuffer b, ByteBuffer out, int w, int h);

    /** Memory for pixels, outside the Java heap: that one is the app's, and a direct buffer counts there too. */
    private static ByteBuffer memory(int size) {
        try (android.os.SharedMemory m = android.os.SharedMemory.create("alr-pixels", size)) {
            return m.mapReadWrite();
        } catch (Exception e) {
            Log.w(TAG, "pixels: " + e);
            return ByteBuffer.allocateDirect(size);
        }
    }

    private static void free(ByteBuffer b) {
        if (b instanceof java.nio.MappedByteBuffer) android.os.SharedMemory.unmap(b); // nothing to do for the other kind
    }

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

        /** The size of the window, which some producers wait for before they draw at all. */
        void size(int w, int h) {
            try {
                if (MIXES && setSize(CONTEXT.getLong(reader), OBJECT.getLong(surface), w, h) == 0) return;
            } catch (Throwable t) { Log.w(TAG, "surface size: " + t); }
            setDefaults(surface, w, h, PixelFormat.RGBA_8888); // the buffers alone
        }

        /** Frame thread: it is out of sight. An app can keep old players for long; the picture is converted again if it comes back. */
        void rest() {
            if (rgba != null) free(rgba);
            rgba = null;
            converted = false;
        }

        void listen() { reader.setOnImageAvailableListener(r -> arrived(this), thread()); }

        void close() {
            reader.setOnImageAvailableListener(null, null);
            if (last != null) last.close();
            last = null;
            rest();
            files.close();
            reader.close();
        }
    }

    private static final Field CONTEXT = pointer(ImageReader.class, "mNativeContext"), OBJECT = pointer(Surface.class, "mNativeObject");
    private static Field pointer(Class<?> of, String name) {
        try {
            Field f = of.getDeclaredField(name);
            f.setAccessible(true);
            return f;
        } catch (ReflectiveOperationException e) { return null; }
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
        volatile boolean holeSeen; // its window has been transparent over it at least once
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
        boolean place(Rect a, int fw, int fh) {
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
    private static android.os.Handler frames;
    private static volatile Decor decor; // what is composed with; frame thread
    private static Decor coming;         // the next one, if the frame thread is behind; under the lock of `spare`
    private static final ArrayDeque<ByteBuffer> spare = new ArrayDeque<>(); // memory for the software's drawings
    private static ByteBuffer drawn;     // main thread: the last of those, unchanged until it is drawn into

    /** The window's own drawing, to go on top: premultiplied RGBA, transparent where a SurfaceView shows. */
    static final class Decor {
        final int width, height;
        final Map<Feed, Rect> areas = new IdentityHashMap<>(); // where the views were in it
        final List<Feed> solid = new ArrayList<>(2); // it is not blended over these: the surface wins its rectangle
        long pixels; // where they are, when MIXES
        ByteBuffer px;
        int stride;
        boolean empty;
        Image image; // the GPU's, which holds px
        android.hardware.HardwareBuffer locked;
        Decor(int width, int height) {
            this.width = width;
            this.height = height;
            for (Feed f : all) areas.put(f, new Rect(f.area));
        }

        /** Another picture with the views in the same places. */
        Decor(Decor like) {
            width = like.width;
            height = like.height;
            areas.putAll(like.areas);
        }

        /** Its pixels are there. */
        void ready() {
            pixels = MIXES ? address(px) : 0;
            java.nio.IntBuffer p = px.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
            // Opaque pixels over the surface are a missing hole only in the surface's own window, and
            // only until that window has shown one. Otherwise they are content on top of it: another
            // activity, or an opaque view such as a web page.
            for (Map.Entry<Feed, Rect> e : areas.entrySet()) {
                Feed f = e.getKey();
                if (!f.on || f.holeSeen) continue;
                int cx = Math.min(width - 1, Math.max(0, e.getValue().centerX())), cy = Math.min(height - 1, Math.max(0, e.getValue().centerY()));
                if (p.get(cy * (stride / 4) + cx) >>> 24 < 255) f.holeSeen = true;
                else solid.add(f);
            }
            empty = MIXES && empty(pixels, stride, width, height);
        }

        void done() {
            if (locked != null) {
                unlock(locked);
                locked.close();
            }
            if (image != null) image.close();
            else synchronized (spare) { spare.add(px); }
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

    /** Main thread, with each drawing of the window: hook new SurfaceViews, notify late callbacks, see where they are.
     *  Whether there is any to draw with. */
    static boolean follow(View root, int fw, int fh) {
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
                sv.invalidate(); // it has been drawn without its hole
            }
            if (f == null) continue;
            Rect now = area(sv); // it scrolls, or its page moves
            if (!now.isEmpty() && !now.equals(f.area)) f.area = now;
            resize(f);
            notifyCallbacks(f);
        }
        if (order(found) && active()) refreshSoon();
        return current != null;
    }

    /** Main thread: the window as drawn in software. */
    static void update(View root, Bitmap bitmap, int fw, int fh) {
        if (!follow(root, fw, fh)) return;
        int size = fw * fh * 4;
        ByteBuffer px;
        synchronized (spare) {
            while ((px = spare.poll()) != null && px.capacity() != size) if (px != drawn) free(px);
        }
        if (px == null || px == drawn) { // the last is kept to compare with
            ByteBuffer kept = px;
            synchronized (spare) {
                px = spare.poll();
                if (kept != null) spare.add(kept);
            }
        }
        if (px == null || px.capacity() != size) px = memory(size);
        px.clear();
        bitmap.copyPixelsToBuffer(px);
        px.clear();
        Decor d = new Decor(fw, fh), old = decor;
        boolean same = drawn != null && drawn.capacity() == size && old != null && old.areas.equals(d.areas)
                && (MIXES ? same(address(drawn), address(px), size) : drawn.duplicate().clear().equals(px));
        if (same) {
            synchronized (spare) { spare.add(px); }
            return;
        }
        drawn = d.px = px;
        d.stride = fw * 4;
        d.ready();
        show(d);
    }

    /** The window as the GPU drew it, finished. `image` is closed when it is no longer needed. */
    static void show(Decor d, Image image) {
        d.image = image;
        d.locked = image.getHardwareBuffer();
        d.px = lock(d.locked);
        d.stride = rowBytes(d.locked);
        d.ready();
        show(d);
    }

    /** Any thread: compose with this from now on. */
    private static void show(Decor d) {
        Decor missed;
        synchronized (spare) {
            missed = coming;
            coming = d;
        }
        if (missed != null) missed.done();
        else thread().post(SurfaceFeed::take);
    }

    private static void take() {
        Decor d, old = decor;
        synchronized (spare) {
            d = coming;
            coming = null;
        }
        decor = d;
        if (old != null) old.done();
        if ((d.image != null || active() || Layers.any()) && !early()) show((Feed) null);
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
            f.queue.size(w, h);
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

    /** Fill `out`: the pictures (scaled when their size differs from their place's), black around them, decor on top. */
    private static void compose(List<Picture> pictures, Decor d, int fw, int fh) {
        List<Rect> solid = new ArrayList<>();
        if (d != null) for (Feed f : d.solid) solid.add(place(f, d));
        int n = pictures.size(), k = 7;
        long[] v = new long[k + n * 12 + solid.size() * 4];
        if (!MIXES || v.length > 256) {
            composeSlowly(pictures, d, solid, fw, fh);
            return;
        }
        v[0] = address(out);
        v[1] = fw;
        v[2] = fh;
        if (d != null && !d.empty) {
            v[3] = d.pixels;
            v[4] = d.stride;
        }
        v[5] = n;
        v[6] = solid.size();
        for (Picture p : pictures) {
            v[k++] = address(p.pixels);
            v[k++] = p.stride;
            v[k++] = p.iw;
            v[k++] = p.ih;
            k = put(v, k, p.to);
            k = put(v, k, p.clip);
        }
        for (Rect r : solid) k = put(v, k, new Rect(Math.max(0, r.left), r.top, Math.min(fw, r.right), r.bottom));
        mix(v, k);
    }

    private static int put(long[] v, int k, Rect r) {
        v[k] = r.left;
        v[k + 1] = r.top;
        v[k + 2] = r.right;
        v[k + 3] = r.bottom;
        return k + 4;
    }

    /** The same without the native half. */
    private static void composeSlowly(List<Picture> pictures, Decor d, List<Rect> solid, int fw, int fh) {
        java.nio.IntBuffer to = ints(out), over = d == null ? null : ints(d.px);
        int[] row = new int[fw], top = new int[fw], src = new int[8192];
        for (int y = 0; y < fh; y++) {
            java.util.Arrays.fill(row, 0xff000000);
            for (Picture p : pictures) {
                if (y < p.clip.top || y >= p.clip.bottom) continue;
                java.nio.IntBuffer from = ints(p.pixels);
                from.position(Math.min(p.ih - 1, (int) ((long) (y - p.to.top) * p.ih / p.to.height())) * (p.stride / 4));
                from.get(src, 0, Math.min(p.iw, from.remaining()));
                for (int x = p.clip.left; x < p.clip.right; x++)
                    row[x] = src[Math.min(p.iw - 1, (int) ((long) (x - p.to.left) * p.iw / p.to.width()))];
            }
            if (over != null) {
                over.position(y * (d.stride / 4));
                over.get(top);
                next:
                for (int x = 0; x < fw; x++) {
                    int c = top[x], left = 255 - (c >>> 24), under = row[x];
                    if (left == 255) continue;
                    for (Rect r : solid) if (r.contains(x, y)) continue next;
                    row[x] = 0xff000000 | c + ((under & 0xff) * left / 255 | (under >> 8 & 0xff) * left / 255 << 8
                            | (under >> 16 & 0xff) * left / 255 << 16);
                }
            }
            to.put(row);
        }
    }

    private static java.nio.IntBuffer ints(ByteBuffer b) {
        return b.duplicate().order(java.nio.ByteOrder.LITTLE_ENDIAN).clear().asIntBuffer();
    }

    /** Where a view goes: where it was in the drawing it is shown with. */
    private static Rect place(Feed f, Decor d) {
        Rect r = d == null ? null : d.areas.get(f);
        return r != null ? r : f.area;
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
        if (f != null && (f.frames == 0 || !early())) show(f);
    }

    private static final long PERIOD_NS = Math.round(1e9 / MiniRuntime.DISPLAY_REFRESH);
    private static long mixed; // frame thread: when a frame was last put together, 0 if it was shown as it is

    /** Frame thread: no more frames than the screen can show are put together. The newest follow in a moment. */
    private static boolean early() {
        long wait = mixed + PERIOD_NS * 3 / 4 - System.nanoTime();
        if (mixed == 0 || wait <= 0) return false;
        android.os.Handler h = thread();
        if (!h.hasCallbacks(REFRESH)) h.postDelayed(REFRESH, wait / 1_000_000 + 1);
        return true;
    }

    private static final Runnable REFRESH = () -> { if (active() || Layers.any()) show((Feed) null); };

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
                if (q.rgba == null || q.rgba.capacity() != p.iw * p.ih * 4) {
                    q.rest();
                    q.rgba = memory(p.iw * p.ih * 4);
                }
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
    private static List<Picture> pictures(Feed changed, Decor d, int fw, int fh) {
        List<Picture> found = new ArrayList<>();
        boolean any = false;
        for (Feed f : all) {
            if (!f.on || !Rect.intersects(place(f, d), new Rect(0, 0, fw, fh))) continue;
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
            int fw = d == null ? MiniRuntime.frameW : d.width, fh = d == null ? MiniRuntime.frameH : d.height, size = fw * fh * 4;
            found = pictures(changed, d, fw, fh);
            if (changed != null) { // out of sight, beside the ones on screen
                boolean seen = false;
                for (Picture p : found) seen |= p.feed == changed;
                if (!seen) return;
            }
            long began = System.nanoTime();
            for (int i = found.size() - 1; i >= 0; i--) {
                Picture p = found.get(i);
                android.hardware.HardwareBuffer hw = NATIVE ? p.queue.last.getHardwareBuffer() : null;
                buffers.add(0, hw);
                measure(p, hw);
                boolean seen = p.place(place(p.feed, d), fw, fh);
                for (int k = i + 1; seen && k < found.size(); k++) seen = !found.get(k).clip.contains(p.clip);
                if (seen) continue;
                found.remove(i);
                buffers.remove(0);
                if (hw != null) hw.close();
            }
            thread().removeCallbacks(REFRESH);
            mixed = 0;
            Picture only = found.size() == 1 ? found.get(0) : null;
            boolean plain = only != null && only.to.equals(new Rect(0, 0, fw, fh)) && only.clip.equals(only.to);
            plain &= d == null || d.empty || !d.solid.isEmpty();
            plain &= only != null && only.iw == fw && only.ih == fh;
            android.hardware.HardwareBuffer whole = plain ? buffers.get(0) : null;
            if (whole == null || converts(whole.getFormat()) || !only.queue.files.show(whole, fw, fh)) { // otherwise the surface is the frame
                mixed = began;
                for (int i = 0; i < found.size(); i++) open(found.get(i), buffers.get(i));
                ByteBuffer frame;
                if (plain && only.stride == fw * 4) {
                    frame = only.pixels; // the same, copied
                } else {
                    if (out == null || out.capacity() != size) {
                        if (out != null) free(out);
                        out = memory(size);
                    }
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
            if (DecorLoop.STATS) count(System.nanoTime() - began);
            Feed last = null;
            for (Picture p : found) {
                if (p.feed == last || (changed != null ? p.feed != changed : p.feed.frames > 0)) continue;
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

    private static long statsSince, spent, worst;
    private static int composed;

    private static void count(long ns) {
        long now = android.os.SystemClock.uptimeMillis();
        composed++;
        spent += ns;
        worst = Math.max(worst, ns);
        if (now - statsSince < 1000) return;
        Log.i(TAG, "surfaces: " + composed + " shown, mean " + spent / composed / 10000 / 100.0 + " ms, worst " + worst / 10000 / 100.0 + " ms");
        statsSince = now;
        composed = 0;
        spent = worst = 0;
    }
}
