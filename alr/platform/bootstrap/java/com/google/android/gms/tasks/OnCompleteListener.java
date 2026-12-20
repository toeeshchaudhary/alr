package com.google.android.gms.tasks;

/** Called for both successful and failed completion. */
public interface OnCompleteListener<TResult> {
    void onComplete(Task<TResult> task);
}
