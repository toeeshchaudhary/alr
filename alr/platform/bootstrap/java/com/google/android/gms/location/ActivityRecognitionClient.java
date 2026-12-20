package com.google.android.gms.location;

import android.app.PendingIntent;
import android.content.Context;

import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.Tasks;

/**
 * Activity recognition client.
 *
 * <p>There is no activity-recognition service in the mini runtime. Registering
 * updates succeeds locally but never delivers anything, which is the honest
 * behaviour: callers see no activity events rather than fabricated ones.
 */
public class ActivityRecognitionClient {
    public ActivityRecognitionClient(Context context) {}

    public Task<Void> requestActivityUpdates(long detectionIntervalMillis,
            PendingIntent callbackIntent) {
        return Tasks.forResult(null);
    }

    public Task<Void> removeActivityUpdates(PendingIntent callbackIntent) {
        return Tasks.forResult(null);
    }
}
