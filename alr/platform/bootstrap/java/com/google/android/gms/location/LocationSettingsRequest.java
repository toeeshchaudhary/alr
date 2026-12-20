package com.google.android.gms.location;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Requests whose settings should be validated. */
public final class LocationSettingsRequest {
    private final List<LocationRequest> requests;
    private final boolean alwaysShow;

    private LocationSettingsRequest(Builder builder) {
        this.requests = Collections.unmodifiableList(new ArrayList<>(builder.requests));
        this.alwaysShow = builder.alwaysShow;
    }

    public List<LocationRequest> getLocationRequests() {
        return requests;
    }

    public boolean getAlwaysShow() {
        return alwaysShow;
    }

    /** Builder used by current clients. */
    public static final class Builder {
        private final List<LocationRequest> requests = new ArrayList<>();
        private boolean alwaysShow;

        public Builder addLocationRequest(LocationRequest request) {
            if (request != null) requests.add(request);
            return this;
        }

        public Builder addAllLocationRequests(java.util.Collection<LocationRequest> requests) {
            if (requests != null) {
                for (LocationRequest request : requests) addLocationRequest(request);
            }
            return this;
        }

        public Builder setAlwaysShow(boolean alwaysShow) {
            this.alwaysShow = alwaysShow;
            return this;
        }

        public LocationSettingsRequest build() {
            return new LocationSettingsRequest(this);
        }
    }
}
