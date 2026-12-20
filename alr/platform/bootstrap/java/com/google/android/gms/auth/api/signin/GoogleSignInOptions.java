package com.google.android.gms.auth.api.signin;

import com.google.android.gms.common.api.Api;
import com.google.android.gms.common.api.Scope;

import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.Set;

/**
 * Options for local sign-in.
 *
 * <p>Scopes are recorded and handed back to callers; no OAuth round trip is
 * made, so requesting a scope never grants a real remote permission.
 */
public final class GoogleSignInOptions implements Api.ApiOptions.Optional {
    public static final Scope SCOPE_EMAIL = new Scope("email");
    public static final Scope SCOPE_PROFILE = new Scope("profile");
    public static final Scope SCOPE_OPEN_ID = new Scope("openid");
    public static final Scope SCOPE_GAMES = new Scope("https://www.googleapis.com/auth/games");
    public static final Scope SCOPE_GAMES_LITE =
            new Scope("https://www.googleapis.com/auth/games_lite");

    public static final GoogleSignInOptions DEFAULT_SIGN_IN =
            new Builder().requestId().build();
    public static final GoogleSignInOptions DEFAULT_GAMES_SIGN_IN =
            new Builder().requestId().addScope(SCOPE_GAMES_LITE).build();

    private final ArrayList<Scope> scopes;
    private final boolean idTokenRequested;
    private final boolean serverAuthCodeRequested;
    private final String serverClientId;
    private final String accountName;
    private final String hostedDomain;

    private GoogleSignInOptions(Builder builder) {
        this.scopes = new ArrayList<>(builder.scopes);
        this.idTokenRequested = builder.idTokenRequested;
        this.serverAuthCodeRequested = builder.serverAuthCodeRequested;
        this.serverClientId = builder.serverClientId;
        this.accountName = builder.accountName;
        this.hostedDomain = builder.hostedDomain;
    }

    public ArrayList<Scope> getScopes() {
        return new ArrayList<>(scopes);
    }

    public boolean isIdTokenRequested() {
        return idTokenRequested;
    }

    public boolean isServerAuthCodeRequested() {
        return serverAuthCodeRequested;
    }

    public String getServerClientId() {
        return serverClientId;
    }

    public String getAccountName() {
        return accountName;
    }

    public String getHostedDomain() {
        return hostedDomain;
    }

    /** Builder for {@link GoogleSignInOptions}. */
    public static final class Builder {
        private final Set<Scope> scopes = new LinkedHashSet<>();
        private boolean idTokenRequested;
        private boolean serverAuthCodeRequested;
        private String serverClientId;
        private String accountName;
        private String hostedDomain;

        public Builder() {}

        public Builder(GoogleSignInOptions options) {
            if (options != null) {
                scopes.addAll(options.scopes);
                idTokenRequested = options.idTokenRequested;
                serverAuthCodeRequested = options.serverAuthCodeRequested;
                serverClientId = options.serverClientId;
                accountName = options.accountName;
                hostedDomain = options.hostedDomain;
            }
        }

        public Builder requestEmail() {
            scopes.add(SCOPE_EMAIL);
            return this;
        }

        public Builder requestProfile() {
            scopes.add(SCOPE_PROFILE);
            return this;
        }

        public Builder requestId() {
            scopes.add(SCOPE_OPEN_ID);
            return this;
        }

        public Builder requestIdToken(String serverClientId) {
            requestId();
            this.serverClientId = serverClientId;
            this.idTokenRequested = true;
            return this;
        }

        public Builder requestServerAuthCode(String serverClientId) {
            return requestServerAuthCode(serverClientId, false);
        }

        public Builder requestServerAuthCode(String serverClientId,
                boolean forceCodeForRefreshToken) {
            this.serverClientId = serverClientId;
            this.serverAuthCodeRequested = true;
            return this;
        }

        public Builder addScope(Scope scope) {
            if (scope != null) scopes.add(scope);
            return this;
        }

        public Builder setAccountName(String accountName) {
            this.accountName = accountName;
            return this;
        }

        public Builder setHostedDomain(String hostedDomain) {
            this.hostedDomain = hostedDomain;
            return this;
        }

        public GoogleSignInOptions build() {
            return new GoogleSignInOptions(this);
        }
    }
}
