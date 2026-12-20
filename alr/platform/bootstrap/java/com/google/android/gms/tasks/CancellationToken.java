package com.google.android.gms.tasks;

/**
 * Minimal cancellation token type.
 *
 * <p>ALR's local location calls cannot be canceled once started, so the token
 * is only consulted before work begins. The class exists so APIs that take a
 * token keep their real method descriptors.
 */
public class CancellationToken {
    public static final CancellationToken NONE = new CancellationToken();

    public CancellationToken() {}

    public boolean isCancellationRequested() {
        return false;
    }
}
