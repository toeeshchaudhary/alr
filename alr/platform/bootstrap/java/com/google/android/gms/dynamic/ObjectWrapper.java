package com.google.android.gms.dynamic;

/** Local implementation of GMS's object wrapper helpers. */
public final class ObjectWrapper {
    private ObjectWrapper() {}

    public static IObjectWrapper wrap(Object object) {
        return () -> object;
    }

    public static IObjectWrapper create(Object object) {
        return wrap(object);
    }

    @SuppressWarnings("unchecked")
    public static <T> T unwrap(IObjectWrapper wrapper) {
        return wrapper == null ? null : (T) wrapper.getWrappedObject();
    }

    public static <T> T unsafeUnwrap(IObjectWrapper wrapper) {
        return unwrap(wrapper);
    }
}
