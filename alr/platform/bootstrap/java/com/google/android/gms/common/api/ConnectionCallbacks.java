package com.google.android.gms.common.api;

import android.os.Bundle;

/** Connection lifecycle callbacks for a Google API client. */
public interface ConnectionCallbacks {
    int CAUSE_SERVICE_DISCONNECTED = 1;
    int CAUSE_NETWORK_LOST = 2;

    void onConnected(Bundle connectionHint);

    void onConnectionSuspended(int cause);
}
