package alr;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.HardwareRenderer;
import android.graphics.PixelFormat;
import android.graphics.RecordingCanvas;
import android.graphics.RenderNode;
import android.hardware.HardwareBuffer;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;

import java.io.File;
import java.io.FileOutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;

/**
 * Draws the activity with Android's own renderer (HWUI) on the GPU, as a device does: a view that changed records
 * its drawing again, the others keep theirs, and the RenderThread draws the lot into an ImageReader. What
 * ThreadedRenderer does for a ViewRootImpl, without one. DecorLoop starts with software drawing and comes here
 * once the GPU is ready; anything that goes wrong sends it back for good. Main thread, except published().
 */
final class GpuDecor {
    private static final String TAG = "ALRMini";
    private static final boolean WANTED = "1".equals(System.getenv("ALR_GPU_UI")) && "1".equals(System.getenv("ALR_HOST_VULKAN"));
    private static final int PFLAG_DRAWING_CACHE_VALID = 0x8000, PFLAG_INVALIDATED = 0x80000000; // View.java

    private static boolean failed, starting;
    private static volatile boolean ready;
    private static HardwareRenderer renderer;
    private static RenderNode root;
    private static ImageReader reader;
    private static FrameFile files; // the reader's
    private static Image last; // frame thread: on screen
    private static Handler thread;
    private static int width, height;
    private static View attached;
    private static Method updateDisplayList;
    private static Field attachInfo, privateFlags, rendererField, accelerated, requested;
    private static volatile boolean current; // the GPU's frames are the ones to show
    private static volatile int frames;
    private static long lastPng;

    /** What each frame on its way is: null, the whole screen; otherwise the drawing on top of the SurfaceViews. */
    private static final java.util.ArrayDeque<Under> under = new java.util.ArrayDeque<>();
    private static final class Under {
        final SurfaceFeed.Decor views;
        final long at = System.nanoTime();
        Under(SurfaceFeed.Decor views) { this.views = views; }
    }
    private static Under shownWith;   // frame thread: the last one taken from there
    private static boolean overViews; // the last frame drawn

    /** Whether a window has been drawn here, so that the GPU is set up already. */
    static boolean started() { return ready; }

    /** Whether to draw this frame here. The first call prepares the GPU without waiting for it. */
    static boolean use(Activity a, int w, int h) {
        if (!WANTED || failed) return false;
        if (renderer == null && !starting) start(a);
        return ready;
    }

    private static void start(Activity a) {
        starting = true;
        try {
            Class<?> tr = Class.forName("android.view.ThreadedRenderer");
            Constructor<?> make = tr.getDeclaredConstructor(Context.class, boolean.class, String.class);
            make.setAccessible(true);
            renderer = (HardwareRenderer) make.newInstance(a, false, "alr");
            Field rn = HardwareRenderer.class.getDeclaredField("mRootNode");
            rn.setAccessible(true);
            root = (RenderNode) rn.get(renderer);
            attachInfo = View.class.getDeclaredField("mAttachInfo");
            attachInfo.setAccessible(true);
            privateFlags = View.class.getDeclaredField("mPrivateFlags");
            privateFlags.setAccessible(true);
            rendererField = field("mThreadedRenderer");
            accelerated = field("mHardwareAccelerated");
            requested = field("mHardwareAccelerationRequested");
            updateDisplayList = tr.getDeclaredMethod("updateViewTreeDisplayList", View.class);
            updateDisplayList.setAccessible(true);
            HandlerThread t = new HandlerThread("alr-gpu-frames");
            t.start();
            thread = new Handler(t.getLooper());
            resize(MiniRuntime.frameW, MiniRuntime.frameH);
            // Wait for the GPU context on a thread that has the time.
            Method fence = HardwareRenderer.class.getDeclaredMethod("fence");
            fence.setAccessible(true);
            long began = SystemClock.uptimeMillis();
            new Thread(() -> {
                try {
                    fence.invoke(renderer);
                    ready = true;
                    Log.i(TAG, "gpu ui: ready after " + (SystemClock.uptimeMillis() - began) + " ms");
                    DecorLoop.request();
                } catch (Throwable e) { fail(e); }
            }, "alr-gpu-start").start();
        } catch (Throwable e) { fail(e); }
    }

