package com.google.android.gms.common;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.IntentSender;

import com.google.android.gms.common.api.Result;

/**
 * A result code plus optional message and resolution.
 *
 * <p>ALR keeps the same shape as GMS so code such as
 * {@code result.getStatus().isSuccess()} and {@code getStatusCode()} behaves
 * identically; only the remote resolution step has nowhere to go.
 */
public class Status implements Result {
    public static final Status RESULT_SUCCESS = new Status(CommonStatusCodes.SUCCESS);
    public static final Status RESULT_CANCELED = new Status(CommonStatusCodes.CANCELED);
    public static final Status RESULT_INTERNAL_ERROR = new Status(CommonStatusCodes.INTERNAL_ERROR);
    public static final Status RESULT_INTERRUPTED = new Status(CommonStatusCodes.INTERRUPTED);
    public static final Status RESULT_TIMEOUT = new Status(CommonStatusCodes.TIMEOUT);

    private final int statusCode;
    private final String statusMessage;
    private final PendingIntent resolution;

    public Status(int statusCode) {
        this(statusCode, null, null);
    }

    public Status(int statusCode, String statusMessage) {
        this(statusCode, statusMessage, null);
    }

    public Status(int statusCode, String statusMessage, PendingIntent resolution) {
        this.statusCode = statusCode;
        this.statusMessage = statusMessage;
        this.resolution = resolution;
    }

    @Override
    public Status getStatus() {
        return this;
    }

    public int getStatusCode() {
        return statusCode;
    }

    public String getStatusMessage() {
        return statusMessage;
    }

    public boolean hasResolution() {
        return resolution != null;
    }

    public PendingIntent getResolution() {
        return resolution;
    }

    public boolean isSuccess() {
        return statusCode <= 0;
    }

    public boolean isCanceled() {
        return statusCode == CommonStatusCodes.CANCELED;
    }

    public boolean isInterrupted() {
        return statusCode == CommonStatusCodes.INTERRUPTED;
    }

    public void startResolutionForResult(Activity activity, int requestCode)
            throws IntentSender.SendIntentException {
        if (activity == null || resolution == null) return;
        activity.startIntentSenderForResult(resolution.getIntentSender(), requestCode, null, 0, 0, 0);
    }

    @Override
    public String toString() {
        return "Status{statusCode=" + statusCode
                + ", resolution=" + resolution
                + (statusMessage == null ? "" : ", statusMessage=" + statusMessage) + "}";
    }
}
