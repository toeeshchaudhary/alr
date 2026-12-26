package alr;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.os.Parcel;
import android.util.Log;
import java.io.File;
import java.nio.file.Files;

/**
 * Google's sign-in window for apps that ask for it. It never opens in the app's own sandbox, whose microG knows no
 * account: ALR runs microG a second time, on its own, for this one window (manager/src/google.rs). This is both ends
 * of that. In the app the request goes out and the result comes back; in the window the request becomes the intent
 * of microG's activity and its result the answer. Who asks is not in the request, ALR tells the window.
 */
final class GoogleSignIn {
    private static final String TAG = "ALRGoogle";
    private static final String SIGN_IN = "org.microg.gms.auth.signin.AuthSignInActivity", ASSISTED = "org.microg.gms.auth.signin.AssistedSignInActivity";

    /** In the window: the package that asked. */
    private static final String FOR = System.getenv("ALR_GOOGLE_FOR");

    private static int requests;

    /** Which window `i` asks for, or null. */
    private static String window(Intent i) {
        if (i == null || !Packages.ON || !MiniRuntime.microgStaged() || Accounts.here()) return null;
        ComponentName c = i.getComponent();
        if (c != null) return !c.getPackageName().equals(MiniRuntime.GMS_PACKAGE) ? null
                : c.getClassName().equals(SIGN_IN) ? "signin" : c.getClassName().equals(ASSISTED) ? "assisted" : null;
        if (!MiniRuntime.GMS_PACKAGE.equals(i.getPackage()) || i.getAction() == null) return null;
        switch (i.getAction()) {
            case "com.google.android.gms.auth.GOOGLE_SIGN_IN": return "signin";
            case "com.google.android.gms.auth.api.credentials.ASSISTED_SIGNIN": return "assisted";
            default: return null;
        }
    }

    static boolean asked(Intent i) { return window(i) != null; }

    /** startActivityForResult() for the sign-in window; false when `i` is for something else. */
    static boolean start(Intent i, PickedFiles.Answer answer) {
        String window = window(i);
        if (window == null) return false;
        byte[] request;
        try { request = bytes(0, i); } catch (RuntimeException e) { // it holds a file or a binder, which cannot go along
            Log.w(TAG, "not a request that can be passed on: " + e);
            answer.give(Activity.RESULT_CANCELED, null);
            return true;
        }
        Packages.async(() -> {
            int code = Activity.RESULT_CANCELED;
            Intent data = null;
            try {
                String name;
                synchronized (GoogleSignIn.class) { name = "google-" + ++requests; }
                File file = new File(Packages.DIR, "files/" + name);
                Files.write(file.toPath(), request);
                String[] said = Packages.ask(100, "google", window, name);
                file.delete();
                if (said[0].equals("ok") && said.length > 1) {
                    File result = new File(Packages.DIR, "given/" + said[1]);
                    byte[] b = Files.readAllBytes(result.toPath());
                    result.delete();
                    Parcel p = parcel(b);
                    try { code = p.readInt(); data = p.readTypedObject(Intent.CREATOR); } finally { p.recycle(); }
                }
            } catch (Exception e) { Log.w(TAG, "no answer from the sign-in window: " + e); }
            answer.give(code, data);
        });
        return true;
    }

    private static byte[] bytes(int code, Intent i) {
        Parcel p = Parcel.obtain();
        try {
            p.writeInt(code);
            p.writeTypedObject(i, 0);
            return p.marshall();
        } finally { p.recycle(); }
    }

    private static Parcel parcel(byte[] b) {
        Parcel p = Parcel.obtain();
        p.unmarshall(b, 0, b.length);
        p.setDataPosition(0);
        return p;
    }

    // ------------------------------------------------------------------ in the window

    /** What microG's activity starts with, or null when this is not the window. Only what the app put into the
     *  request counts; which activity it is for is not up to it. */
    static Intent request() throws Exception {
        if (FOR == null) return null;
        Parcel p = parcel(Files.readAllBytes(new File(Packages.DIR, "given/request").toPath()));
        try {
            p.readInt();
            Intent asked = p.readTypedObject(Intent.CREATOR), i = new Intent();
            if (asked != null && asked.getExtras() != null) i.putExtras(asked.getExtras());
            return i;
        } finally { p.recycle(); }
    }

    /** The activity nobody here started was started by the app that asked. */
    static ComponentName caller() { return FOR == null ? null : new ComponentName(FOR, FOR); }

    /** microG's activity has finished. */
    static void finished(int code, Intent data) {
        if (FOR == null) return;
        byte[] answer;
        try { answer = bytes(code, data); } catch (RuntimeException e) {
            Log.w(TAG, "a result that cannot be passed on: " + e);
            answer = bytes(Activity.RESULT_CANCELED, null);
        }
        byte[] b = answer;
        Packages.async(() -> {
            try {
                Files.write(new File(Packages.DIR, "files/answer").toPath(), b);
                Packages.ask(50, "answered", "answer");
            } catch (Exception e) { Log.w(TAG, "the answer is lost: " + e); }
        });
    }
}
