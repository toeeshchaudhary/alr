package com.google.android.gms.common.internal;

import android.os.Handler;
import android.os.Looper;

/**
 * Small subset of GMS's argument checks. These are programming-error checks,
 * so throwing is correct; ordinary runtime paths must not rely on them.
 */
public final class Preconditions {
    private Preconditions() {}

    public static <T> T checkNotNull(T reference) {
        if (reference == null) throw new NullPointerException("null reference");
        return reference;
    }

    public static <T> T checkNotNull(T reference, Object errorMessage) {
        if (reference == null) throw new NullPointerException(String.valueOf(errorMessage));
        return reference;
    }

    public static void checkArgument(boolean expression) {
        if (!expression) throw new IllegalArgumentException();
    }

    public static void checkArgument(boolean expression, Object errorMessage) {
        if (!expression) throw new IllegalArgumentException(String.valueOf(errorMessage));
    }

    public static void checkState(boolean expression) {
        if (!expression) throw new IllegalStateException();
    }

    public static void checkState(boolean expression, Object errorMessage) {
        if (!expression) throw new IllegalStateException(String.valueOf(errorMessage));
    }

    public static void checkHandlerThread(Handler handler) {
        if (handler != null && handler.getLooper() != Looper.myLooper()) {
            throw new IllegalStateException("Must be called on the handler thread");
        }
    }
}
