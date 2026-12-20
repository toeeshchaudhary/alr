package com.google.android.gms.location;

import android.location.Location;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Zero or more locations delivered together.
 *
 * <p>Not Parcelable: ALR only produces results in-process. {@link #extractResult}
 * understands the list extra ALR itself would put in an Intent.
 */
public final class LocationResult {
    public static final String EXTRA_LOCATIONS =
            "com.google.android.gms.location.EXTRA_LOCATIONS";

    private final List<Location> locations;

    private LocationResult(List<Location> locations) {
        this.locations = locations;
    }

    public static LocationResult create(Location location) {
        List<Location> list = new ArrayList<>(1);
        if (location != null) list.add(location);
        return new LocationResult(list);
    }

    public static LocationResult create(List<Location> locations) {
        List<Location> copy = locations == null
                ? new ArrayList<Location>() : new ArrayList<>(locations);
        return new LocationResult(copy);
    }

    public static LocationResult extractResult(android.content.Intent intent) {
        if (intent == null) return create((List<Location>) null);
        ArrayList<Location> locations =
                intent.getParcelableArrayListExtra(EXTRA_LOCATIONS);
        return create(locations);
    }

    public Location getLastLocation() {
        return locations.isEmpty() ? null : locations.get(locations.size() - 1);
    }

    public List<Location> getLocations() {
        return Collections.unmodifiableList(locations);
    }
}
