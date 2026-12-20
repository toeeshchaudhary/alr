package com.google.android.gms.common.api;

/**
 * Metadata an {@link Api} exposes about itself.
 *
 * <p>Only the pieces ALR's local clients need are modelled; GMS has more
 * internal metadata that is not part of the public call surface.
 */
public interface ApiMetadata {
    Api<?> getApi();
}
