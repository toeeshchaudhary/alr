package com.google.android.gms.auth;

/** Failure from the local account/token provider. */
public class GoogleAuthException extends Exception {
    public GoogleAuthException() {
        super();
    }

    public GoogleAuthException(String message) {
        super(message);
    }

    public GoogleAuthException(String message, Throwable cause) {
        super(message, cause);
    }

    public GoogleAuthException(Throwable cause) {
        super(cause);
    }
}
