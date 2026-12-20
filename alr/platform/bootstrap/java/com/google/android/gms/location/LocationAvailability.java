package com.google.android.gms.location;

/**
 * Whether location is currently available and, if not, why.
 *
 * <p>ALR marks availability unavailable when the runtime has no
 * {@code LocationManager} or the app lacks location permission; it never
 * pretends a fix exists.
 */
public final class LocationAvailability {
    public static final String EXTRA_LOCATION_AVAILABILITY =
            "com.google.android.gms.location.EXTRA_LOCATION_AVAILABILITY";

    private final boolean available;
    private final int statusCode;

    private LocationAvailability(boolean available, int statusCode) {
        this.available = available;
        this.statusCode = statusCode;
    }

    public static LocationAvailability create(boolean available, int statusCode) {
        return new LocationAvailability(available, statusCode);
    }

    public static LocationAvailability extractLocationAvailability(
            android.content.Intent intent) {
        if (intent == null) return create(false, 0);
        return create(intent.getBooleanExtra(EXTRA_LOCATION_AVAILABILITY, false), 0);
    }

    public boolean isLocationAvailable() {
        return available;
    }

    public int getLocationStatus() {
        return statusCode;
    }
}
