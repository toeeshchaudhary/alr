package alr;

import android.app.Activity;
import android.content.ClipData;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract.Document;
import android.util.Log;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Android's file picker, by way of the desktop's file dialog. ALR's package desk (manager/src/packages.rs)
 * shows it and puts copies of the chosen files where the app can read them; this provider hands them out.
 * What the app writes to a file that it opened or created goes back to where the user said. The app never
 * learns the path. Files stay known until the app ends.
 */
final class PickedFiles extends ContentProvider {
    private static final String TAG = "ALRDesktop", AUTHORITY = "alr.desktop.files";
    private static final File DIR = new File(Packages.DIR, "given");

    interface Answer { void give(int code, Intent data); }

    private static final class Entry {
        String name, type;
        boolean writable;
    }

    private static final Map<String, Entry> FILES = new ConcurrentHashMap<>();
    private static boolean published;
    private static Handler closed;

    /** "open", "get", "create", or null when `i` does not ask for a file. */
    static String kind(Intent i) {
        String a = i == null ? null : i.getAction();
        if (a == null) return null;
        switch (a) {
            case Intent.ACTION_OPEN_DOCUMENT: return "open";
            case Intent.ACTION_CREATE_DOCUMENT: return "create";
            case Intent.ACTION_GET_CONTENT: case "android.provider.action.PICK_IMAGES": return "get";
            case Intent.ACTION_PICK: { // also for contacts and the like, which there are none of
                String t = i.getType();
                Uri from = i.getData();
                boolean media = from != null && "media".equals(from.getAuthority());
                return media || t != null && (t.startsWith("image/") || t.startsWith("video/") || t.startsWith("audio/")) ? "get" : null;
            }
            default: return null;
        }
    }

    /** Show the dialog. False when `i` does not ask for one. */
    static boolean start(Intent i, Answer answer) {
        String kind = kind(i);
        if (kind == null) return false;
        String type = i.getType() != null ? i.getType() : i.getAction().endsWith("PICK_IMAGES") ? "image/*" : "*/*";
        String[] types = i.getStringArrayExtra(Intent.EXTRA_MIME_TYPES);
        boolean many = i.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false) || i.getIntExtra("android.provider.extra.PICK_IMAGES_MAX", 1) > 1;
        String title = i.getStringExtra(Intent.EXTRA_TITLE);
        Packages.async(() -> {
            String[] said = kind.equals("create") ? Packages.ask(50, "create", title == null ? "" : title)
                    : Packages.ask(50, "pick", kind, types == null ? type : String.join(",", types), many ? "many" : "one");
            List<Uri> uris = new ArrayList<>();
            if (said[0].equals("ok") && said.length > 1) {
                String[] f = said[1].split("\t"); // number, names
                for (int n = 1; n < f.length; n++) {
                    Entry e = new Entry();
                    e.name = f[n];
                    e.type = kind.equals("create") && !type.contains("*") ? type : typeOf(f[n]);
                    e.writable = !kind.equals("get");
                    String id = f[0] + "-" + (n - 1);
                    FILES.put(id, e);
                    uris.add(new Uri.Builder().scheme("content").authority(AUTHORITY).appendPath("document").appendPath(id).build());
                }
            }
            if (uris.isEmpty() || !publish()) { answer.give(Activity.RESULT_CANCELED, null); return; }
            Intent data = new Intent();
            if (uris.size() == 1) data.setData(uris.get(0));
            if (many) {
                ClipData clip = ClipData.newRawUri(null, uris.get(0));
                for (Uri u : uris.subList(1, uris.size())) clip.addItem(new ClipData.Item(u));
                data.setClipData(clip);
            }
            data.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | (kind.equals("get") ? 0
                    : Intent.FLAG_GRANT_WRITE_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION));
            answer.give(Activity.RESULT_OK, data);
        });
        return true;
    }

    private static synchronized boolean publish() {
        if (published) return true;
        try {
            MiniRuntime.publishProvider(AUTHORITY, Desktop.PKG, new PickedFiles());
            HandlerThread t = new HandlerThread("alr-files");
            t.start();
            closed = new Handler(t.getLooper());
            return published = true;
        } catch (Exception e) {
            Log.e(TAG, "no provider for picked files", e);
            return false;
        }
    }

    private static String typeOf(String name) {
        int dot = name.lastIndexOf('.');
        String type = dot < 0 ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(java.util.Locale.ROOT));
        return type == null ? "application/octet-stream" : type;
    }

    private static Entry entry(Uri uri) throws FileNotFoundException {
        String id = uri.getLastPathSegment();
        Entry e = id == null ? null : FILES.get(id);
        if (e == null) throw new FileNotFoundException("not a file the user picked: " + uri);
        return e;
    }

    @Override
    public boolean onCreate() { return true; }

    @Override
    public String getType(Uri uri) {
        try { return entry(uri).type; } catch (FileNotFoundException e) { return null; }
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) {
        Entry e;
        try { e = entry(uri); } catch (FileNotFoundException x) { return null; }
        File f = new File(DIR, uri.getLastPathSegment());
        if (columns == null) columns = new String[] {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_SIZE,
                Document.COLUMN_MIME_TYPE, Document.COLUMN_LAST_MODIFIED, Document.COLUMN_FLAGS};
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            switch (columns[i]) {
                case Document.COLUMN_DOCUMENT_ID: row[i] = uri.getLastPathSegment(); break;
                case Document.COLUMN_DISPLAY_NAME: row[i] = e.name; break;
                case Document.COLUMN_SIZE: row[i] = f.length(); break;
                case Document.COLUMN_MIME_TYPE: row[i] = e.type; break;
                case Document.COLUMN_LAST_MODIFIED: row[i] = f.lastModified(); break;
                case Document.COLUMN_FLAGS: row[i] = e.writable ? Document.FLAG_SUPPORTS_WRITE : 0; break;
                default: // unknown to us: null
            }
        }
        MatrixCursor c = new MatrixCursor(columns, 1);
        c.addRow(row);
        return c;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        Entry e = entry(uri);
        String id = uri.getLastPathSegment();
        File f = new File(DIR, id);
        int flags = ParcelFileDescriptor.parseMode(mode);
        if (mode.equals("r")) return ParcelFileDescriptor.open(f, flags);
        if (!e.writable) throw new FileNotFoundException("picked for reading only");
        try {
            return ParcelFileDescriptor.open(f, flags, closed, error -> {
                if (error != null) { Log.w(TAG, "not saved, writing failed: " + error); return; }
                Packages.async(() -> Packages.ask(50, "written", id));
            });
        } catch (java.io.IOException x) {
            throw new FileNotFoundException(x.toString());
        }
    }

    @Override
    public Uri insert(Uri uri, ContentValues v) { return null; }

    @Override
    public int delete(Uri uri, String where, String[] args) { return 0; }

    @Override
    public int update(Uri uri, ContentValues v, String where, String[] args) { return 0; }
}
