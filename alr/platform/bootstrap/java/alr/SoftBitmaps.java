package alr;

import android.util.Log;

/** "Hardware" bitmaps become ordinary ones: see bitmaps_alr.c. */
final class SoftBitmaps {
    private static native int wrap();

    private static boolean installed;

    static synchronized void install() {
        if (installed) return;
        installed = true;
        try {
            System.load("/data/alr-framework/libalr_bitmaps.so");
            int missing = wrap();
            if (missing != 0) Log.w("ALRMini", "hardware bitmaps: not every entry point covered: " + missing);
        } catch (Throwable t) { Log.w("ALRMini", "hardware bitmaps stay: " + t); }
    }
}
