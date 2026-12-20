package com.google.android.gms.auth.api.signin;

import android.app.Activity;
import android.content.Context;

import com.google.android.gms.common.api.Scope;

import java.util.Set;

/**
 * Static sign-in helpers.
 *
 * <p>ALR returns a synthetic local account. Permission checks are answered
 * from the scopes recorded on that account, and the Android runtime
 * permission dialog (if any) is the only real permission request made.
 */
public final class GoogleSignIn {
    private GoogleSignIn() {}

    public static GoogleSignInClient getClient(Context context,
            GoogleSignInOptions options) {
        return new GoogleSignInClient(context,
                options == null ? GoogleSignInOptions.DEFAULT_SIGN_IN : options);
    }

    public static GoogleSignInAccount getLastSignedInAccount(Context context) {
        return GoogleSignInClient.account(GoogleSignInOptions.DEFAULT_SIGN_IN);
    }

    /**
     * True when every requested permission is covered by a granted scope.
     * A scope may be written as "email" or as a full OAuth URI ending in it.
     */
    public static boolean hasPermissions(GoogleSignInAccount account,
            String... permissions) {
        if (account == null) return false;
        if (permissions == null || permissions.length == 0) return true;
        Set<Scope> granted = account.getGrantedScopes();
        outer:
        for (String permission : permissions) {
            if (permission == null) continue;
            for (Scope scope : granted) {
                String uri = scope.getScopeUri();
                if (permission.equals(uri)
                        || uri.endsWith("/" + permission)
                        || uri.endsWith(":" + permission)
                        || uri.endsWith(" " + permission)) {
                    continue outer;
                }
            }
            return false;
        }
        return true;
    }

    public static void requestPermissions(GoogleSignInAccount account,
            int requestCode, String... permissions) {
        // No activity is available; the scopes are already granted locally.
    }

    public static void requestPermissions(Activity activity, GoogleSignInAccount account,
            int requestCode, String... permissions) {
        if (activity == null || permissions == null) return;
        try {
            activity.requestPermissions(permissions, requestCode);
        } catch (Throwable ignored) {
            // A torn-down activity must not crash the caller.
        }
    }

    public static void signOut(Context context) {
        GoogleSignInClient.clear();
    }

    public static int getStatusCode(GoogleSignInResult result) {
        if (result != null && result.getStatus() != null) {
            return result.getStatus().getStatusCode();
        }
        return GoogleSignInStatusCodes.SIGN_IN_FAILED;
    }
}
