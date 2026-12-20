package com.google.android.gms.common;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.Dialog;
import android.content.Context;
import android.content.DialogInterface;
import android.util.Log;

/**
 * Availability and error-UI entry point.
 *
 * <p>ALR's provider is local, so availability is always {@code SUCCESS}.
 * Error dialogs are still implemented for callers that pass an arbitrary
 * code: they show the same message string and never crash headless.
 */
public class GoogleApiAvailability extends GoogleApiAvailabilityLight {
    private static final String TAG = "GoogleApiAvailability";
    private static final GoogleApiAvailability INSTANCE = new GoogleApiAvailability();

    public static GoogleApiAvailability getInstance() {
        return INSTANCE;
    }

    public boolean showErrorDialogFragment(Activity activity, int errorCode, int requestCode) {
        return showErrorDialogFragment(activity, errorCode, requestCode, null);
    }

    public boolean showErrorDialogFragment(Activity activity, int errorCode, int requestCode,
            DialogInterface.OnCancelListener cancelListener) {
        if (activity == null || errorCode == CommonStatusCodes.SUCCESS || activity.isFinishing()) {
            return false;
        }
        Dialog dialog = getErrorDialog(activity, errorCode, requestCode);
        if (dialog == null) return false;
        if (cancelListener != null) dialog.setOnCancelListener(cancelListener);
        try {
            dialog.show();
            return true;
        } catch (Throwable t) {
            // A headless or torn-down activity must not turn an error report
            // into a crash; the caller can still log the code.
            Log.w(TAG, "could not show error dialog", t);
            return false;
        }
    }

    public Dialog getErrorDialog(Activity activity, int errorCode, int requestCode) {
        if (activity == null) return null;
        try {
            return new AlertDialog.Builder(activity)
                    .setTitle("Google Play services")
                    .setMessage(getErrorString(errorCode))
                    .setPositiveButton("OK", (dialog, which) -> dialog.dismiss())
                    .create();
        } catch (Throwable t) {
            // Headless/test activity or a stub runtime: no dialog is better than a crash.
            Log.w(TAG, "could not create error dialog", t);
            return null;
        }
    }

    public void showErrorNotification(Context context, int errorCode) {
        if (context == null || errorCode == CommonStatusCodes.SUCCESS) return;
        // No notification channel is created in the mini runtime, and posting
        // is only cosmetic here; keep the call safe and observable in logs.
        Log.w(TAG, "Google Play services error " + errorCode + ": " + getErrorString(errorCode));
    }
}
