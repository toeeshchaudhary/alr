package com.google.android.gms.common.api;

import com.google.android.gms.common.Status;

import java.util.concurrent.TimeUnit;

/**
 * Handle to an asynchronous API call.
 *
 * <p>ALR's local clients complete immediately, but the class stays abstract
 * with the same shape as GMS so existing subclasses and callers link.
 */
public abstract class PendingResult<R extends Result> {
    public abstract R await();

    public abstract R await(long time, TimeUnit unit);

    public abstract void setResultCallback(ResultCallback<? super R> callback);

    public void setResultCallback(ResultCallback<? super R> callback, long time, TimeUnit unit) {
        if (callback == null) return;
        callback.onResult(await(time, unit));
    }

    public abstract void cancel();

    public abstract boolean isCanceled();

    public abstract Status getStatus();

    /** Convenience for callers that only care whether the call succeeded. */
    public boolean isSuccess() {
        Status status = getStatus();
        return status != null && status.isSuccess();
    }
}
