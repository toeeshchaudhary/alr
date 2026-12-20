package com.google.android.gms.common.api;

/** Receives the eventual result of a {@link PendingResult}. */
public interface ResultCallback<R extends Result> {
    void onResult(R result);
}
