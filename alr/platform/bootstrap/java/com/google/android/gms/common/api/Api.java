package com.google.android.gms.common.api;

import com.google.android.gms.common.api.Api.ApiOptions;

/**
 * Description of one Google API (Location, Sign-In, ...).
 *
 * <p>An Api is only a typed key in ALR: the actual client is created by the
 * service facade that owns it (e.g. {@code LocationServices}). No remote
 * service name or binder is needed.
 *
 * @param <O> options type accepted by the API
 */
public abstract class Api<O extends ApiOptions> implements ApiMetadata {
    private final String id;

    protected Api(String id) {
        this.id = id;
    }

    public String getId() {
        return id;
    }

    @Override
    public Api<?> getApi() {
        return this;
    }

    @Override
    public String toString() {
        return "Api{" + id + "}";
    }

    /** Marker interfaces for the options an API accepts. */
    public interface ApiOptions {
        interface HasOptions extends ApiOptions {}

        interface NotRequiredOptions extends ApiOptions {}

        interface Optional extends HasOptions, NotRequiredOptions {}

        interface HasAccountOptions extends HasOptions, NotRequiredOptions {
            android.accounts.Account getAccount();
        }

        /** Options for APIs that take no configuration. */
        final class NoOptions implements NotRequiredOptions {
            public static final NoOptions INSTANCE = new NoOptions();

            private NoOptions() {}
        }
    }
}
