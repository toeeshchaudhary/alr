package alr;

import android.app.Activity;
import android.app.NativeActivity;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.PorterDuff;
import android.os.Handler;
import android.os.SystemClock;
import android.util.Log;
import android.view.Choreographer;
import android.view.View;

import java.io.File;
import java.io.FileOutputStream;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.IntBuffer;
import java.nio.channels.FileChannel;
import java.util.Arrays;

/**
 * Draws the activity on screen, in software, the way ViewRootImpl schedules it: a view that changes asks its
 * root for a frame, and the frame is drawn at the next display refresh. A slow pass now and then catches what
 * asked nobody. Main thread only, except request().
 */
final class DecorLoop {
    private static final String TAG = "ALRMini";
    private static final int TICK_MS = 100, FULL_MS = 500, FULL_BEHIND_SURFACE_MS = 1000;
    private static final int CALLBACK_COMMIT = 4; // after the frame's input, animations and traversals
    private static final boolean DUMP = "1".equals(System.getenv("ALR_DUMP_VIEWS"));
    private static final File ASKED = new File("/data/alr-framework/dump-views");
    static final boolean STATS = "1".equals(System.getenv("ALR_DEBUG_DECOR"));

    private static Handler handler;
    private static Method postCallback;
    private static volatile boolean requested;
    private static boolean scheduled; // main thread
    private static boolean live;
    private static int left; // ticks to go when nobody is watching
    private static long lastFull;
    private static View lastDecor;
    private static Bitmap bitmap;
    private static int[] shown, spare; // pixels of the last frame written; null when that was not a decor frame
    private static ByteBuffer file;
    // ALR_NO_PICTURE=1: no frame.png after the first, which takes 50 ms and would spoil a measurement.
    static final boolean HEADLESS = "1".equals(System.getenv("ALR_FORCE_INTERACTIVE"))
            && !"1".equals(System.getenv("ALR_NO_PICTURE"));
    private static long lastPng;
    private static boolean pictured; // the picture shows the current frame
    private static int dumps;

    static void start(Handler on) {
        handler = on;
        live = new File("/dev/alr-frames/input.events").isFile();
        left = 25;
        if (live) MiniRuntime.startJavaInput(on);
        MiniRuntime.installChoreographerShim();
        tick();
    }

    /** Something on screen changed: draw at the next refresh. Any thread. */
    static void request() {
        if (requested || !live || handler == null) return;
        requested = true;
        if (handler.getLooper().isCurrentThread()) schedule();
        else handler.post(DecorLoop::schedule);
    }

    /** One frame waits at most. A full pass answers requests too and leaves its callback behind; with a second one,
     *  a view that asks again while it is drawn would keep both going, and be drawn twice per refresh from then on. */
    private static void schedule() {
        if (scheduled) return;
        scheduled = true;
        try {
            if (postCallback == null)
                postCallback = Choreographer.class.getMethod("postCallback", int.class, Runnable.class, Object.class);
            postCallback.invoke(Choreographer.getInstance(), CALLBACK_COMMIT, (Runnable) DecorLoop::frame, null);
        } catch (Throwable t) {
            handler.postDelayed(DecorLoop::frame, 16);
        }
    }

    private static void frame() {
        scheduled = false;
        if (requested) run(false);
    }

    private static void tick() {
        long since = SystemClock.uptimeMillis() - lastFull;
        if (!live || since >= (SurfaceFeed.active() ? FULL_BEHIND_SURFACE_MS : FULL_MS)) run(true);
        else {
            Activity a = activity();
            if (a != null && (a.getWindow().peekDecorView() != lastDecor || SubWindows.any(lastDecor))) request();
        }
        if (live || --left > 0) handler.postDelayed(DecorLoop::tick, live ? TICK_MS : 1000);
    }

    private static Activity activity() {
        try {
            Object a = MiniRuntime.findActivity();
            return a instanceof Activity && !(a instanceof NativeActivity) ? (Activity) a : null;
        } catch (Exception e) {
            return null;
        }
    }

    private static void run(boolean full) {
        boolean asked = requested;
        requested = false; // whatever changes from here on needs another frame
        try {
            Activity a = activity();
            if (a == null) return;
            LiveWallpaper.fill(a);
            if (BackStack.show(a)) {
                MiniRuntime.loadPostLaunchProbe(a);
                // What the app posted while starting comes before its first frame, as on a phone. Some replace a
                // SurfaceView there, and would not expect it to have a surface already.
                handler.post(() -> run(true));
                return;
            }
            long t = System.nanoTime();
            boolean written = draw(a, full, asked);
            if (full && live) Navigation.tellEdges(a, a.getWindow().getDecorView());
            if (STATS) count(System.nanoTime() - t, written, full);
            if (SubWindows.animating(a.getWindow().getDecorView())) request();
        } catch (Throwable t) {
            Log.e(TAG, "render failed", t);
        }
    }

