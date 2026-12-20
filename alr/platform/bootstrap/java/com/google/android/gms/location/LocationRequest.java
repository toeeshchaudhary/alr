package com.google.android.gms.location;

/**
 * Desired location parameters.
 *
 * <p>Both the older mutating setters and the newer {@link Builder} are
 * provided, because applications compiled against different GMS versions use
 * either shape. Values are only consumed by ALR's local
 * {@code FusedLocationProviderClient}; nothing is sent to a server.
 */
public final class LocationRequest {
    public static final int PRIORITY_HIGH_ACCURACY = 100;
    public static final int PRIORITY_BALANCED_POWER_ACCURACY = 102;
    public static final int PRIORITY_LOW_POWER = 104;
    public static final int PRIORITY_NO_POWER = 105;

    private long interval = 3600000L;
    private long fastestInterval = 600000L;
    private long maxWaitTime = 0L;
    private int priority = PRIORITY_BALANCED_POWER_ACCURACY;
    private float smallestDisplacement = 0f;
    private int numUpdates = Integer.MAX_VALUE;
    private long expirationDuration = Long.MAX_VALUE;
    private boolean waitForAccurateLocation;

    public LocationRequest() {}

    public static LocationRequest create() {
        return new LocationRequest();
    }

    public LocationRequest setInterval(long millis) {
        interval = Math.max(0, millis);
        return this;
    }

    public LocationRequest setFastestInterval(long millis) {
        fastestInterval = Math.max(0, millis);
        return this;
    }

    public LocationRequest setPriority(int priority) {
        this.priority = priority;
        return this;
    }

    public LocationRequest setSmallestDisplacement(float meters) {
        smallestDisplacement = Math.max(0, meters);
        return this;
    }

    public LocationRequest setMaxWaitTime(long millis) {
        maxWaitTime = Math.max(0, millis);
        return this;
    }

    public LocationRequest setNumUpdates(int updates) {
        numUpdates = updates;
        return this;
    }

    public LocationRequest setExpirationDuration(long millis) {
        expirationDuration = millis;
        return this;
    }

    public LocationRequest setWaitForAccurateLocation(boolean wait) {
        waitForAccurateLocation = wait;
        return this;
    }

    public long getInterval() {
        return interval;
    }

    public long getFastestInterval() {
        return fastestInterval;
    }

    public long getMaxWaitTime() {
        return maxWaitTime;
    }

    public int getPriority() {
        return priority;
    }

    public float getSmallestDisplacement() {
        return smallestDisplacement;
    }

    public int getNumUpdates() {
        return numUpdates;
    }

    public long getExpirationDuration() {
        return expirationDuration;
    }

    public boolean getWaitForAccurateLocation() {
        return waitForAccurateLocation;
    }

    LocationRequest copy() {
        LocationRequest copy = new LocationRequest();
        copy.interval = interval;
        copy.fastestInterval = fastestInterval;
        copy.maxWaitTime = maxWaitTime;
        copy.priority = priority;
        copy.smallestDisplacement = smallestDisplacement;
        copy.numUpdates = numUpdates;
        copy.expirationDuration = expirationDuration;
        copy.waitForAccurateLocation = waitForAccurateLocation;
        return copy;
    }

    /** Builder form used by current GMS clients. */
    public static final class Builder {
        private final LocationRequest request;

        public Builder() {
            request = new LocationRequest();
        }

        public Builder(long intervalMillis) {
            this();
            request.setInterval(intervalMillis);
        }

        public Builder(int priority) {
            this();
            request.setPriority(priority);
        }

        public Builder(int priority, long intervalMillis) {
            this(intervalMillis);
            request.setPriority(priority);
        }

        public Builder(LocationRequest request) {
            this.request = request == null ? new LocationRequest() : request.copy();
        }

        public Builder setInterval(long millis) {
            request.setInterval(millis);
            return this;
        }

        public Builder setFastestInterval(long millis) {
            request.setFastestInterval(millis);
            return this;
        }

        /** Newer name for {@link #setFastestInterval(long)}. */
        public Builder setMinUpdateIntervalMillis(long millis) {
            return setFastestInterval(millis);
        }

        /** Newer name for {@link #setMaxWaitTime(long)}. */
        public Builder setMaxUpdateDelayMillis(long millis) {
            return setMaxWaitTime(millis);
        }

        /** Newer name for {@link #setSmallestDisplacement(float)}. */
        public Builder setMinUpdateDistanceMeters(float meters) {
            return setSmallestDisplacement(meters);
        }

        public Builder setPriority(int priority) {
            request.setPriority(priority);
            return this;
        }

        public Builder setSmallestDisplacement(float meters) {
            request.setSmallestDisplacement(meters);
            return this;
        }

        public Builder setMaxWaitTime(long millis) {
            request.setMaxWaitTime(millis);
            return this;
        }

        public Builder setNumUpdates(int updates) {
            request.setNumUpdates(updates);
            return this;
        }

        public Builder setExpirationDuration(long millis) {
            request.setExpirationDuration(millis);
            return this;
        }

        public Builder setWaitForAccurateLocation(boolean wait) {
            request.setWaitForAccurateLocation(wait);
            return this;
        }

        public LocationRequest build() {
            return request.copy();
        }
    }
}
