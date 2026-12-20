package com.google.android.gms.common.api;

import com.google.android.gms.common.ConnectionResult;

/** Callback for a failed client connection. */
public interface OnConnectionFailedListener {
    void onConnectionFailed(ConnectionResult result);
}
