package com.google.android.gms.auth.api.signin;

import android.accounts.Account;
import android.net.Uri;

import com.google.android.gms.common.api.Scope;

import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.Set;

/** Locally synthesized signed-in account. */
public final class GoogleSignInAccount {
    private final String id;
    private final String email;
    private final String displayName;
    private final String photoUrl;
    private final Set<Scope> grantedScopes;
    private final String idToken;
    private final String serverAuthCode;

    GoogleSignInAccount(String id, String email, String displayName, String photoUrl,
            Set<Scope> grantedScopes, String idToken, String serverAuthCode) {
        this.id = id;
        this.email = email;
        this.displayName = displayName;
        this.photoUrl = photoUrl;
        this.grantedScopes = new LinkedHashSet<>(grantedScopes);
        this.idToken = idToken;
        this.serverAuthCode = serverAuthCode;
    }

    public String getId() {
        return id;
    }

    public String getEmail() {
        return email;
    }

    public String getDisplayName() {
        return displayName;
    }

    public Uri getPhotoUrl() {
        if (photoUrl == null) return null;
        try {
            return Uri.parse(photoUrl);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public Account getAccount() {
        try {
            return new Account(email == null ? "alr@localhost" : email, "com.google");
        } catch (Throwable ignored) {
            // android.accounts.Account is not usable on a plain JVM stub.
            return null;
        }
    }

    public String getIdToken() {
        return idToken;
    }

    public String getServerAuthCode() {
        return serverAuthCode;
    }

    public Set<Scope> getGrantedScopes() {
        return Collections.unmodifiableSet(grantedScopes);
    }

    public GoogleSignInAccount requestExtraScopes(Scope... scopes) {
        if (scopes != null) {
            for (Scope scope : scopes) {
                if (scope != null) grantedScopes.add(scope);
            }
        }
        return this;
    }

    @Override
    public boolean equals(Object other) {
        if (!(other instanceof GoogleSignInAccount)) return false;
        return id != null && id.equals(((GoogleSignInAccount) other).id);
    }

    @Override
    public int hashCode() {
        return id == null ? 0 : id.hashCode();
    }

    @Override
    public String toString() {
        return "GoogleSignInAccount{id=" + id + ", email=" + email + "}";
    }
}
