package com.google.android.gms.tasks;

/**
 * Creates a {@link Task} whose result is supplied by the caller.
 *
 * <p>Used for local work that has no remote counterpart, e.g. a synthetic
 * location lookup in ALR.
 */
public class TaskCompletionSource<T> {
    private final Task<T> task = new Task<>();

    public TaskCompletionSource() {}

    public Task<T> getTask() {
        return task;
    }

    public void setResult(T result) {
        task.setResultInternal(result);
    }

    public void setException(Exception exception) {
        task.setExceptionInternal(exception);
    }

    public boolean trySetResult(T result) {
        return task.trySetResultInternal(result);
    }

    public boolean trySetException(Exception exception) {
        return task.trySetExceptionInternal(exception);
    }
}
