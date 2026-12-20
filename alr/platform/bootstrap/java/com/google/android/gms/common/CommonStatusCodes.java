package com.google.android.gms.common;

/**
 * Status codes shared by the Google APIs.
 *
 * <p>ALR's provider is a local implementation: the numeric values mirror the
 * public GMS constants so that applications compiled against GMS compare
 * against the same numbers, but no remote service is involved.
 */
public final class CommonStatusCodes {
    public static final int SUCCESS = 0;
    public static final int SUCCESS_CACHE = -1;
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
    public static final int ERROR = 13;
    public static final int INTERRUPTED = 14;
    public static final int TIMEOUT = 15;
    public static final int CANCELED = 16;
    public static final int API_NOT_CONNECTED = 17;
    public static final int DEAD_CLIENT = 18;
    public static final int REMOTE_EXCEPTION = 19;
    public static final int RESTRICTED_PROFILE = 20;

    private CommonStatusCodes() {}

    /** Human readable name for a status code; unknown codes keep their number. */
    public static String getStatusCodeString(int statusCode) {
        switch (statusCode) {
            case SUCCESS: return "SUCCESS";
            case SUCCESS_CACHE: return "SUCCESS_CACHE";
            case SERVICE_MISSING: return "SERVICE_MISSING";
            case SERVICE_VERSION_UPDATE_REQUIRED: return "SERVICE_VERSION_UPDATE_REQUIRED";
            case SERVICE_DISABLED: return "SERVICE_DISABLED";
            case SIGN_IN_REQUIRED: return "SIGN_IN_REQUIRED";
            case INVALID_ACCOUNT: return "INVALID_ACCOUNT";
            case RESOLUTION_REQUIRED: return "RESOLUTION_REQUIRED";
            case NETWORK_ERROR: return "NETWORK_ERROR";
            case INTERNAL_ERROR: return "INTERNAL_ERROR";
            case SERVICE_INVALID: return "SERVICE_INVALID";
            case DEVELOPER_ERROR: return "DEVELOPER_ERROR";
            case LICENSE_CHECK_FAILED: return "LICENSE_CHECK_FAILED";
            case ERROR: return "ERROR";
            case INTERRUPTED: return "INTERRUPTED";
            case TIMEOUT: return "TIMEOUT";
            case CANCELED: return "CANCELED";
            case API_NOT_CONNECTED: return "API_NOT_CONNECTED";
            case DEAD_CLIENT: return "DEAD_CLIENT";
            case REMOTE_EXCEPTION: return "REMOTE_EXCEPTION";
            case RESTRICTED_PROFILE: return "RESTRICTED_PROFILE";
            default: return "unknown status code: " + statusCode;
        }
    }
}