    /** Whether there was something new to show. */
    private static boolean draw(Activity activity, boolean full, boolean asked) throws Exception {
        View decor = activity.getWindow().getDecorView();
        Rotation.follow(activity);
        int w = MiniRuntime.frameW, h = MiniRuntime.frameH;
        MiniRuntime.attachDecor(activity, decor);
        if (decor != lastDecor || decor.getWidth() != w || decor.getHeight() != h) full = true;
        lastDecor = decor;
        if (full) lastFull = SystemClock.uptimeMillis();
        // Listeners (androidx's splash screen, layout-dependent setup) hold content back until they hear these.
        if (full || decor.isLayoutRequested()) {
            MiniRuntime.layoutDecor(decor, w, h);
            MiniRuntime.dispatchTreeObserver(decor, "dispatchOnGlobalLayout");
        }
        if (MiniRuntime.dispatchTreeObserver(decor, "dispatchOnPreDraw") || decor.isLayoutRequested())
            MiniRuntime.layoutDecor(decor, w, h); // a listener changed something
        // While it runs: touch /data/alr-framework/dump-views in the sysroot.
        if (full && (DUMP && dumps++ % 10 == 0 || ASKED.delete())) {
            MiniRuntime.dumpViews(decor, 0);
            SubWindows.dump();
        }
        SubWindows.beginDraw(decor);
        boolean views = SurfaceFeed.present(decor);
        // A game's few buttons are not worth a renderer of their own.
        if (MiniRuntime.everRendered && (!views || SurfaceFeed.MIXES && (busy() || GpuDecor.started())) && GpuDecor.use(activity, w, h)) {
            SubWindows.update(decor, w, h);
            boolean over = views && SurfaceFeed.follow(decor, w, h);
            if (GpuDecor.draw(decor, w, h, asked, over ? new SurfaceFeed.Decor(w, h) : null)) {
                shown = null; // the last frame on screen is not one of these
                return GpuDecor.drew;
            }
        }
        GpuDecor.yield();
        if (bitmap == null || bitmap.getWidth() != w || bitmap.getHeight() != h) bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        else bitmap.eraseColor(0);
        Canvas canvas = new Canvas(bitmap);
        try { // RuntimeShader: refused for software drawing, which Skia can do all the same
            Canvas.class.getMethod("setHwFeaturesInSwModeEnabled", boolean.class).invoke(canvas, true);
        } catch (ReflectiveOperationException ignored) {}
        decor.draw(canvas);
        SubWindows.update(decor, w, h);
        SubWindows.draw(canvas);
        // SurfaceViews (games, video, maps) get a real BufferQueue; once one produces frames it
        // publishes the composite (surface + this decor on top) and this path stops writing frames.
        SurfaceFeed.update(decor, bitmap, w, h);
        if (SurfaceFeed.active()) {
            MiniRuntime.everRendered = true;
            return false;
        }
        canvas.drawColor(Color.BLACK, PorterDuff.Mode.DST_OVER); // nothing is behind the window
        int[] pixels = spare != null && spare.length == w * h ? spare : new int[w * h];
        bitmap.copyPixelsToBuffer(IntBuffer.wrap(pixels));
        boolean same = Arrays.equals(pixels, shown);
        pictured &= same;
        if (!pictured && (!live || lastPng == 0 || HEADLESS && full && lastFull - lastPng > 2000)) savePicture();
        if (same) {
            spare = pixels;
            return false;
        }
        spare = shown;
        shown = pixels;
        write(w * h * 4);
        if (!MiniRuntime.everRendered) Log.i(TAG, "rendered frame " + w + "x" + h + " view=" + decor.getClass().getName());
        MiniRuntime.everRendered = true;
        return true;
    }

    private static long busySince;
    private static int lately;
    private static boolean busy;

    /** Whether the window is drawn often. */
    private static boolean busy() {
        long now = SystemClock.uptimeMillis();
        if (now - busySince > 1000) {
            busy = lately >= 10;
            lately = 0;
            busySince = now;
        }
        lately++;
        return busy;
    }

    /** The last frame on screen was somebody else's. */
    static void forgetShown() {
        shown = null;
    }

    /** Written beside and renamed, so a reader never sees half a frame. The bitmap's memory is RGBA. */
    private static void write(int size) throws Exception {
        if (file == null || file.capacity() != size) file = ByteBuffer.allocateDirect(size);
        file.clear();
        bitmap.copyPixelsToBuffer(file);
        file.flip();
        try (FileOutputStream out = new FileOutputStream("/dev/alr-frames/frame.rgba.tmp")) {
            FileChannel ch = out.getChannel();
            while (file.hasRemaining()) ch.write(file);
        }
        android.system.Os.rename("/dev/alr-frames/frame.rgba.tmp", "/dev/alr-frames/frame.rgba");
    }

    /** For looking at a run without a window; compressing takes too long to do it often. */
    private static void savePicture() throws Exception {
        lastPng = SystemClock.uptimeMillis();
        pictured = true;
        File tmp = new File("/data/alr-framework/frame.png.tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
        tmp.renameTo(new File("/data/alr-framework/frame.png"));
    }

    private static long statsSince, spent, worst;
    private static int drawn, wrote, fulls;

    private static void count(long ns, boolean written, boolean full) {
        long now = SystemClock.uptimeMillis();
        drawn++;
        if (written) wrote++;
        if (full) fulls++;
        spent += ns;
        worst = Math.max(worst, ns);
        if (now - statsSince < 1000) return;
        Log.i(TAG, "decor: " + drawn + " drawn, " + wrote + " new, " + fulls + " full in " + (now - statsSince) + " ms, mean "
                + spent / drawn / 10000 / 100.0 + " ms, worst " + worst / 10000 / 100.0 + " ms");
        statsSince = now;
        drawn = wrote = fulls = 0;
        spent = worst = 0;
    }
}
