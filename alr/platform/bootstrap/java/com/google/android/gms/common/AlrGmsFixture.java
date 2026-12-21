package com.google.android.gms.common;

/**
 * Explicit opt-in for synthetic results from ALR's standalone GMS doubles.
 *
 * <p>Normally these classes have no account server, network or Play services
 * backend, so sign-in and token helpers report unavailable. A test fixture can
 * request the old synthetic local values by setting {@code ALR_GMS_FIXTURE=1}
 * in the guest environment (or the {@code alr.gms.fixture} system property).
 */
public final class AlrGmsFixture {
    public static final String ENV = "ALR_GMS_FIXTURE";
    public static final String PROPERTY = "alr.gms.fixture";

    private AlrGmsFixture() {}

    public static boolean enabled() {
        if (isTruthy(System.getProperty(PROPERTY))) return true;
        return isTruthy(System.getenv(ENV));
    }

    private static boolean isTruthy(String value) {
        if (value == null) return false;
        value = value.trim();
        return !value.isEmpty()
                && !"0".equals(value)
                && !"false".equalsIgnoreCase(value)
                && !"no".equalsIgnoreCase(value);
    }
}
