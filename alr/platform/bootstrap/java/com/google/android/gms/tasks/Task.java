package com.google.android.gms.tasks;

import android.app.Activity;
import android.os.Handler;
import android.os.Looper;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Executor;

/**
 * A result that may complete later.
 *
 * <p>ALR's provider never waits on a network, but tasks are still the public
 * shape used by location and auth facades. Listeners registered after
 * completion run immediately on their executor. The default executor posts to
 * the Android main looper when one exists and runs inline on a plain JVM.
 */
public class Task<T> {
    private static final Executor DEFAULT_EXECUTOR = command -> {
        try {
            Handler main = new Handler(Looper.getMainLooper());
            if (main.post(command)) return;
        } catch (Throwable ignored) {
            // No looper (JVM unit test) or a quitting looper: inline is safe.
        }
        command.run();
    };

    private final Object lock = new Object();
    private final List<Dispatch> pending = new ArrayList<>();
    private boolean complete;
    private boolean successful;
    private T result;
    private Exception exception;

    Task() {}

    private static final class Dispatch {
        final Executor executor;
        final Runnable action;

        Dispatch(Executor executor, Runnable action) {
            this.executor = executor;
            this.action = action;
        }
    }

    private Task<T> addDispatch(Executor executor, Runnable action) {
        Executor target = executor == null ? DEFAULT_EXECUTOR : executor;
        synchronized (lock) {
            if (!complete) {
                pending.add(new Dispatch(target, action));
                return this;
            }
        }
        target.execute(action);
        return this;
    }

    public Task<T> addOnSuccessListener(OnSuccessListener<? super T> listener) {
        return addOnSuccessListener(DEFAULT_EXECUTOR, listener);
    }

    public Task<T> addOnSuccessListener(Executor executor,
            OnSuccessListener<? super T> listener) {
        if (listener == null) return this;
        return addDispatch(executor, () -> {
            if (isSuccessful()) listener.onSuccess(getResult());
        });
    }

    public Task<T> addOnSuccessListener(Activity activity,
            OnSuccessListener<? super T> listener) {
        return addOnSuccessListener(listener);
    }

    public Task<T> addOnFailureListener(OnFailureListener listener) {
        return addOnFailureListener(DEFAULT_EXECUTOR, listener);
    }

    public Task<T> addOnFailureListener(Executor executor, OnFailureListener listener) {
        if (listener == null) return this;
        return addDispatch(executor, () -> {
            if (!isSuccessful()) listener.onFailure(getException());
        });
    }

    public Task<T> addOnFailureListener(Activity activity, OnFailureListener listener) {
        return addOnFailureListener(listener);
    }

    public Task<T> addOnCompleteListener(OnCompleteListener<T> listener) {
        return addOnCompleteListener(DEFAULT_EXECUTOR, listener);
    }

    public Task<T> addOnCompleteListener(Executor executor, OnCompleteListener<T> listener) {
        if (listener == null) return this;
        return addDispatch(executor, () -> listener.onComplete(this));
    }

    public Task<T> addOnCompleteListener(Activity activity, OnCompleteListener<T> listener) {
        return addOnCompleteListener(listener);
    }

    public boolean isComplete() {
        synchronized (lock) {
            return complete;
        }
    }

    public boolean isSuccessful() {
        synchronized (lock) {
            return complete && successful;
        }
    }

    public T getResult() {
        synchronized (lock) {
            if (!complete) throw new IllegalStateException("Task is not yet complete");
            if (!successful) throw new IllegalStateException("Task failed", exception);
            return result;
        }
    }

    public <X extends Throwable> T getResult(Class<X> exceptionType) throws X {
        if (exceptionType == null) return getResult();
        synchronized (lock) {
            if (!complete) throw new IllegalStateException("Task is not yet complete");
            if (!successful && exceptionType.isInstance(exception)) {
                throw exceptionType.cast(exception);
            }
        }
        return getResult();
    }

    public Exception getException() {
        synchronized (lock) {
            return successful ? null : exception;
        }
    }

    private boolean tryComplete(boolean ok, T value, Exception error) {
        List<Dispatch> toRun;
        synchronized (lock) {
            if (complete) return false;
            complete = true;
            successful = ok;
            result = value;
            exception = error;
            toRun = new ArrayList<>(pending);
            pending.clear();
            lock.notifyAll();
        }
        for (Dispatch dispatch : toRun) {
            dispatch.executor.execute(dispatch.action);
        }
        return true;
    }

    void setResultInternal(T value) {
        if (!tryComplete(true, value, null)) {
            throw new IllegalStateException("Task is already complete");
        }
    }

    boolean trySetResultInternal(T value) {
        return tryComplete(true, value, null);
    }

    void setExceptionInternal(Exception error) {
        if (!tryComplete(false, null, error)) {
            throw new IllegalStateException("Task is already complete");
        }
    }

    boolean trySetExceptionInternal(Exception error) {
        return tryComplete(false, null, error == null ? new Exception("Task failed") : error);
    }

    void waitForCompletion() throws InterruptedException {
        synchronized (lock) {
            while (!complete) lock.wait();
        }
    }

    boolean waitForCompletion(long timeoutMillis) throws InterruptedException {
        synchronized (lock) {
            long deadline = System.currentTimeMillis() + Math.max(0, timeoutMillis);
            while (!complete) {
                long left = deadline - System.currentTimeMillis();
                if (left <= 0) return false;
                lock.wait(left);
            }
            return true;
        }
    }
}
