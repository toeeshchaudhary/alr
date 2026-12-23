package alr;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Bundle;
import java.util.Set;

/** The system's shared collections as on a new phone: there, with nothing in them, and nothing can be added. */
final class EmptyProvider extends ContentProvider {
    private static final Set<String> NAMES = Set.of("media", "downloads", "contacts", "com.android.contacts",
            "com.android.calendar", "call_log", "sms", "mms", "mms-sms", "telephony", "user_dictionary", "com.android.blockednumber");
    private static final Set<String> published = new java.util.HashSet<>();

    /** Make `authority` available if it is one of them. */
    static boolean publish(String authority) {
        if (!NAMES.contains(authority)) return false;
        synchronized (published) {
            if (published.contains(authority)) return true;
            try {
                MiniRuntime.publishProvider(authority, "com.android.providers." + authority.substring(authority.lastIndexOf('.') + 1), new EmptyProvider());
            } catch (Exception e) { android.util.Log.w("ALRMini", "provider " + authority + ": " + e); return false; }
            return published.add(authority);
        }
    }

    @Override public boolean onCreate() { return true; }
    @Override public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) {
        return new MatrixCursor(columns != null ? columns : new String[] {"_id", "_display_name", "_data"}, 0);
    }
    @Override public String getType(Uri uri) { return null; }
    @Override public Uri insert(Uri uri, ContentValues values) { return null; }
    @Override public int delete(Uri uri, String where, String[] args) { return 0; }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) { return 0; }
    @Override public Bundle call(String method, String arg, Bundle extras) { return new Bundle(); }
}
