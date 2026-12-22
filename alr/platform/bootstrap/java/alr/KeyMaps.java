package alr;

import android.os.Parcel;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * The built-in "Virtual" keyboard (device -1) every Android device has. Its character map comes from the
 * image's /system/usr/keychars/Virtual.kcm; the framework only accepts maps through a parcel, so the file
 * is parsed here and handed over in that form.
 */
final class KeyMaps {
    private static final String TAG = "ALRKeyMaps";
    private static final String KCM = "/system/usr/keychars/Virtual.kcm";
    private static final String[] TYPES = {"UNKNOWN", "NUMERIC", "PREDICTIVE", "ALPHA", "FULL", "SPECIAL_FUNCTION"};
    private static final Object[][] META = {
        {"shift", 0x1}, {"lshift", 0x41}, {"rshift", 0x81}, {"alt", 0x2}, {"lalt", 0x12}, {"ralt", 0x22},
        {"sym", 0x4}, {"fn", 0x8}, {"ctrl", 0x1000}, {"lctrl", 0x3000}, {"rctrl", 0x5000},
        {"meta", 0x10000}, {"lmeta", 0x30000}, {"rmeta", 0x50000},
        {"capslock", 0x100000}, {"numlock", 0x200000}, {"scrolllock", 0x400000}};
    private static InputDevice virtual;

    private static final class Key {
        int label, number;
        /** {metaState, character, fallback, replacement}, most specific first. */
        final List<int[]> behaviors = new ArrayList<>();
    }

    static synchronized InputDevice virtualKeyboard() {
        if (virtual == null) {
            try {
                Class<?> builder = Class.forName("android.view.InputDevice$Builder");
                Object b = builder.getConstructor().newInstance();
                set(b, "setId", KeyCharacterMap.VIRTUAL_KEYBOARD);
                set(b, "setName", "Virtual");
                set(b, "setDescriptor", "a718a782d34bc767f4689c232d64d527998ea7fd");
                set(b, "setSources", InputDevice.SOURCE_KEYBOARD | InputDevice.SOURCE_DPAD);
                set(b, "setKeyboardType", InputDevice.KEYBOARD_TYPE_ALPHABETIC);
                set(b, "setKeyCharacterMap", load());
                virtual = (InputDevice) builder.getMethod("build").invoke(b);
            } catch (Throwable t) { Log.w(TAG, "no virtual keyboard: " + t); }
        }
        return virtual;
    }

    /** A standard game controller, described the way the kernel's Xbox pad driver appears on a phone. */
    static InputDevice gamepad(int id, int[] axes) {
        try {
            Class<?> builder = Class.forName("android.view.InputDevice$Builder");
            Object b = builder.getConstructor().newInstance();
            int sources = InputDevice.SOURCE_GAMEPAD | InputDevice.SOURCE_JOYSTICK;
            set(b, "setId", id);
            set(b, "setGeneration", 1);
            set(b, "setName", "Microsoft X-Box 360 pad");
            set(b, "setVendorId", 0x045e);
            set(b, "setProductId", 0x028e);
            set(b, "setControllerNumber", 1);
            set(b, "setExternal", true);
            set(b, "setDescriptor", "alr-controller-1");
            set(b, "setSources", sources);
            set(b, "setKeyboardType", InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC);
            set(b, "setKeyCharacterMap", empty());
            for (java.lang.reflect.Method m : builder.getMethods()) {
                if (!m.getName().equals("addMotionRange")) continue;
                for (int axis : axes) {
                    boolean trigger = axis == android.view.MotionEvent.AXIS_LTRIGGER || axis == android.view.MotionEvent.AXIS_RTRIGGER;
                    m.invoke(b, axis, InputDevice.SOURCE_JOYSTICK, trigger ? 0f : -1f, 1f, 0f, 0f, 0f);
                }
            }
            return (InputDevice) builder.getMethod("build").invoke(b);
        } catch (Throwable t) { Log.w(TAG, "no controller: " + t); return null; }
    }

    private static void set(Object builder, String method, Object value) throws Exception {
        for (java.lang.reflect.Method m : builder.getClass().getMethods())
            if (m.getName().equals(method)) m.invoke(builder, value);
    }

