package alr;

import android.graphics.Canvas;
import android.graphics.Rect;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.List;

/**
 * Windows an app adds next to its activity: dialogs, popups, toasts, the text box Unity types into.
 * There is no window manager to place them, so this lays them out from their LayoutParams, draws them
 * over the activity and gives them the input they would get. Main thread only.
 */
final class SubWindows {
    private static final String TAG = "ALRSubWindows";

    private static final class Win {
        final View root;
        final WindowManager.LayoutParams lp;
        final Rect frame = new Rect();
        Win(View root, WindowManager.LayoutParams lp) { this.root = root; this.lp = lp; }
        boolean has(int flag) { return (lp.flags & flag) != 0; }
        boolean modal() {
            return !has(WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL)
                    && !has(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE);
        }
    }

    /** Bottom to top, as added. */
    private static List<Win> windows = new ArrayList<>();
    private static View focused;
    private static Win touched;

    private static List<?> views, params;
    /** View roots that ask for a frame when they change. */
    private static final java.util.Map<View, Boolean> heard = new java.util.WeakHashMap<>();

    /** The visible windows besides the activity's own. */
    private static List<Win> find(View decor) {
        List<Win> now = new ArrayList<>();
        try {
            if (views == null) {
                Class<?> c = Class.forName("android.view.WindowManagerGlobal");
                Object global = c.getMethod("getInstance").invoke(null);
                Field vs = c.getDeclaredField("mViews"), ps = c.getDeclaredField("mParams");
                vs.setAccessible(true);
                ps.setAccessible(true);
                params = (List<?>) ps.get(global);
                views = (List<?>) vs.get(global);
            }
            for (int i = 0; i < views.size(); i++) {
                View v = (View) views.get(i);
                if (v == decor || v.getVisibility() != View.VISIBLE) continue;
                now.add(new Win(v, (WindowManager.LayoutParams) params.get(i)));
            }
        } catch (Throwable t) {
            Log.w(TAG, "windows unavailable: " + t);
        }
        return now;
    }

    /** Whether there are windows over `decor`, or were at the last frame. */
    static boolean any(View decor) {
        return Toasts.drawn() || !windows.isEmpty() || !find(decor).isEmpty();
    }

    /** Find and lay out the windows over `decor` in a w x h frame. */
    static void update(View decor, int w, int h) {
        List<Win> now = find(decor);
        for (Win win : now) {
            if (heard.put(win.root, true) != null) continue;
            win.root.getViewTreeObserver().addOnPreDrawListener(() -> {
                DecorLoop.request();
                return true;
            });
        }
        for (Win win : now) {
            WindowManager.LayoutParams lp = win.lp;
            win.root.measure(spec(lp.width, w), spec(lp.height, h));
            int vw = win.root.getMeasuredWidth(), vh = win.root.getMeasuredHeight();
            place(lp, vw, vh, w, h, win.frame);
            win.root.layout(0, 0, vw, vh);
        }
        windows = now;
        Win top = focusTarget();
        View want = top == null ? null : top.root;
        if (want != focused) {
            if (focused != null && focused.isAttachedToWindow()) windowFocus(focused, false);
            focused = want;
            if (want != null) {
                windowFocus(want, true);
                if (want.findFocus() == null) want.requestFocus();
                Log.i(TAG, "window " + want.getClass().getName() + " " + top.frame + " asked " + top.lp.width + "x" + top.lp.height + " attached="
                        + want.isAttachedToWindow() + " focus=" + want.findFocus());
            }
        }
    }

    /** Tell a view root how large its window and the display are; popups size themselves from it. */
    static void setFrames(Object viewRoot, int w, int h) {
        Rect all = new Rect(0, 0, w, h);
        try {
            Field f = viewRoot.getClass().getDeclaredField("mWinFrame");
            f.setAccessible(true);
            ((Rect) f.get(viewRoot)).set(all);
            f = viewRoot.getClass().getDeclaredField("mTmpFrames");
            f.setAccessible(true);
            fill(f.get(viewRoot), all, all);
        } catch (Throwable t) { Log.w(TAG, "window frames: " + t); }
    }

    /** The window manager's half of addToDisplay/relayout: place the window its LayoutParams ask for.
     *  A view root that never hears a size lays out at 0x0, and views without a size lose focus. */
    static void answerFrames(Object[] args, int w, int h) {
        try {
            WindowManager.LayoutParams lp = null;
            int[] asked = {-1, -1}; // relayout's requestedWidth, requestedHeight follow the params
            int ints = 0;
            for (Object a : args) {
                if (a instanceof WindowManager.LayoutParams) lp = (WindowManager.LayoutParams) a;
                else if (lp != null && a instanceof Integer && ints < 2) asked[ints++] = (Integer) a;
            }
            Rect all = new Rect(0, 0, w, h), frame = new Rect(all);
            if (lp != null) {
                int fw = lp.width >= 0 ? lp.width : lp.width == -1 || asked[0] <= 0 ? w : Math.min(asked[0], w);
                int fh = lp.height >= 0 ? lp.height : lp.height == -1 || asked[1] <= 0 ? h : Math.min(asked[1], h);
                place(lp, fw, fh, w, h, frame);
            }
            for (Object a : args) {
                if (a == null) continue;
                if (a.getClass().getSimpleName().equals("ClientWindowFrames")) fill(a, frame, all);
                else if (a.getClass().getSimpleName().equals("WindowRelayoutResult")) {
                    Field f = a.getClass().getDeclaredField("frames");
                    f.setAccessible(true);
                    if (f.get(a) != null) fill(f.get(a), frame, all);
                }
            }
        } catch (Throwable t) { Log.w(TAG, "window placement: " + t); }
    }

