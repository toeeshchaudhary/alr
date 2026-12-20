package com.google.android.gms.dynamic;

/**
 * Holder for an arbitrary object crossing an API boundary.
 *
 * <p>This is deliberately a plain interface rather than the real AIDL binder:
 * ALR's provider runs in the same process, so no parceling is needed. Code that
 * calls {@link ObjectWrapper#wrap}/{@link ObjectWrapper#unwrap} works; code
 * that casts this to {@code android.os.IInterface} does not (see MICROG.md).
 */
public interface IObjectWrapper {
    Object getWrappedObject();
}
