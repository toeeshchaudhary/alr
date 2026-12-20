package com.google.android.gms.auth;

import android.accounts.Account;
import android.content.Context;
import android.os.Bundle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Account and token helpers.
 *
 * <p>ALR has no Google account server and no network access. Tokens are
 * deterministic local strings derived from the account name and scope; they
 * are explicitly synthetic and must not be sent anywhere. {@link #getAccountId}
 * returns the account name (or a placeholder) rather than a GAIA id.
 */
public final class GoogleAuthUtil {
    public static final String GOOGLE_ACCOUNT_TYPE = "com.google";
    public static final String KEY_ERROR_CODE = "errorCode";
    public static final String KEY_ERROR_DETAILS = "details";

    private static final String DEFAULT_ACCOUNT = "alr@localhost";
    private static final Map<String, String> TOKENS = new ConcurrentHashMap<>();

    private GoogleAuthUtil() {}

    public static String getToken(Context context, Account account, String scope)
            throws IOException, GoogleAuthException {
        return getToken(context, account, scope, null);
    }

    public static String getToken(Context context, Account account, String scope,
            Bundle extras) throws IOException, GoogleAuthException {
        return tokenFor(account == null ? DEFAULT_ACCOUNT : accountName(account), scope);
    }

    public static String getToken(Context context, String accountName, String scope)
            throws IOException, GoogleAuthException {
        return getToken(context, accountName, scope, null);
    }

    public static String getToken(Context context, String accountName, String scope,
            Bundle extras) throws IOException, GoogleAuthException {
        return tokenFor(accountName, scope);
    }

    public static String getAccountId(Context context, String accountName)
            throws IOException, GoogleAuthException {
        String name = accountName == null || accountName.isEmpty()
                ? DEFAULT_ACCOUNT : accountName;
        return "alr-" + Math.abs(name.hashCode());
    }

    public static void clearToken(Context context, String token)
            throws GoogleAuthException {
        // TOKENS is keyed by account|scope, so remove by value, not by key.
        if (token != null) TOKENS.values().remove(token);
    }

    public static void invalidateAndRefreshToken(Context context, String token)
            throws GoogleAuthException {
        if (token != null) TOKENS.values().remove(token);
    }

    private static String tokenFor(String accountName, String scope) {
        String key = (accountName == null ? DEFAULT_ACCOUNT : accountName)
                + "|" + (scope == null ? "" : scope);
        String token = TOKENS.computeIfAbsent(key, k -> "alr-local-" + digest(k));
        return token;
    }

    private static String accountName(Account account) {
        try {
            return account.name == null ? DEFAULT_ACCOUNT : account.name;
        } catch (Throwable ignored) {
            return DEFAULT_ACCOUNT;
        }
    }

    private static String digest(String value) {
        try {
            MessageDigest sha = MessageDigest.getInstance("SHA-256");
            byte[] bytes = sha.digest(value.getBytes(StandardCharsets.UTF_8));
            StringBuilder hex = new StringBuilder();
            for (int i = 0; i < 8; i++) hex.append(String.format("%02x", bytes[i]));
            return hex.toString();
        } catch (Throwable ignored) {
            return Integer.toHexString(value.hashCode());
        }
    }
}
