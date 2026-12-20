package com.google.android.gms.auth.api.signin;

import com.google.android.gms.common.Status;

/** Result of a sign-in attempt. */
public class GoogleSignInResult {
    private final GoogleSignInAccount account;
    private final Status status;

    public GoogleSignInResult(GoogleSignInAccount account, Status status) {
        this.account = account;
        this.status = status;
    }

    public GoogleSignInResult(Status status) {
        this(null, status);
    }

    public boolean isSuccess() {
        return status != null && status.isSuccess();
    }

    public GoogleSignInAccount getSignInAccount() {
        return account;
    }

    public Status getStatus() {
        return status;
    }
}
