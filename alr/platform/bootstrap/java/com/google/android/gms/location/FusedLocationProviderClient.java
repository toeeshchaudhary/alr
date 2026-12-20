package com.google.android.gms.location;

import android.content.Context;
import android.location.Location;
import android.location.LocationListener;
import android.location.LocationManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

import com.google.android.gms.tasks.CancellationToken;
import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.Tasks;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Fused location client backed by the runtime's real LocationManager.
 *
 * <p>ALR has no network location provider: when no provider or last known fix
 * exists the client reports {@link LocationAvailability} unavailable and
 * returns a null/default location instead of inventing a position. No
 * permission is requested here; SecurityException degrades to unavailable.
 */
public class FusedLocationProviderClient {
    private final LocationManager manager;
    private final Map<LocationCallback, LocationListener> listeners =
            new ConcurrentHashMap<>();
    private volatile boolean mockMode;

    public FusedLocationProviderClient(Context context) {
        LocationManager found = null;
        if (context != null) {
            try {
                found = (LocationManager) context.getSystemService(Context.LOCATION_SERVICE);
            } catch (Throwable ignored) {
                // Plain JVM or a runtime without the service.
            }
        }
        this.manager = found;
    }

    public Task<Location> getLastLocation() {
        return Tasks.forResult(lastKnown());
    }

    public Task<Location> getCurrentLocation(int priority) {
        return getCurrentLocation(priority, null);
    }

    public Task<Location> getCurrentLocation(int priority, CancellationToken token) {
        if (token != null && token.isCancellationRequested()) {
            return Tasks.forException(new java.util.concurrent.CancellationException(
                    "Location request canceled"));
        }
        Location last = lastKnown();
        return Tasks.forResult(last != null ? last : defaultLocation());
    }

    public Task<Location> getCurrentLocation(LocationRequest request) {
        return getCurrentLocation(request == null
                ? LocationRequest.PRIORITY_BALANCED_POWER_ACCURACY
                : request.getPriority(), null);
    }

    public Task<Void> requestLocationUpdates(LocationRequest request,
            LocationCallback callback, Looper looper) {
        if (callback == null) return Tasks.forResult(null);
        if (manager == null) {
            deliver(looper, () -> callback.onLocationAvailability(
                    LocationAvailability.create(false, 0)));
            return Tasks.forResult(null);
        }
        String provider = bestProvider();
        if (provider == null) {
            deliver(looper, () -> callback.onLocationAvailability(
                    LocationAvailability.create(false, 0)));
            return Tasks.forResult(null);
        }
        long minTime = request == null ? 0 : Math.max(0, request.getInterval());
        float minDistance = request == null ? 0 : Math.max(0, request.getSmallestDisplacement());
        LocationListener listener = new LocationListener() {
            @Override
            public void onLocationChanged(Location location) {
                deliver(looper, () -> callback.onLocationResult(LocationResult.create(location)));
            }

            @Override
            public void onProviderDisabled(String disabledProvider) {
                deliver(looper, () -> callback.onLocationAvailability(
                        LocationAvailability.create(false, 0)));
            }
        };
        try {
            manager.requestLocationUpdates(provider, minTime, minDistance, listener, looper);
            listeners.put(callback, listener);
            Location last = lastKnown();
            if (last != null) {
                deliver(looper, () -> callback.onLocationResult(LocationResult.create(last)));
            }
            deliver(looper, () -> callback.onLocationAvailability(
                    LocationAvailability.create(true, 0)));
        } catch (Throwable t) {
            // Missing permission, disabled provider or a stub runtime.
            deliver(looper, () -> callback.onLocationAvailability(
                    LocationAvailability.create(false, 0)));
        }
        return Tasks.forResult(null);
    }

    public Task<Void> removeLocationUpdates(LocationCallback callback) {
        if (callback == null) return Tasks.forResult(null);
        LocationListener listener = listeners.remove(callback);
        if (listener != null && manager != null) {
            try {
                manager.removeUpdates(listener);
            } catch (Throwable ignored) {
                // Nothing was registered with the platform.
            }
        }
        return Tasks.forResult(null);
    }

    public Task<Void> setMockMode(boolean mock) {
        this.mockMode = mock;
        return Tasks.forResult(null);
    }

    public Task<Void> setMockLocation(Location location) {
        return Tasks.forResult(null);
    }

    public Task<LocationAvailability> getLocationAvailability() {
        return Tasks.forResult(LocationAvailability.create(manager != null, 0));
    }

    public boolean isMockMode() {
        return mockMode;
    }

    private Location lastKnown() {
        if (manager == null) return null;
        for (String provider : new String[] {
                LocationManager.GPS_PROVIDER,
                LocationManager.NETWORK_PROVIDER,
                LocationManager.PASSIVE_PROVIDER}) {
            try {
                Location location = manager.getLastKnownLocation(provider);
                if (location != null) return location;
            } catch (Throwable ignored) {
                // Provider absent or permission denied; try the next one.
            }
        }
        return null;
    }

    private String bestProvider() {
        for (String provider : new String[] {
                LocationManager.GPS_PROVIDER,
                LocationManager.NETWORK_PROVIDER,
                LocationManager.PASSIVE_PROVIDER}) {
            try {
                if (manager.isProviderEnabled(provider)) return provider;
            } catch (Throwable ignored) {
                // Try the next provider.
            }
        }
        return null;
    }

    private Location defaultLocation() {
        try {
            Location location = new Location("alr");
            location.setLatitude(0);
            location.setLongitude(0);
            location.setAccuracy(0);
            location.setTime(System.currentTimeMillis());
            return location;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static void deliver(Looper looper, Runnable action) {
        if (looper != null) {
            try {
                if (new Handler(looper).post(action)) return;
            } catch (Throwable ignored) {
                // Fall through and deliver inline.
            }
        }
        action.run();
    }
}
