package alr;

import android.util.Log;

import java.io.File;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The compatibility service's part in starting an app. Android ships a list of its behaviour changes with the
 * target SDK from which each applies; a process is told at start which of them are off for it, and takes
 * every other one to be on.
 */
final class CompatChanges {
    private static final Pattern CHANGE = Pattern.compile("<compat-change\\b([^>]*)>");
    private static final Pattern ATTRIBUTE = Pattern.compile("(\\w+)=\"([^\"]*)\"");

    static long[] disabledFor(int targetSdk) {
        List<File> dirs = new ArrayList<>();
        dirs.add(new File("/system/etc/compatconfig"));
        dirs.add(new File("/system_ext/etc/compatconfig"));
        File[] apexes = new File("/apex").listFiles();
        if (apexes != null) for (File a : apexes) dirs.add(new File(a, "etc/compatconfig"));
        java.util.TreeSet<Long> off = new java.util.TreeSet<>();
        for (File dir : dirs) {
            File[] files = dir.listFiles();
            if (files == null) continue;
            for (File f : files) {
                try {
                    String xml = new String(Files.readAllBytes(f.toPath()), java.nio.charset.StandardCharsets.UTF_8);
                    for (Matcher m = CHANGE.matcher(xml); m.find(); ) read(m.group(1), targetSdk, off);
                } catch (Exception e) { Log.w("ALRMini", "compat changes in " + f + ": " + e); }
            }
        }
        long[] ids = new long[off.size()]; // sorted: the reader searches by halves
        int n = 0;
        for (long id : off) ids[n++] = id;
        return ids;
    }

    private static void read(String attributes, int targetSdk, java.util.Set<Long> off) {
        long id = -1;
        int since = 0;
        boolean disabled = false;
        for (Matcher m = ATTRIBUTE.matcher(attributes); m.find(); ) {
            String value = m.group(2);
            switch (m.group(1)) {
                case "id": id = Long.parseLong(value); break;
                case "disabled": disabled = "true".equals(value); break;
                case "enableSinceTargetSdk": since = Integer.parseInt(value); break;
                case "enableAfterTargetSdk": since = Integer.parseInt(value) + 1; break;
                default:
            }
        }
        if (id >= 0 && (disabled || targetSdk < since)) off.add(id);
    }
}
