package com.google.android.gms.common;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.IntentSender;

/**
 * Result of trying to connect to a Google API.
 *
 * <p>In ALR every API client is served in-process, so the ordinary result is
 * {@link #RESULT_SUCCESS}. The full constant set is kept because applications
 * switch on these values even when they never see them.
 */
public final class ConnectionResult {
    public static final int SUCCESS = 0;
    public static final int SERVICE_MISSING = 1;
    public static final int SERVICE_VERSION_UPDATE_REQUIRED = 2;
    public static final int SERVICE_DISABLED = 3;
    public static final int SIGN_IN_REQUIRED = 4;
    public static final int INVALID_ACCOUNT = 5;
    public static final int RESOLUTION_REQUIRED = 6;
    public static final int NETWORK_ERROR = 7;
    public static final int INTERNAL_ERROR = 8;
    public static final int SERVICE_INVALID = 9;
    public static final int DEVELOPER_ERROR = 10;
    public static final int LICENSE_CHECK_FAILED = 11;
    public static final int CANCELED = 13;
    public static final int TIMEOUT = 14;
    public static final int INTERRUPTED = 15;
    public static final int API_UNAVAILABLE = 16;
    public static final int SIGN_IN_FAILED = 17;
    public static final int SERVICE_UPDATING = 18;
    public static final int SERVICE_MISSING_PERMISSION = 19;
    public static final int RESTRICTED_PROFILE = 20;
    public static final int SERVICE_DISABLED_PERMANENTLY = 23;
    public static final int DRIVE_EXTERNAL_STORAGE_REQUIRED = 1500;
    public static final int UNKNOWN = -1;

    public static final ConnectionResult RESULT_SUCCESS = new ConnectionResult(SUCCESS);

    private final int errorCode;
    private final PendingIntent resolution;

    public ConnectionResult(int errorCode) {
        this(errorCode, null);
    }

    public ConnectionResult(int errorCode, PendingIntent resolution) {
        this.errorCode = errorCode;
        this.resolution = resolution;
    }

    public int getErrorCode() {
        return errorCode;
    }

    /** Short text for the code, matching the wording used in GMS logs. */
    public String getErrorMessage() {
        switch (errorCode) {
            case SUCCESS: return "Success";
            case SERVICE_MISSING: return "Google Play services is missing";
            case SERVICE_VERSION_UPDATE_REQUIRED: return "Google Play services needs to be updated";
            case SERVICE_DISABLED: return "Google Play services is disabled";
            case SIGN_IN_REQUIRED: return "Sign in required";
            case INVALID_ACCOUNT: return "Invalid account";
            case RESOLUTION_REQUIRED: return "Resolution required";
            case NETWORK_ERROR: return "Network error";
            case INTERNAL_ERROR: return "Internal error";
            case SERVICE_INVALID: return "Google Play services is invalid";
            case DEVELOPER_ERROR: return "Developer error";
            case LICENSE_CHECK_FAILED: return "License check failed";
            case CANCELED: return "Canceled";
            case TIMEOUT: return "Timeout";
            case INTERRUPTED: return "Interrupted";
            case API_UNAVAILABLE: return "API unavailable";
            case SIGN_IN_FAILED: return "Sign in failed";
            case SERVICE_UPDATING: return "Google Play services is updating";
            case SERVICE_MISSING_PERMISSION: return "Missing permission";
            case RESTRICTED_PROFILE: return "Restricted profile";
            case SERVICE_DISABLED_PERMANENTLY: return "Google Play services is permanently disabled";
            case UNKNOWN: return "Unknown";
            default: return "ConnectionResult{" + errorCode + "}";
        }
    }

    public boolean isSuccess() {
        return errorCode == SUCCESS;
    }

    public boolean hasResolution() {
        return resolution != null;
    }

    public PendingIntent getResolution() {
        return resolution;
    }

    /**
     * Asks the activity to resolve the error. ALR has no Play Store, so the
     * pending intent only exists for results an app constructed itself; the
     * method stays a no-op instead of throwing when there is nothing to show.
     */
    public void startResolutionForResult(Activity activity, int requestCode)
            throws IntentSender.SendIntentException {
        if (activity == null || resolution == null) return;
        activity.startIntentSenderForResult(resolution.getIntentSender(), requestCode, null, 0, 0, 0);
    }

    @Override
    public String toString() {
        return "ConnectionResult{statusCode=" + errorCode + ", resolution=" + resolution + "}";
    }
}