    private static KeyCharacterMap empty() throws Exception {
        java.lang.reflect.Method m = KeyCharacterMap.class.getDeclaredMethod("obtainEmptyMap", int.class);
        m.setAccessible(true);
        return (KeyCharacterMap) m.invoke(null, KeyCharacterMap.VIRTUAL_KEYBOARD);
    }

    private static KeyCharacterMap load() throws Exception {
        try {
            KeyCharacterMap map = parse(java.nio.file.Files.readAllLines(java.nio.file.Paths.get(KCM)));
            if (map.get(KeyEvent.KEYCODE_A, KeyEvent.META_SHIFT_ON) == 'A') return map;
            Log.w(TAG, "key character map format not recognised; using an empty one");
        } catch (Throwable t) { Log.w(TAG, KCM + " unusable: " + t); }
        return empty();
    }

    private static KeyCharacterMap parse(List<String> lines) throws Exception {
        int type = 0;
        Map<Integer, Key> keys = new LinkedHashMap<>();
        Key key = null;
        for (String raw : lines) {
            String line = raw.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            if (key == null) {
                String[] w = line.split("\\s+");
                if (w[0].equals("type")) type = java.util.Arrays.asList(TYPES).indexOf(w[1]);
                else if (w[0].equals("key") && !w[1].equals("usage")) {
                    int code = keyCode(w[1]);
                    key = new Key();
                    if (code != KeyEvent.KEYCODE_UNKNOWN) keys.put(code, key);
                }
            } else if (line.equals("}")) {
                Collections.reverse(key.behaviors); // the last rule that matches wins
                key = null;
            } else {
                int colon = line.indexOf(':');
                property(key, line.substring(0, colon), line.substring(colon + 1).trim());
            }
        }
        Parcel p = Parcel.obtain();
        try {
            // libinput's KeyCharacterMap::writeToParcel, preceded by the Java object's device id.
            p.writeInt(KeyCharacterMap.VIRTUAL_KEYBOARD);
            p.writeInt(1); // has a native map
            Parcel.class.getMethod("writeString8", String.class).invoke(p, KCM);
            p.writeInt(type);
            p.writeInt(0); // no layout overlay
            p.writeInt(keys.size());
            for (Map.Entry<Integer, Key> e : keys.entrySet()) {
                p.writeInt(e.getKey());
                p.writeInt(e.getValue().label);
                p.writeInt(e.getValue().number);
                for (int[] b : e.getValue().behaviors) {
                    p.writeInt(1);
                    for (int v : b) p.writeInt(v);
                }
                p.writeInt(0);
            }
            for (int i = 0; i < 3; i++) p.writeInt(0); // key remapping, scan codes, usage codes
            p.setDataPosition(0);
            return KeyCharacterMap.CREATOR.createFromParcel(p);
        } finally { p.recycle(); }
    }

    /** Key names such as "9" are names, not numbers. */
    private static int keyCode(String name) {
        return KeyEvent.keyCodeFromString("KEYCODE_" + name);
    }

    private static void property(Key key, String names, String value) {
        int[] b = new int[4];
        if (value.startsWith("'")) b[1] = character(value);
        else if (value.startsWith("fallback ")) b[2] = keyCode(value.split("\\s+")[1]);
        else if (value.startsWith("replace ")) b[3] = keyCode(value.split("\\s+")[1]);
        for (String name : names.split(",")) {
            name = name.trim();
            if (name.equals("label")) { key.label = b[1]; continue; }
            if (name.equals("number")) { key.number = b[1]; continue; }
            int[] rule = b.clone();
            if (!name.equals("base"))
                for (String part : name.split("\\+"))
                    for (Object[] m : META) if (m[0].equals(part.trim())) rule[0] |= (Integer) m[1];
            key.behaviors.add(rule);
        }
    }

    private static int character(String quoted) {
        char c = quoted.charAt(1);
        if (c != '\\') return c;
        char e = quoted.charAt(2);
        switch (e) {
            case 'n': return '\n';
            case 't': return '\t';
            case 'u': return Integer.parseInt(quoted.substring(3, 7), 16);
            default: return e;
        }
    }
}
