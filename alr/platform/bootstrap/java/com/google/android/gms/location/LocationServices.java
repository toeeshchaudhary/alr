package com.google.android.gms.location;

import android.content.Context;

import com.google.android.gms.common.api.Api;

/**
 * Entry point for location clients.
 *
 * <p>Clients are thin local objects over the mini runtime's LocationManager;
 * no binder or Play services APK is involved.
 */
public final class LocationServices {
    public static final Api<Api.ApiOptions.NoOptions> API =
            new Api<Api.ApiOptions.NoOptions>("location") {};

    private LocationServices() {}

    public static FusedLocationProviderClient getFusedLocationProviderClient(Context context) {
        return new FusedLocationProviderClient(context);
    }

    public static SettingsClient getSettingsClient(Context context) {
        return new SettingsClient(context);
    }

    public static ActivityRecognitionClient getActivityRecognitionClient(Context context) {
        return new ActivityRecognitionClient(context);
    }
}