    private static Field field(String name) throws NoSuchFieldException {
        Field f = attachInfo.getType().getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static void fail(Throwable e) {
        failed = true;
        ready = current = false;
        Log.w(TAG, "gpu ui: drawing in software instead", e);
        DecorLoop.request();
    }

    private static void resize(int w, int h) {
        if (reader != null) {
            renderer.setSurface(null);
            ImageReader old = reader;
            FrameFile oldFiles = files;
            old.setOnImageAvailableListener(null, null);
            thread.post(() -> {
                if (last != null) last.close();
                last = null;
                oldFiles.close();
                old.close();
            });
        }
        width = w;
        height = h;
        reader = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 3 + FrameFile.HELD,
                HardwareBuffer.USAGE_CPU_READ_OFTEN | HardwareBuffer.USAGE_GPU_COLOR_OUTPUT);
        FrameFile f = files = new FrameFile();
        synchronized (under) { under.clear(); }
        reader.setOnImageAvailableListener(r -> published(r, f), thread);
        renderer.setSurface(reader.getSurface());
        try {
            Method setup = HardwareRenderer.class.getDeclaredMethod("setLightSourceGeometry", float.class, float.class, float.class, float.class);
            setup.invoke(renderer, w / 2f, 0f, 600f, 800f);
            renderer.setLightSourceAlpha(0.039f, 0.19f);
        } catch (ReflectiveOperationException e) { Log.w(TAG, "gpu ui: light " + e); }
        root.setPosition(0, 0, w, h);
    }

    static boolean drew;       // the last draw() had something new
    private static boolean windowsBefore;
    private static final java.util.ArrayDeque<Long> drawn = new java.util.ArrayDeque<>(); // when, for STATS

    /** Draw the window, on top of `views` if there are any. False: it has to be drawn in software. Nobody `asked`: only
     *  if something changed. */
    static boolean draw(View decor, int w, int h, boolean asked, SurfaceFeed.Decor views) {
        try {
            boolean windows = SubWindows.any(decor);
            drew = asked || !current || overViews != (views != null) || windows || windowsBefore || w != width || h != height || attached != decor
                    || (privateFlags.getInt(decor) & (PFLAG_DRAWING_CACHE_VALID | PFLAG_INVALIDATED)) != PFLAG_DRAWING_CACHE_VALID;
            if (!drew) return true;
            windowsBefore = windows;
            if (w != width || h != height) resize(w, h);
            if (attached != decor) attach(decor);
            overViews = views != null;
            renderer.setOpaque(!overViews);
            updateDisplayList.invoke(renderer, decor);
            RenderNode node = (RenderNode) displayList().invoke(decor);
            RecordingCanvas canvas = root.beginRecording(w, h);
            try {
                if (!overViews) canvas.drawColor(Color.BLACK); // nothing is behind the window
                canvas.drawRenderNode(node);
                SubWindows.draw(canvas);
            } finally { root.endRecording(); }
            current = true;
            if (DecorLoop.STATS) synchronized (drawn) {
                drawn.add(System.nanoTime());
                if (drawn.size() > 16) drawn.poll();
            }
            synchronized (under) { under.add(new Under(views)); }
            int r = renderer.createRenderRequest().setVsyncTime(System.nanoTime()).syncAndDraw();
            if ((r & HardwareRenderer.SYNC_FRAME_DROPPED) != 0) { // it had just drawn one: no picture comes of this
                synchronized (under) { under.pollLast(); }
                DecorLoop.request();
            }
            if ((r & HardwareRenderer.SYNC_REDRAW_REQUESTED) != 0) DecorLoop.request();
            if ((r & (HardwareRenderer.SYNC_LOST_SURFACE_REWARD_IF_FOUND | HardwareRenderer.SYNC_CONTEXT_IS_STOPPED)) != 0)
                throw new IllegalStateException("renderer lost its surface: " + r);
            return true;
        } catch (Throwable e) {
            fail(e);
            detach();
            return false;
        }
    }

    private static Method displayList;
    private static Method displayList() throws NoSuchMethodException {
        if (displayList == null) {
            displayList = View.class.getDeclaredMethod("updateDisplayListIfDirty");
            displayList.setAccessible(true);
        }
        return displayList;
    }

    private static void attach(View decor) throws Exception {
        detach();
        Object info = attachInfo.get(decor);
        if (info == null) throw new IllegalStateException("window without AttachInfo");
        rendererField.set(info, renderer);
        accelerated.setBoolean(info, true);
        requested.setBoolean(info, true);
        attached = decor;
        invalidateAll(decor);
    }

    private static void detach() {
        View old = attached;
        attached = null;
        if (old == null) return;
        try {
            Object info = attachInfo.get(old);
            if (info == null) return;
            rendererField.set(info, null);
            accelerated.setBoolean(info, false);
            requested.setBoolean(info, false);
        } catch (Throwable e) { Log.w(TAG, "gpu ui: detach " + e); }
    }

