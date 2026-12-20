package com.google.android.gms.common;

/**
 * Checked exception carrying a {@link Status}. GMS uses it for API failures
 * that are not expressed as a {@code PendingResult}.
 */
public class ApiException extends Exception {
    private final Status status;

    public ApiException(Status status) {
        super(status == null ? null : status.getStatusMessage());
        this.status = status;
    }

    public ApiException(int statusCode) {
        this(new Status(statusCode));
    }

    public Status getStatus() {
        return status;
    }

    public int getStatusCode() {
        return status == null ? CommonStatusCodes.INTERNAL_ERROR : status.getStatusCode();
    }

    public String getStatusMessage() {
        return status == null ? null : status.getStatusMessage();
    }

    public boolean isSuccess() {
        return status != null && status.isSuccess();
    }
}
