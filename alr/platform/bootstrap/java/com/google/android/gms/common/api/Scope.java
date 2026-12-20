package com.google.android.gms.common.api;

/** An OAuth scope requested from an API. */
public final class Scope {
    private final String scopeUri;

    public Scope(String scopeUri) {
        this.scopeUri = scopeUri == null ? "" : scopeUri;
    }

    /**
     * GMS encodes scopes as {@code "oauth2:<type> <uri>..."}. Kept for
     * compatibility with code that builds a scope from a type and URIs.
     */
    public Scope(int scopeType, String... scopeUris) {
        StringBuilder sb = new StringBuilder("oauth2:").append(scopeType);
        if (scopeUris != null) {
            for (String uri : scopeUris) sb.append(' ').append(uri);
        }
        this.scopeUri = sb.toString();
    }

    public String getScopeUri() {
        return scopeUri;
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof Scope && scopeUri.equals(((Scope) other).scopeUri);
    }

    @Override
    public int hashCode() {
        return scopeUri.hashCode();
    }

    @Override
    public String toString() {
        return scopeUri;
    }
}
