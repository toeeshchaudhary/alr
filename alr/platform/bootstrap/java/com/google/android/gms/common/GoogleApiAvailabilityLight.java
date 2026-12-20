package com.google.android.gms.common;

import android.content.Context;

/**
 * Lightweight availability check.
 *
 * <p>ALR ships its own GMS-compatible classes, so Play services is always
 * "available": there is no APK to be missing, disabled or outdated. The class
 * and constant names are kept because many libraries call them directly.
 */
public class GoogleApiAvailabilityLight {
    public static final int GOOGLE_PLAY_SERVICES_VERSION_CODE = 240000000;

    private static final GoogleApiAvailabilityLight INSTANCE = new GoogleApiAvailabilityLight();

    public static GoogleApiAvailabilityLight getInstance() {
        return INSTANCE;
    }

    public int isGooglePlayServicesAvailable(Context context) {
        return CommonStatusCodes.SUCCESS;
    }

    public int isGooglePlayServicesAvailable(Context context, int minApkVersion) {
        return CommonStatusCodes.SUCCESS;
    }

    /**
     * Whether GMS would offer UI for this error. We keep the canonical set so
     * apps that pre-check a stored error code still get a sensible answer.
     */
    public boolean isUserResolvableError(int errorCode) {
        switch (errorCode) {
            case ConnectionResult.SERVICE_MISSING:
            case ConnectionResult.SERVICE_VERSION_UPDATE_REQUIRED:
            case ConnectionResult.SERVICE_DISABLED:
            case ConnectionResult.SERVICE_INVALID:
            case ConnectionResult.SERVICE_UPDATING:
                return true;
            default:
                return false;
        }
    }

    public String getErrorString(int errorCode) {
        switch (errorCode) {
            case CommonStatusCodes.SUCCESS:
                return "Success";
            case CommonStatusCodes.SERVICE_MISSING:
                return "Google Play services is missing";
            case CommonStatusCodes.SERVICE_VERSION_UPDATE_REQUIRED:
                return "Google Play services needs to be updated";
            case CommonStatusCodes.SERVICE_DISABLED:
                return "Google Play services is disabled";
            case CommonStatusCodes.SIGN_IN_REQUIRED:
                return "Sign in required";
            case CommonStatusCodes.INVALID_ACCOUNT:
                return "Invalid account";
            case CommonStatusCodes.RESOLUTION_REQUIRED:
                return "Resolution required";
            case CommonStatusCodes.NETWORK_ERROR:
                return "Network error";
            case CommonStatusCodes.INTERNAL_ERROR:
                return "Internal error";
            case CommonStatusCodes.SERVICE_INVALID:
                return "Google Play services is invalid";
            case CommonStatusCodes.DEVELOPER_ERROR:
                return "Developer error";
            case CommonStatusCodes.CANCELED:
                return "Canceled";
            case CommonStatusCodes.TIMEOUT:
                return "Timeout";
            case CommonStatusCodes.API_NOT_CONNECTED:
                return "API not connected";
            default:
                return CommonStatusCodes.getStatusCodeString(errorCode);
        }
    }

    public int getApkVersion(Context context) {
        return GOOGLE_PLAY_SERVICES_VERSION_CODE;
    }
}
