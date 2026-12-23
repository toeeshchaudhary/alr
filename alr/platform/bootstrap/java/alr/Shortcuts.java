package alr;

import android.content.pm.ShortcutInfo;
import android.os.Binder;
import android.os.Parcel;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** Launcher shortcuts. No launcher shows them, so they are only kept, because apps read back what they set. */
final class Shortcuts {
    private static final int MOST = 15, DYNAMIC = 2; // ShortcutManager.FLAG_MATCH_DYNAMIC
    private static final Map<String, ShortcutInfo> SET = new LinkedHashMap<>();

    static Binder service() {
        return SystemStubs.service("shortcut", "android.content.pm.IShortcutService", (m, data, reply) -> {
            data.readString(); // package
            synchronized (SET) {
                switch (m) {
                    case "setDynamicShortcuts": case "addDynamicShortcuts": case "updateShortcuts": {
                        List<?> given = Desktop.slice(data);
                        if (m.startsWith("set")) SET.clear();
                        for (Object o : given) put((ShortcutInfo) o, !m.startsWith("update"));
                        reply.writeNoException();
                        reply.writeBoolean(true);
                        return true;
                    }
                    case "pushDynamicShortcut":
                        put(data.readTypedObject(ShortcutInfo.CREATOR), true);
                        reply.writeNoException();
                        return true;
                    case "removeDynamicShortcuts": case "removeLongLivedShortcuts": case "disableShortcuts": {
                        List<String> ids = data.createStringArrayList();
                        if (ids != null) SET.keySet().removeAll(ids);
                        reply.writeNoException();
                        return true;
                    }
                    case "removeAllDynamicShortcuts":
                        SET.clear();
                        reply.writeNoException();
                        return true;
                    case "getShortcuts": {
                        boolean dynamic = (data.readInt() & DYNAMIC) != 0;
                        reply.writeNoException();
                        SystemStubs.writeSlice(reply, dynamic ? new ArrayList<>(SET.values()) : new ArrayList<>());
                        return true;
                    }
                    case "getMaxShortcutCountPerActivity": return number(reply, MOST);
                    case "getRemainingCallCount": return number(reply, 10);
                    case "getIconMaxDimensions": return number(reply, 192);
                    default: return false; // pinning: not supported
                }
            }
        });
    }

    private static boolean number(Parcel reply, int n) {
        reply.writeNoException();
        reply.writeInt(n);
        return true;
    }

    private static void put(ShortcutInfo s, boolean add) {
        if (s == null || !add && !SET.containsKey(s.getId())) return;
        SET.remove(s.getId());
        SET.put(s.getId(), s);
        while (SET.size() > MOST) SET.remove(SET.keySet().iterator().next());
    }
}
