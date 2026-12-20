package com.google.android.gms.auth.api.signin;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;

import com.google.android.gms.common.Status;
import com.google.android.gms.common.api.Scope;
import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.Tasks;

import java.util.LinkedHashSet;
import java.util.Set;

/**
 * Local sign-in client.
 *
 * <p>There is no Google sign-in activity in ALR. A synthetic account is kept
 * in memory so permission checks and "last signed in" queries behave
 * consistently; {@link #getSignInIntent()} only describes an intent that the
 * real GMS package would handle, and no result is delivered.
 */
public class GoogleSignInClient {
    public static final String EXTRA_ACCOUNT_EMAIL =
            "com.google.android.gms.auth.api.signin.extra.ACCOUNT_EMAIL";

    private static volatile GoogleSignInAccount lastAccount;

    private final Context context;
    private final GoogleSignInOptions options;

    GoogleSignInClient(Context context, GoogleSignInOptions options) {
        this.context = context;
        this.options = options;
    }

    static GoogleSignInAccount account(GoogleSignInOptions options) {
        GoogleSignInAccount current = lastAccount;
        if (current != null) return current;
        Set<Scope> scopes = new LinkedHashSet<>();
        if (options != null) scopes.addAll(options.getScopes());
        // A local signed-in identity always carries the basic identity scopes;
        // there is no consent screen that could grant them later.
        scopes.add(GoogleSignInOptions.SCOPE_EMAIL);
        scopes.add(GoogleSignInOptions.SCOPE_PROFILE);
        String idToken = options != null && options.isIdTokenRequested() ? "alr-id-token" : null;
        String authCode = options != null && options.isServerAuthCodeRequested()
                ? "alr-server-auth-code" : null;
        current = new GoogleSignInAccount("alr-account", "alr@localhost", "ALR user",
                null, scopes, idToken, authCode);
        lastAccount = current;
        return current;
    }

    static void clear() {
        lastAccount = null;
    }

    public Intent getSignInIntent() {
        Intent intent = new Intent("com.google.android.gms.auth.GOOGLE_SIGN_IN");
        intent.setPackage("com.google.android.gms");
        intent.putExtra(EXTRA_ACCOUNT_EMAIL, account(options).getEmail());
        return intent;
    }

    public Task<Void> signOut() {
        clear();
        return Tasks.forResult(null);
    }

    public Task<Void> revokeAccess() {
        clear();
        return Tasks.forResult(null);
    }

    public Task<GoogleSignInResult> silentSignIn() {
        return Tasks.forResult(new GoogleSignInResult(account(options), Status.RESULT_SUCCESS));
    }

    public Task<GoogleSignInAccount> getLastSignedInAccount() {
        return Tasks.forResult(account(options));
    }

    public boolean hasPermissions(String... permissions) {
        return GoogleSignIn.hasPermissions(account(options), permissions);
    }

    public void requestPermissions(Activity activity, int requestCode, String... permissions) {
        GoogleSignIn.requestPermissions(activity, account(options), requestCode, permissions);
    }
}
