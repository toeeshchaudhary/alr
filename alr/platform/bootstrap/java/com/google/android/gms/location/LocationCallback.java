package com.google.android.gms.location;

/**
 * Receives location updates.
 *
 * <p>Methods are concrete no-ops so a caller can override only the callback it
 * cares about, as with GMS.
 */
public abstract class LocationCallback {
    public void onLocationResult(LocationResult locationResult) {}

    public void onLocationAvailability(LocationAvailability locationAvailability) {}
}
