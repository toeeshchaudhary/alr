package com.google.android.gms.tasks;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import java.util.concurrent.TimeUnit;

/**
 * Static helpers to create and combine {@link Task}s.
 *
 * <p>All work is local. Combinators complete when their inputs complete; no
 * timeout hides unfinished work, and no network call is made.
 */
public final class Tasks {
    /**
     * Combinators complete on the thread that completes their last input.
     * Posting their bookkeeping to the main looper would deadlock a caller
     * that is blocking in {@link #await(Task)} on the main thread.
     */
    private static final Executor INLINE = Runnable::run;

    private Tasks() {}

    public static <T> Task<T> forResult(T result) {
        TaskCompletionSource<T> source = new TaskCompletionSource<>();
        source.setResult(result);
        return source.getTask();
    }

    public static <T> Task<T> forException(Exception exception) {
        TaskCompletionSource<T> source = new TaskCompletionSource<>();
        source.setException(exception);
        return source.getTask();
    }

    public static <T> Task<T> call(Callable<T> callable) {
        return call(command -> command.run(), callable);
    }

    public static <T> Task<T> call(Executor executor, final Callable<T> callable) {
        final TaskCompletionSource<T> source = new TaskCompletionSource<>();
        Executor target = executor;
        if (target == null) target = Runnable::run;
        target.execute(() -> {
            try {
                source.setResult(callable.call());
            } catch (Exception e) {
                source.setException(e);
            }
        });
        return source.getTask();
    }

    public static Task<Void> whenAll(Collection<? extends Task<?>> tasks) {
        final TaskCompletionSource<Void> source = new TaskCompletionSource<>();
        if (tasks == null || tasks.isEmpty()) {
            source.setResult(null);
            return source.getTask();
        }
        final int[] remaining = { tasks.size() };
        final boolean[] failed = { false };
        for (Task<?> task : tasks) {
            final Task<?> input = task == null ? Tasks.<Object>forResult(null) : task;
            input.addOnCompleteListener(INLINE, completed -> {
                Exception failure = null;
                boolean succeeded = false;
                synchronized (remaining) {
                    if (failed[0]) return;
                    if (!completed.isSuccessful()) {
                        failed[0] = true;
                        failure = exceptionOf(completed);
                    } else if (--remaining[0] == 0) {
                        succeeded = true;
                    }
                }
                // Complete outside the lock: listeners may re-enter Tasks.
                if (failure != null) source.setException(failure);
                else if (succeeded) source.setResult(null);
            });
        }
        return source.getTask();
    }

    public static Task<List<Task<?>>> whenAllComplete(Task<?>... tasks) {
        return whenAllComplete(tasks == null
                ? Collections.<Task<?>>emptyList() : Arrays.asList(tasks));
    }

    public static Task<List<Task<?>>> whenAllComplete(Collection<? extends Task<?>> tasks) {
        final TaskCompletionSource<List<Task<?>>> source = new TaskCompletionSource<>();
        if (tasks == null || tasks.isEmpty()) {
            source.setResult(new ArrayList<Task<?>>());
            return source.getTask();
        }
        final List<Task<?>> inputs = new ArrayList<>(tasks);
        final List<Task<?>> results =
                new ArrayList<>(Collections.nCopies(inputs.size(), (Task<?>) null));
        final int[] remaining = { inputs.size() };
        for (int i = 0; i < inputs.size(); i++) {
            final int index = i;
            Task<?> task = inputs.get(i);
            final Task<?> input = task == null ? Tasks.<Object>forResult(null) : task;
            input.addOnCompleteListener(INLINE, completed -> {
                List<Task<?>> finished = null;
                synchronized (remaining) {
                    results.set(index, completed);
                    if (--remaining[0] == 0) finished = new ArrayList<>(results);
                }
                if (finished != null) source.setResult(finished);
            });
        }
        return source.getTask();
    }

    public static Task<List<?>> whenAllSuccess(Task<?>... tasks) {
        return whenAllSuccess(tasks == null
                ? Collections.<Task<?>>emptyList() : Arrays.asList(tasks));
    }

    public static Task<List<?>> whenAllSuccess(Collection<? extends Task<?>> tasks) {
        final TaskCompletionSource<List<?>> source = new TaskCompletionSource<>();
        if (tasks == null || tasks.isEmpty()) {
            source.setResult(new ArrayList<Object>());
            return source.getTask();
        }
        final List<Task<?>> inputs = new ArrayList<>(tasks);
        final List<Object> results = new ArrayList<>(Collections.nCopies(inputs.size(), null));
        final int[] remaining = { inputs.size() };
        final boolean[] failed = { false };
        for (int i = 0; i < inputs.size(); i++) {
            final int index = i;
            Task<?> task = inputs.get(i);
            final Task<?> input = task == null ? Tasks.<Object>forResult(null) : task;
            input.addOnCompleteListener(INLINE, completed -> {
                Exception failure = null;
                List<Object> finished = null;
                synchronized (remaining) {
                    if (failed[0]) return;
                    if (!completed.isSuccessful()) {
                        failed[0] = true;
                        failure = exceptionOf(completed);
                    } else {
                        results.set(index, completed.getResult());
                        if (--remaining[0] == 0) finished = new ArrayList<>(results);
                    }
                }
                if (failure != null) source.setException(failure);
                else if (finished != null) source.setResult(finished);
            });
        }
        return source.getTask();
    }

    public static <T> T await(Task<T> task) throws ExecutionException, InterruptedException {
        task.waitForCompletion();
        if (task.isSuccessful()) return task.getResult();
        throw new ExecutionException(task.getException());
    }

    public static <T> boolean await(Task<T> task, long timeout, TimeUnit unit)
            throws ExecutionException, InterruptedException {
        if (!task.waitForCompletion(unit.toMillis(timeout))) return false;
        if (task.isSuccessful()) return true;
        throw new ExecutionException(task.getException());
    }

    public static <T> T awaitUninterruptedly(Task<T> task) {
        boolean interrupted = false;
        while (true) {
            try {
                task.waitForCompletion();
                break;
            } catch (InterruptedException e) {
                interrupted = true;
            }
        }
        if (interrupted) Thread.currentThread().interrupt();
        if (task.isSuccessful()) return task.getResult();
        throw new IllegalStateException("Task failed", task.getException());
    }

    /** Convenience accessor used by callers that only want the failure cause. */
    public static Exception getException(Task<?> task) {
        return task == null ? null : task.getException();
    }

    private static Exception exceptionOf(Task<?> task) {
        Exception exception = task.getException();
        return exception != null ? exception : new IllegalStateException("Task failed");
    }
}