    private static void invalidateAll(View v) {
        v.invalidate();
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) invalidateAll(g.getChildAt(i));
        }
    }

    /** Software drawing or a SurfaceView has the screen from here on. */
    static void yield() { current = false; }

    /** Frame thread: show the newest finished frame. */
    private static void published(ImageReader from, FrameFile files) {
        try {
            Image image = null;
            Under is = shownWith;
            for (Image next; (next = from.acquireNextImage()) != null; image = next) {
                if (image != null) image.close();
                synchronized (under) {
                    if (!under.isEmpty()) is = shownWith = under.poll(); // one for each
                    // Should a frame have gone missing all the same, the count is right again after a pause.
                    while (!under.isEmpty() && next.getTimestamp() - is.at > 100_000_000L && under.peek().at < next.getTimestamp())
                        is = shownWith = under.poll();
                }
            }
            if (image == null) return;
            if (is != null && is.views != null) {
                SurfaceFeed.Decor views = is.views.image == null ? is.views : new SurfaceFeed.Decor(is.views); // each has one picture
                if (last != null) files.retire(last);
                last = null;
                if (!current) {
                    image.close();
                    return;
                }
                try (android.hardware.SyncFence fence = image.getFence()) { fence.awaitForever(); }
                if (DecorLoop.STATS) count(image.getTimestamp());
                SurfaceFeed.show(views, image);
                return;
            }
            if (last != null) files.retire(last);
            last = image;
            if (!current) return;
            int w = image.getWidth(), h = image.getHeight();
            try (android.hardware.SyncFence fence = image.getFence()) { fence.awaitForever(); }
            boolean linked;
            try (HardwareBuffer b = image.getHardwareBuffer()) { linked = files.show(b, w, h); }
            boolean picture = DecorLoop.HEADLESS && SystemClock.uptimeMillis() - lastPng > 2000;
            if (!linked) write(image, w, h);
            if (DecorLoop.STATS) count(image.getTimestamp());
            if (frames++ == 0) Log.i(TAG, "rendered frame " + w + "x" + h + " view=gpu");
            if (picture) picture(image.getPlanes()[0], w, h);
        } catch (Throwable e) { fail(e); }
    }

    private static void write(Image image, int w, int h) throws Exception {
        Image.Plane plane = image.getPlanes()[0];
        ByteBuffer pixels = plane.getBuffer();
        int stride = plane.getRowStride();
        try (FileOutputStream out = new FileOutputStream("/dev/alr-frames/frame.rgba.gtmp")) {
            FileChannel ch = out.getChannel();
            if (stride == w * 4) {
                pixels.position(0).limit(w * h * 4);
                while (pixels.hasRemaining()) ch.write(pixels);
            } else for (int y = 0; y < h; y++) {
                pixels.limit(y * stride + w * 4).position(y * stride);
                while (pixels.hasRemaining()) ch.write(pixels);
            }
        }
        if (!current) return;
        android.system.Os.rename("/dev/alr-frames/frame.rgba.gtmp", "/dev/alr-frames/frame.rgba");
    }

    private static long statsSince, spent, worst;
    private static int shown;

    /** A frame was queued at `queued`: how long since the draw it comes from, which need not be the latest. */
    private static void count(long queued) {
        long began = 0;
        synchronized (drawn) { for (long t : drawn) if (t < queued) began = t; }
        if (began == 0) return;
        long ns = System.nanoTime() - began;
        long now = SystemClock.uptimeMillis();
        shown++;
        spent += ns;
        worst = Math.max(worst, ns);
        if (now - statsSince < 1000) return;
        Log.i(TAG, "gpu ui: " + shown + " shown, mean " + spent / shown / 10000 / 100.0 + " ms after drawing, worst "
                + worst / 10000 / 100.0 + " ms");
        statsSince = now;
        shown = 0;
        spent = worst = 0;
    }

    private static void picture(Image.Plane plane, int w, int h) throws Exception {
        lastPng = SystemClock.uptimeMillis();
        Bitmap b = Bitmap.createBitmap(plane.getRowStride() / 4, h, Bitmap.Config.ARGB_8888);
        b.copyPixelsFromBuffer(plane.getBuffer().rewind());
        File tmp = new File("/data/alr-framework/frame.png.gtmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) { b.compress(Bitmap.CompressFormat.PNG, 100, out); }
        tmp.renameTo(new File("/data/alr-framework/frame.png"));
    }
}