    private static void fill(Object frames, Rect frame, Rect all) throws IllegalAccessException {
        for (Field x : frames.getClass().getFields()) {
            if (x.getType() != Rect.class || x.get(frames) == null) continue;
            ((Rect) x.get(frames)).set(x.getName().equals("frame") ? frame : all);
        }
    }

    private static void place(WindowManager.LayoutParams lp, int ww, int wh, int w, int h, Rect out) {
        int gravity = lp.gravity == 0 ? Gravity.CENTER : lp.gravity;
        Rect all = new Rect(0, 0, w, h);
        Gravity.apply(gravity, ww, wh, all, lp.x, lp.y, out);
        Gravity.applyDisplay(gravity, all, out);
    }

    private static int spec(int size, int frame) {
        if (size == WindowManager.LayoutParams.MATCH_PARENT)
            return View.MeasureSpec.makeMeasureSpec(frame, View.MeasureSpec.EXACTLY);
        if (size == WindowManager.LayoutParams.WRAP_CONTENT)
            return View.MeasureSpec.makeMeasureSpec(frame, View.MeasureSpec.AT_MOST);
        return View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY);
    }

    private static Field attachInfo, drawingTime;

    /** ViewRootImpl's part of a draw: view animations read their clock from the window's drawing
     *  time, and stay on their first frame when it does not move. */
    static void beginDraw(View root) {
        try {
            if (attachInfo == null) {
                Field ai = View.class.getDeclaredField("mAttachInfo");
                ai.setAccessible(true);
                drawingTime = ai.getType().getDeclaredField("mDrawingTime");
                drawingTime.setAccessible(true);
                attachInfo = ai;
            }
            Object info = attachInfo.get(root);
            if (info != null) drawingTime.setLong(info, android.os.SystemClock.uptimeMillis());
        } catch (Throwable t) { Log.w(TAG, "drawing time: " + t); }
    }

    /** Whether `decor` or a window over it has a running view animation. */
    static boolean animating(View decor) {
        if (hasAnimation(decor)) return true;
        for (Win win : windows) if (hasAnimation(win.root)) return true;
        return false;
    }

    private static boolean hasAnimation(View v) {
        if (v.getVisibility() != View.VISIBLE && v.getAnimation() == null) return false;
        if (v.getAnimation() != null && !v.getAnimation().hasEnded()) return true;
        if (v instanceof ViewGroup) {
            ViewGroup g = (ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) if (hasAnimation(g.getChildAt(i))) return true;
        }
        return false;
    }

    private static void windowFocus(View root, boolean has) {
        try {
            Field ai = View.class.getDeclaredField("mAttachInfo");
            ai.setAccessible(true);
            Object info = ai.get(root);
            if (info != null) {
                Field f = info.getClass().getDeclaredField("mHasWindowFocus");
                f.setAccessible(true);
                f.setBoolean(info, has);
                f = info.getClass().getDeclaredField("mInTouchMode");
                f.setAccessible(true);
                f.setBoolean(info, true);
            }
            root.dispatchWindowFocusChanged(has);
        } catch (Throwable t) { Log.w(TAG, "window focus: " + t); }
    }

    static void dump() {
        for (Win win : windows) {
            Log.i(TAG, "window " + win.frame + " flags=" + Integer.toHexString(win.lp.flags) + " dim=" + win.lp.dimAmount + " alpha=" + win.lp.alpha);
            MiniRuntime.dumpViews(win.root, 1);
        }
    }

    static void draw(Canvas canvas) {
        for (Win win : windows) {
            if (win.has(WindowManager.LayoutParams.FLAG_DIM_BEHIND))
                canvas.drawColor(Math.round(255 * Math.max(0, Math.min(1, win.lp.dimAmount))) << 24);
            int save = canvas.save();
            canvas.translate(win.frame.left, win.frame.top);
            canvas.clipRect(0, 0, win.frame.width(), win.frame.height());
            beginDraw(win.root);
            win.root.draw(canvas);
            canvas.restoreToCount(save);
        }
        Toasts.draw(canvas, canvas.getWidth(), canvas.getHeight());
    }

    private static Win focusTarget() {
        for (int i = windows.size() - 1; i >= 0; i--)
            if (!windows.get(i).has(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE)) return windows.get(i);
        return null;
    }

    /** The window above the activity that has the focus, or null. */
    static View focusRoot() {
        Win win = focusTarget();
        return win == null ? null : win.root;
    }

    /** Whether the window that took the last key had a use for it. */
    static boolean keyHandled;

    /** True when a window took the key; the activity must not see it then. */
    static boolean key(KeyEvent event) {
        Win win = focusTarget();
        keyHandled = win != null && win.root.dispatchKeyEvent(event);
        return win != null;
    }

    /** True when a window took the touch. The window touched first keeps the whole gesture. */
    static boolean touch(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            touched = null;
            int x = (int) event.getX(), y = (int) event.getY();
            for (int i = windows.size() - 1; i >= 0 && touched == null; i--) {
                Win win = windows.get(i);
                if (win.has(WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE)) continue;
                if (win.frame.contains(x, y) || win.modal()) touched = win;
                else if (win.has(WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH)) {
                    MotionEvent outside = MotionEvent.obtain(event);
                    outside.setAction(MotionEvent.ACTION_OUTSIDE);
                    send(win, outside);
                    outside.recycle();
                }
            }
        }
        Win win = touched;
        if (win == null) return false;
        send(win, event);
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) touched = null;
        return true;
    }

    private static void send(Win win, MotionEvent event) {
        event.offsetLocation(-win.frame.left, -win.frame.top);
        win.root.dispatchTouchEvent(event);
        event.offsetLocation(win.frame.left, win.frame.top);
    }
}
