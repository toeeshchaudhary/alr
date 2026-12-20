package com.google.android.gms.common.api;

import com.google.android.gms.common.Status;

/** Base interface of every asynchronous GMS result. */
public interface Result {
    Status getStatus();
}
