package com.google.android.gms.common;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;

/**
 * Deprecated static facade kept for old callers.
 *
 * <p>It delegates to {@link GoogleApiAvailability} so there is one behaviour
 * to maintain. Methods that would launch Play Store UI degrade to the local
 * dialog or to a boolean "not handled".
 */
public final class GooglePlayServicesUtil {
    public static final int GOOGLE_PLAY_SERVICES_VERSION_CODE =
            GoogleApiAvailabilityLight.GOOGLE_PLAY_SERVICES_VERSION_CODE;

    private GooglePlayServicesUtil() {}

    public static int isGooglePlayServicesAvailable(Context context) {
        return CommonStatusCodes.SUCCESS;
    }

    public static int isGooglePlayServicesAvailable(Context context, int minApkVersion) {
        return CommonStatusCodes.SUCCESS;
    }

    public static int getGooglePlayServicesAvailabilityResultCode(Context context) {
        return CommonStatusCodes.SUCCESS;
    }

    public static boolean isUserRecoverableError(int errorCode) {
        return GoogleApiAvailability.getInstance().isUserResolvableError(errorCode);
    }

    public static String getErrorString(int errorCode) {
        return GoogleApiAvailability.getInstance().getErrorString(errorCode);
    }

    public static Dialog getErrorDialog(int errorCode, Activity activity, int requestCode) {
        return GoogleApiAvailability.getInstance().getErrorDialog(activity, errorCode, requestCode);
    }

    public static boolean showErrorDialogFragment(int errorCode, Activity activity,
            int requestCode) {
        return GoogleApiAvailability.getInstance()
                .showErrorDialogFragment(activity, errorCode, requestCode);
    }

    public static void showErrorNotification(int errorCode, Context context) {
        GoogleApiAvailability.getInstance().showErrorNotification(context, errorCode);
    }
}
