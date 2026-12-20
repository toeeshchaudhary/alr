package com.google.android.gms.location;

import android.content.Context;

import com.google.android.gms.common.Status;
import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.Tasks;

/**
 * Location settings client.
 *
 * <p>ALR has no system location-settings activity to drive, so a check always
 * reports success. The Task shape is preserved so callers can attach the usual
 * listeners without branching.
 */
public class SettingsClient {
    public SettingsClient(Context context) {}

    public Task<LocationSettingsResult> checkLocationSettings(LocationSettingsRequest request) {
        return Tasks.forResult(new LocationSettingsResult(Status.RESULT_SUCCESS));
    }
}
