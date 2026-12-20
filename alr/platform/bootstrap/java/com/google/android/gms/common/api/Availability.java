package com.google.android.gms.common.api;

import com.google.android.gms.common.Status;

/**
 * Something whose availability can be queried, e.g. a location provider.
 */
public interface Availability {
    boolean isAvailable();

    Status getStatus();
}
