package com.google.android.gms.location;

import com.google.android.gms.common.Status;

/** Result of a location-settings check. */
public class LocationSettingsResult {
    private final Status status;

    public LocationSettingsResult(Status status) {
        this.status = status == null ? Status.RESULT_SUCCESS : status;
    }

    public Status getStatus() {
        return status;
    }
}
