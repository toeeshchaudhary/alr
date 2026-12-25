package alr;

import android.hardware.HardwareBuffer;
import android.media.Image;
import android.system.Os;
import android.util.Log;

import java.io.FileDescriptor;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.LinkedHashSet;

/**
 * Shows a finished native buffer without copying it. A buffer the size of the screen is a file in the frame
 * directory (open(), called by the allocator), so showing it only takes another name for that file: the
 * window maps what the GPU wrote. It holds a lock on a buffer while the compositor may read it. One per
 * ImageReader, used from its frame thread.
 */
final class FrameFile {
    private static final String TAG = "ALRMini", DIR = "/dev/alr-frames/";
    /** Images a reader needs on top of the ones it works with: see retire(). */
    static final int HELD = 3;
    private static final boolean WANTED = !"1".equals(System.getenv("ALR_FRAME_COPY")) && load();

    private static boolean load() {
        try {
            System.load("/data/alr-framework/libalr_surface.so");
            return true;
        } catch (Throwable t) { return false; }
    }

    /** surface_alr.c: name the buffer's file frame.rgba. Its number, or a negative error. */
    private static native long link(HardwareBuffer b, int w, int h);
    private static native boolean locked(HardwareBuffer b);

    /** Memory for a native buffer, or null for ordinary memory. */
    static FileDescriptor open(int w, int h, int format, int layers) {
        if (!WANTED || w != MiniRuntime.frameW || h != MiniRuntime.frameH || layers != 1 || format != 1 && format != 2) return null;
        try {
            int directory = "aarch64".equals(System.getProperty("os.arch")) ? 040000 : 0200000;
            return Os.open(DIR, 020000000 | directory /* O_TMPFILE */ | android.system.OsConstants.O_RDWR, 0600);
        } catch (Throwable t) { return null; } // another process, without a screen
    }

    private final LinkedHashSet<Long> names = new LinkedHashSet<>();
    private final ArrayDeque<Image> old = new ArrayDeque<>();

    /** False: the caller has to write the frame. The image has to be finished. */
    boolean show(HardwareBuffer b, int w, int h) {
        if (!WANTED) return false;
        long file = link(b, w, h);
        if (file <= 0) return false;
        if (names.isEmpty()) Log.i(TAG, "frames shown without copying, " + w + "x" + h);
        names.remove(file);
        names.add(file); // the latest last
        if (names.size() > 16) { // buffers of an earlier size
            long gone = names.iterator().next();
            names.remove(gone);
            drop(gone);
        }
        return true;
    }

    /** Instead of image.close(): the window may still show it, and can be a frame behind. */
    void retire(Image image) {
        if (names.isEmpty()) { image.close(); return; }
        old.add(image);
        while (old.size() > 1) {
            if (old.size() < HELD && busy(old.peek())) return;
            old.poll().close();
        }
    }

    private static boolean busy(Image image) {
        try (HardwareBuffer b = image.getHardwareBuffer()) { return b != null && locked(b); }
        catch (Throwable t) { return false; }
    }

    /** The reader is going away. */
    void close() {
        for (Image i : old) i.close();
        old.clear();
        for (long file : new ArrayList<>(names)) drop(file);
        names.clear();
    }

    private static void drop(long file) {
        try { Os.remove(DIR + "buffer-" + file); } catch (Throwable ignored) {}
    }
}
