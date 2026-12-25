package alr;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.SystemClock;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;

import java.util.ArrayDeque;

/**
 * Toasts, one after the other. Those with only text are SystemUI's to draw on a phone, so they are drawn here, over
 * the app's windows. An app that brings its own view is told when to show and hide it, and it is a window like any other.
 */
final class Toasts {
    private static final class Toast {
        final IBinder token;
        final String text;          // null: the app's own view
        final IBinder callback;     // ITransientNotification
        final long length;
        long until;
        StaticLayout layout;
        int width;
        Toast(IBinder token, String text, IBinder callback, int duration) {
            this.token = token; this.text = text; this.callback = callback;
            length = duration == android.widget.Toast.LENGTH_LONG ? 3500 : 2000;
        }
    }

    private static final ArrayDeque<Toast> queue = new ArrayDeque<>(); // the first is on screen
    private static volatile String last;

    /** What the newest toast said, or null. */
    static String last() { return last; }

    static synchronized boolean any() { return !queue.isEmpty(); }

    /** A text toast is on screen. */
    static synchronized boolean drawn() { return !queue.isEmpty() && queue.peek().text != null; }

    static boolean call(String m, Parcel data, Parcel reply) {
        switch (m) {
            case "enqueueTextToast": { // (package, token, text, duration, isUiContext, display, callback)
                data.readString();
                IBinder token = data.readStrongBinder();
                CharSequence text = data.readInt() == 0 ? null : TextUtils.CHAR_SEQUENCE_CREATOR.createFromParcel(data);
                int duration = data.readInt();
                if (text != null && text.length() > 0) add(new Toast(token, text.toString(), null, duration));
                break;
            }
            case "enqueueToast": { // (package, token, ITransientNotification, duration, isUiContext, display)
                data.readString();
                IBinder token = data.readStrongBinder(), callback = data.readStrongBinder();
                if (callback != null) add(new Toast(token, null, callback, data.readInt()));
                break;
            }
            case "cancelToast": {
                data.readString();
                cancel(data.readStrongBinder());
                reply.writeNoException();
                return true;
            }
            default:
                return false;
        }
        reply.writeNoException();
        reply.writeBoolean(true);
        return true;
    }

    private static synchronized void add(Toast t) {
        if (queue.size() >= 5) return; // as on a phone, an app cannot pile them up
        if (t.text != null) {
            last = t.text;
            Log.i("ALRMini", "toast: " + t.text);
        }
        queue.add(t);
        if (queue.size() == 1) show(t);
    }

    private static void show(Toast t) {
        t.until = SystemClock.uptimeMillis() + t.length;
        if (t.callback != null) tell(t, "show");
        MiniRuntime.mainHandler().postDelayed(() -> end(t), t.length);
        DecorLoop.request();
    }

    private static synchronized void end(Toast t) {
        boolean first = queue.peek() == t;
        if (!queue.remove(t)) return;
        if (first && t.callback != null) tell(t, "hide");
        if (first && !queue.isEmpty()) show(queue.peek());
        DecorLoop.request();
    }

    private static synchronized void cancel(IBinder token) {
        for (Toast t : new java.util.ArrayList<>(queue)) if (t.token == token) end(t);
    }

    private static void tell(Toast t, String what) {
        try {
            Object app = Class.forName("android.app.ITransientNotification$Stub").getMethod("asInterface", IBinder.class).invoke(null, t.callback);
            Class<?> c = Class.forName("android.app.ITransientNotification");
            if (what.equals("show")) c.getMethod("show", IBinder.class).invoke(app, new Binder());
            else c.getMethod("hide").invoke(app);
        } catch (ReflectiveOperationException e) { Log.w("ALRMini", "toast " + what + ": " + e); }
    }

    /** Draw the text on screen, if any, over a window of w x h. */
    static synchronized void draw(Canvas canvas, int w, int h) {
        Toast t = queue.peek();
        if (t == null || t.text == null) return;
        float dp = android.content.res.Resources.getSystem().getDisplayMetrics().density;
        if (t.layout == null || t.width != w) {
            TextPaint p = new TextPaint(Paint.ANTI_ALIAS_FLAG);
            p.setColor(Color.WHITE);
            p.setTextSize(14 * dp);
            int most = (int) Math.max(1, Math.min(w - 96 * dp, 400 * dp));
            int wide = (int) Math.min(most, Math.ceil(Layout.getDesiredWidth(t.text, p)));
            t.layout = StaticLayout.Builder.obtain(t.text, 0, t.text.length(), p, Math.max(1, wide)).build();
            t.width = w;
        }
        float bw = t.layout.getWidth() + 32 * dp, bh = t.layout.getHeight() + 24 * dp, x = (w - bw) / 2, y = h - 64 * dp - bh;
        Paint back = new Paint(Paint.ANTI_ALIAS_FLAG);
        back.setColor(0xF0303030);
        float round = Math.min(bh / 2, 24 * dp);
        canvas.drawRoundRect(x, y, x + bw, y + bh, round, round, back);
        int save = canvas.save();
        canvas.translate(x + 16 * dp, y + 12 * dp);
        t.layout.draw(canvas);
        canvas.restoreToCount(save);
    }
}
