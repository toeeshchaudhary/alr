package alr;

import java.util.Arrays;

// Host-side checks use only paths that do not instantiate Android SDK stubs.
public final class PackageVisibilityTest {
    public static void main(String[] args) {
        String pkg = "org.example.host";
        boolean enabled = Boolean.parseBoolean(args[0]);
        assert MiniRuntime.microgStaged() == enabled;
        assert MiniRuntime.packageInfoFor("org.example.absent", pkg, "") == null;
        assert MiniRuntime.applicationInfoFor(null, pkg, "") == null;
        assert MiniRuntime.packagesForUid(12345, pkg) == null;
        assert Arrays.equals(MiniRuntime.packagesForUid(1000, pkg), new String[]{"android"});
        String[] expected = new String[]{pkg};
        assert Arrays.equals(MiniRuntime.packagesForUid(0, pkg), expected);
        { // Even with a staged path there is no Android archive parser on a desktop JVM.
            assert MiniRuntime.packageInfoFor(MiniRuntime.GMS_PACKAGE, pkg, "") == null;
            assert MiniRuntime.applicationInfoFor(MiniRuntime.GMS_PACKAGE, pkg, "") == null;
        }
    }
}
