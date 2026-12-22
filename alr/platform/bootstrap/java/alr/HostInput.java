package alr;

import android.os.IBinder;
import android.util.Log;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyEvent;
import android.view.MotionEvent;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/** Turns the host window's touch and controller records into Android events. Main thread. */
final class HostInput {
    private static final String TAG = "ALRInput";
    static final int TOUCH = 2, PAD_KEY = 3, PAD_AXIS = 4, PAD_PRESENT = 5;
    private static final int PAD_ID = 1;

    // ---- touches: action byte = finger << 4 | down/up/move/cancel ----

    private static final int[] ids = new int[16];
    private static final float[] xs = new float[16], ys = new float[16];
    private static int count;
    private static long downTime;

    /** Null when the record changes nothing, such as a move of a finger that is not down. */
    static MotionEvent touch(int record, float x, float y, long now) {
        int id = record >> 4, action = record & 15, i = 0;
        while (i < count && ids[i] != id) i++;
        boolean known = i < count;
        if (action > MotionEvent.ACTION_CANCEL || known == (action == MotionEvent.ACTION_DOWN)) return null;
        if (!known) {
            if (count == ids.length) return null;
            if (count++ == 0) downTime = now;
            ids[i] = id;
        }
        xs[i] = x;
        ys[i] = y;
        int code = action;
        if (count > 1) {
            // With other fingers down, one coming or going is a "pointer" event that names it.
            if (action == MotionEvent.ACTION_DOWN) code = MotionEvent.ACTION_POINTER_DOWN | i << 8;
            else if (action != MotionEvent.ACTION_MOVE) code = MotionEvent.ACTION_POINTER_UP | i << 8;
        }
        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[count];
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[count];
        for (int n = 0; n < count; n++) {
            props[n] = new MotionEvent.PointerProperties();
            props[n].id = ids[n];
            props[n].toolType = MotionEvent.TOOL_TYPE_FINGER;
            coords[n] = new MotionEvent.PointerCoords();
            coords[n].x = xs[n];
            coords[n].y = ys[n];
            coords[n].pressure = coords[n].size = 1;
        }
        MotionEvent event = MotionEvent.obtain(downTime, now, code, count, props, coords, 0, 0, 1, 1, 0, 0,
                InputDevice.SOURCE_TOUCHSCREEN, 0);
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            count--;
            for (int n = i; n < count; n++) { ids[n] = ids[n + 1]; xs[n] = xs[n + 1]; ys[n] = ys[n + 1]; }
        }
        return event;
    }

    // ---- controller ----

    /** Android axis for each host axis, and a second name some games read triggers under. */
    private static final int[] AXES = {MotionEvent.AXIS_X, MotionEvent.AXIS_Y, MotionEvent.AXIS_Z, MotionEvent.AXIS_RZ,
            MotionEvent.AXIS_LTRIGGER, MotionEvent.AXIS_RTRIGGER, MotionEvent.AXIS_HAT_X, MotionEvent.AXIS_HAT_Y};
    private static final float[] axes = new float[AXES.length];
    private static final long[] keyDown = new long[256];
    private static volatile InputDevice pad;
    private static final List<IBinder> listeners = new ArrayList<>();

    static InputDevice pad() { return pad; }

    /** Buttons of a standard pad, as the window sends them (controls/keys.rs). Its d-pad is an axis. */
    static boolean padHas(int code) {
        return code >= KeyEvent.KEYCODE_BUTTON_A && code <= KeyEvent.KEYCODE_BUTTON_MODE
                && code != KeyEvent.KEYCODE_BUTTON_C && code != KeyEvent.KEYCODE_BUTTON_Z;
    }

    /** A controller record as an event, or null when there is nothing to deliver. */
    static InputEvent pad(int kind, int action, int a, int b, long now) {
        if (kind == PAD_PRESENT) { connect(action == 1); return null; }
        if (pad == null) return null;
        if (kind == PAD_KEY) {
            if (action > 1 || b >= keyDown.length) return null;
            boolean down = action == KeyEvent.ACTION_DOWN;
            if (down == (keyDown[b] != 0)) return null;
            long start = down ? now : keyDown[b];
            keyDown[b] = down ? now : 0;
            return new KeyEvent(start, now, action, b, 0, 0, PAD_ID, a, 0,
                    InputDevice.SOURCE_GAMEPAD);
        }
        if (kind != PAD_AXIS || action >= axes.length) return null;
        float value = Math.max(-1f, (short) a / 32767f);
        if (axes[action] == value) return null;
        axes[action] = value;
        MotionEvent.PointerProperties props = new MotionEvent.PointerProperties();
        props.id = 0;
        MotionEvent.PointerCoords coords = new MotionEvent.PointerCoords();
        for (int n = 0; n < AXES.length; n++) coords.setAxisValue(AXES[n], axes[n]);
        coords.setAxisValue(MotionEvent.AXIS_BRAKE, axes[4]);
        coords.setAxisValue(MotionEvent.AXIS_GAS, axes[5]);
        return MotionEvent.obtain(now, now, MotionEvent.ACTION_MOVE, 1, new MotionEvent.PointerProperties[]{props},
                new MotionEvent.PointerCoords[]{coords}, 0, 0, 1, 1, PAD_ID, 0, InputDevice.SOURCE_JOYSTICK, 0);
    }

    private static void connect(boolean on) {
        if (on == (pad != null)) return;
        java.util.Arrays.fill(axes, 0);
        java.util.Arrays.fill(keyDown, 0);
        pad = on ? KeyMaps.gamepad(PAD_ID, AXES) : null;
        Log.i(TAG, "controller " + (pad != null ? "connected" : "gone"));
        synchronized (listeners) {
            for (IBinder listener : new ArrayList<>(listeners)) tell(listener);
        }
    }

    static void listen(IBinder listener) {
        synchronized (listeners) { if (listener != null) listeners.add(listener); }
    }

    /** onInputDevicesChanged takes pairs of device id and generation. */
    private static void tell(IBinder listener) {
        try {
            int[] state = pad == null ? new int[]{-1, 1} : new int[]{-1, 1, PAD_ID, (int) (System.nanoTime() >>> 20 & 0xffffff)};
            Object proxy = Class.forName("android.hardware.input.IInputDevicesChangedListener$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, listener);
            for (Method m : proxy.getClass().getMethods())
                if (m.getName().equals("onInputDevicesChanged")) { m.setAccessible(true); m.invoke(proxy, (Object) state); }
        } catch (Throwable t) { Log.w(TAG, "device listener: " + t); }
    }
}
