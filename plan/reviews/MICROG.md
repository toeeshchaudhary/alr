# ALR GMS provider (`alr-gms`)

Pure-Java, local implementation of a useful subset of the Google Play services
API surface. No Google binaries, no network calls, no app-specific code. The
classes live in ALR's bootstrap Java tree and are compiled into the same
`miniruntime.jar` as `MiniRuntime`, which the manager stages as
`/data/alr-framework/mini.jar`.

## Scope

Status meanings: **real** = working local behaviour; **synthetic** = returns a
made-up but documented local value; **stub** = accepts the call and does
nothing; **data** = value/constant type with no service behind it.

| Class | Behaviour | Status |
|---|---|---|
| `common.CommonStatusCodes` | GMS-compatible numeric codes and `getStatusCodeString` | data |
| `common.ConnectionResult` | All public constants, code, message, resolution, `startResolutionForResult`; `RESULT_SUCCESS` | data |
| `common.Status` | Implements `Result`; code/message/resolution; `isSuccess` = code <= 0 | data |
| `common.ApiException` | Checked wrapper around `Status` | data |
| `common.GoogleApiAvailabilityLight` | `isGooglePlayServicesAvailable` returns `SUCCESS`; canonical resolvable-error set; error strings; apk version 240000000 | real |
| `common.GoogleApiAvailability` | `getInstance`, availability, `isUserResolvableError`, `getErrorString`, `getErrorDialog`, `showErrorDialogFragment`, `showErrorNotification` (logs only) | real |
| `common.GooglePlayServicesUtil` | Deprecated static facade delegating to `GoogleApiAvailability` | real |
| `common.api.GoogleApiClient` | `Builder` (`addApi`, callbacks, listeners, scopes, account, handler, popups, `enableAutoManage`), async `connect`, `disconnect`, `reconnect`, `blockingConnect`, `isConnected/isConnecting`, callback registration, `execute(PendingResult)` | real (in-process) |
| `common.api.Api` + `ApiOptions` | Typed API key; `NoOptions`, `HasOptions`, `NotRequiredOptions`, `Optional`, `HasAccountOptions` | data |
| `common.api.ApiMetadata`, `Availability`, `Scope` | Metadata interface, availability interface, OAuth scope value | data |
| `common.api.PendingResult` | `await`, timed `await`, `setResultCallback` (+ timed), `cancel`, `isCanceled`, `getStatus` | real (contract) |
| `common.api.Result`, `ResultCallback`, `ConnectionCallbacks`, `OnConnectionFailedListener` | Interfaces used by clients | data |
| `tasks.Task` | Success/failure state, `addOnSuccess/Failure/CompleteListener` (default, `Executor`, `Activity` overloads), `isComplete/isSuccessful`, `getResult(Class)`, `getException` | real |
| `tasks.TaskCompletionSource` | `setResult/setException`, `trySetResult/trySetException`, `getTask` | real |
| `tasks.Tasks` | `forResult`, `forException`, `call`, `whenAll`, `whenAllComplete`, `whenAllSuccess`, `await` (+ timeout), `awaitUninterruptedly`, `getException` | real |
| `tasks.OnSuccessListener`, `OnFailureListener`, `OnCompleteListener`, `CancellationToken` | Listener interfaces; minimal token type used by location signatures | data |
| `location.LocationServices` | `API`, fused/settings/activity-recognition client factories | real |
| `location.FusedLocationProviderClient` | `getLastLocation`, `getCurrentLocation`, `requestLocationUpdates`, `removeLocationUpdates`, `setMockMode`, `setMockLocation`, `getLocationAvailability` over `LocationManager` | real when a provider exists, otherwise unavailable |
| `location.LocationRequest` | Legacy setters and `Builder` (interval, fastest, priority, displacement, max wait, num updates, expiration) + getters | data |
| `location.LocationResult`, `LocationAvailability`, `LocationCallback` | Result containers and callback base | data |
| `location.SettingsClient`, `LocationSettingsRequest`, `LocationSettingsResult` | Settings check always returns `Status.RESULT_SUCCESS`; request builder is real | stub/real |
| `location.ActivityRecognitionClient` | Requests accepted, no events are ever delivered | stub |
| `auth.GoogleAuthUtil` | Deterministic local tokens per account/scope, `getAccountId`, `clearToken`, `invalidateAndRefreshToken` | synthetic |
| `auth.GoogleAuthException` | Checked auth failure | data |
| `auth.api.signin.GoogleSignIn` | `getClient`, `getLastSignedInAccount`, `hasPermissions`, `requestPermissions`, `signOut`, `getStatusCode` | synthetic |
| `auth.api.signin.GoogleSignInClient` | Sign-in `Intent`, `signOut`, `revokeAccess`, `silentSignIn`, `getLastSignedInAccount`, permissions | synthetic |
| `auth.api.signin.GoogleSignInOptions` | `DEFAULT_SIGN_IN`, scope constants, `Builder` (email/id/profile/id-token/server-auth-code/account/hosted domain) | data |
| `auth.api.signin.GoogleSignInAccount` | Id, email, display name, photo URI, `Account`, id token, auth code, granted scopes | synthetic |
| `auth.api.signin.GoogleSignInResult`, `GoogleSignInStatusCodes` | Result wrapper and 12500-family codes | data |
| `dynamic.ObjectWrapper`, `dynamic.IObjectWrapper` | Plain in-process holder; `wrap/create/unwrap/unsafeUnwrap` | real (non-binder) |
| `common.internal.Preconditions` | `checkNotNull`, `checkArgument`, `checkState`, `checkHandlerThread` | real |

Deliberately **not** implemented: the `zz*` implementation classes,
`common.internal` internals beyond `Preconditions`, AIDL/binder interfaces,
Google's signing identity, Play Store, Play Integrity/SafetyNet, remote OAuth
and account services, real activity recognition, and GMS resources
(`createPackageContext("com.google.android.gms")` will not find a resource APK).
`ErrorDialogFragment` is omitted (the availability helper builds an
`AlertDialog` directly), as is `GoogleAuthUtil.getBlockingGoogleAuthToken`
(hidden API whose descriptor is not modelled) and rare `GoogleApiClient.Builder`
hooks such as `setResultStore`. There is no GMS `Executor` type: task overloads
take `java.util.concurrent.Executor`.

## Wiring and class loading

`main.rs` shows the chain:

- `framework_probe_locked` copies the helper jar to
  `<sysroot>/data/alr-framework/mini.jar` and sets
  `CLASSPATH=/data/alr-framework/mini.jar` for `app_process64`
  (`main.rs` line ~3649).
- `BOOTCLASSPATH` comes from `/data/classpath.env` (derive_classpath) and is
  exported before the runtime starts (`main.rs` lines ~2543-2546).
- The app APK is launched by `ActivityThread`/`LoadedApk`; the app's classes
  are loaded by its own `PathClassLoader` (`bindApplication`, `LaunchActivityItem`).

`CLASSPATH` creates the runtime's system/application loader, which is what
loads `alr.MiniRuntime`. It is **not guaranteed** to be an ancestor of the
app's `PathClassLoader`: depending on the framework version, `LoadedApk`
parents the app loader on the boot class loader (or on the system loader's
parent) so that apps do not see server-side classes. Class loading is
parent-first, so the GMS classes are visible to the app only if `mini.jar` is
on an ancestor of that loader.

The robust wiring is therefore:

1. Keep `mini.jar` on `CLASSPATH` for `MiniRuntime`.
2. Append it to `BOOTCLASSPATH` for launches that need the provider, because
   every app loader ultimately delegates to the boot class loader.

Exact change if the lead's probe shows `NoClassDefFoundError` with
`CLASSPATH` alone: in `framework_probe_locked`, next to
`("CLASSPATH", cp_path.as_str())`, add a `BOOTCLASSPATH` entry built from the
inherited value:

```rust
let boot_with_gms = format!(
    "{}:{}",
    std::env::var("BOOTCLASSPATH").unwrap_or_default(),
    cp_path
);
// in the `extra` array:
("BOOTCLASSPATH", boot_with_gms.as_str()),
```

Do **not** use `-cp` for this: `app_process64`'s `-cp`/`CLASSPATH` only selects
the runtime loader, not the app's `PathClassLoader`. `BOOTCLASSPATH` is read
when the runtime is created and is the only classpath list guaranteed to be an
ancestor of the app loader. Adding the jar to both lists is safe for
parent-first loading; the lead should confirm on the target ART build.

## Package-manager view (`MiniRuntime.java` patch)

`ALR_MICROG=0` disables the GMS package view; the default is enabled. When
enabled:

- `getPackageInfo("com.google.android.gms", ...)` returns package
  `com.google.android.gms`, versionCode `240000000`, versionName
  `24.0.0-alr`, a non-empty deterministic signature array, and an
  `ApplicationInfo` with `sourceDir=/data/alr-framework/mini.jar`, `enabled=true`,
  `targetSdkVersion=36`, `uid=0` (the provider is hosted in the app process,
  not a separate sandbox).
- `getApplicationInfo("com.google.android.gms", ...)` returns the same
  `ApplicationInfo`.
- `getInstalledPackages`/`getInstalledPackagesAsUser` (transaction numbers
  resolved reflectively from `IPackageManager$Stub`, so no AOSP ordering is
  hardcoded) return the hosted app plus GMS, written as a `ParceledListSlice`
  on Android 11+.
- `getPackagesForUid(0)` returns both packages; other uids keep the old
  single-package answer.

The signature is deliberately **not** Google's. Apps that pin Google's
certificate will reject it, which is correct: this is not Google Play
services. The full modified file is `MiniRuntime.java.new`; the diff:

```diff
--- a/MiniRuntime.java
+++ b/MiniRuntime.java
@@ -53,6 +53,18 @@
 
     private static final String TAG = "ALRMini";
 
+    // The GMS-compatible provider has no APK of its own; these values make
+    // getPackageInfo("com.google.android.gms") plausible for apps that gate
+    // features on Play services being installed. ALR_MICROG=0 restores the
+    // pre-provider view of the package manager (default is enabled).
+    static final String GMS_PACKAGE = "com.google.android.gms";
+    static final int GMS_VERSION_CODE = 240000000;
+    static final String GMS_VERSION_NAME = "24.0.0-alr";
+
+    static boolean microgEnabled() {
+        return !"0".equals(System.getenv("ALR_MICROG"));
+    }
+
     static void setField(Object obj, String name, Object value) {
         Class<?> c = obj.getClass();
         while (c != null) {
@@ -262,6 +274,92 @@
         setField(appInfo, "splitPublicSourceDirs", dirs);
     }
 
+    /**
+     * ApplicationInfo for the in-process GMS-compatible provider.
+     *
+     * <p>There is no GMS APK: the classes are part of mini.jar, so sourceDir
+     * points at that jar. The uid matches the hosted app because the provider
+     * runs in the same process; this is not a privileged system package.
+     */
+    static ApplicationInfo makeGmsAppInfo() {
+        ApplicationInfo appInfo = new ApplicationInfo();
+        appInfo.packageName = GMS_PACKAGE;
+        appInfo.processName = GMS_PACKAGE;
+        appInfo.sourceDir = "/data/alr-framework/mini.jar";
+        appInfo.publicSourceDir = appInfo.sourceDir;
+        appInfo.dataDir = "/data/alr-gms";
+        appInfo.nativeLibraryDir = "/data/alr-gms/lib";
+        setField(appInfo, "credentialProtectedDataDir", appInfo.dataDir);
+        setField(appInfo, "deviceProtectedDataDir", appInfo.dataDir);
+        appInfo.className = null;
+        appInfo.uid = 0; // same sandbox as the hosted app
+        appInfo.targetSdkVersion = 36;
+        appInfo.minSdkVersion = 24;
+        appInfo.compileSdkVersion = 36;
+        appInfo.enabled = true;
+        appInfo.flags = ApplicationInfo.FLAG_HAS_CODE;
+        setField(appInfo, "versionCode", GMS_VERSION_CODE);
+        setField(appInfo, "versionName", GMS_VERSION_NAME);
+        return appInfo;
+    }
+
+    /**
+     * Deterministic, clearly non-Google signature. Apps that pin Google's
+     * certificate will (correctly) reject it; apps that only require a
+     * non-empty signature array keep working.
+     */
+    static android.content.pm.Signature[] gmsSignatures() {
+        try {
+            java.security.MessageDigest md = java.security.MessageDigest.getInstance("SHA-256");
+            byte[] digest = md.digest("alr-gms self-signed placeholder"
+                    .getBytes(java.nio.charset.StandardCharsets.UTF_8));
+            return new android.content.pm.Signature[] {
+                new android.content.pm.Signature(digest)
+            };
+        } catch (Throwable t) {
+            return new android.content.pm.Signature[0];
+        }
+    }
+
+    static PackageInfo makeGmsPackageInfo() {
+        PackageInfo pi = new PackageInfo();
+        pi.packageName = GMS_PACKAGE;
+        pi.versionCode = GMS_VERSION_CODE;
+        pi.versionName = GMS_VERSION_NAME;
+        pi.applicationInfo = makeGmsAppInfo();
+        pi.signatures = gmsSignatures();
+        pi.firstInstallTime = 0;
+        pi.lastUpdateTime = 0;
+        return pi;
+    }
+
+    /** PackageInfo for the hosted app, shared by getPackageInfo and getInstalledPackages. */
+    static PackageInfo makeHostedPackageInfo(String pkg, String apk) {
+        PackageInfo pi = new PackageInfo();
+        pi.packageName = pkg;
+        pi.versionCode = 1;
+        pi.versionName = "1.0";
+        pi.applicationInfo = makeAppInfo(pkg, apk);
+        pi.splitNames = alrSplitNames();
+        return pi;
+    }
+
+    /**
+     * Android 11+ returns ParceledListSlice from the package manager, older
+     * versions return a plain typed list. Target here is API 36, so the slice
+     * is written reflectively and a plain list is only a last resort.
+     */
+    static void writePackageList(Parcel reply, java.util.List<PackageInfo> packages) {
+        try {
+            Class<?> slice = Class.forName("android.content.pm.ParceledListSlice");
+            Object value = slice.getConstructor(java.util.List.class).newInstance(packages);
+            ((android.os.Parcelable) value).writeToParcel(reply, 0);
+        } catch (Throwable t) {
+            Log.w(TAG, "ParceledListSlice unavailable, writing a plain package list", t);
+            reply.writeTypedList(packages);
+        }
+    }
+
     // DeviceConfig registers observers even for immutable framework settings.
     // There is no settings writer in this runtime, so no notifications arise.
     static Binder makeContentService() throws Exception {
@@ -509,6 +607,24 @@
                 }
             };
 
+            // Resolve the installed-package transaction numbers from the running
+            // framework instead of hardcoding AOSP's ordering, which shifts
+            // between releases. Missing fields leave the old behaviour intact.
+            int installedTxn = -1;
+            int installedAsUserTxn = -1;
+            try {
+                installedTxn = (Integer) getStatic(
+                        Class.forName("android.content.pm.IPackageManager$Stub"),
+                        "TRANSACTION_getInstalledPackages");
+            } catch (Throwable ignored) {}
+            try {
+                installedAsUserTxn = (Integer) getStatic(
+                        Class.forName("android.content.pm.IPackageManager$Stub"),
+                        "TRANSACTION_getInstalledPackagesAsUser");
+            } catch (Throwable ignored) {}
+            final int installedPackagesTxn = installedTxn;
+            final int installedPackagesAsUserTxn = installedAsUserTxn;
+
             final Binder pkgSvc = new Binder() {
                 @Override
                 protected boolean onTransact(int code, Parcel data, Parcel reply, int flags)
@@ -516,25 +632,33 @@
                     Log.i(TAG, "package txn code=" + code);
                     data.enforceInterface("android.content.pm.IPackageManager");
                     if (code == 3) {
-                        data.readString();
+                        String requested = data.readString();
                         data.readLong();
                         data.readInt();
-                        PackageInfo pi = new PackageInfo();
-                        pi.packageName = pkg;
-                        pi.versionCode = 1;
-                        pi.versionName = "1.0";
-                        pi.applicationInfo = makeAppInfo(pkg, apk);
-                        pi.splitNames = alrSplitNames();
+                        PackageInfo pi = microgEnabled() && GMS_PACKAGE.equals(requested)
+                                ? makeGmsPackageInfo() : makeHostedPackageInfo(pkg, apk);
                         reply.writeNoException();
                         reply.writeTypedObject(pi, 0);
                         return true;
                     }
                     if (code == 9) {
-                        data.readString();
+                        String requested = data.readString();
                         data.readLong();
                         data.readInt();
+                        ApplicationInfo info = microgEnabled() && GMS_PACKAGE.equals(requested)
+                                ? makeGmsAppInfo() : makeAppInfo(pkg, apk);
                         reply.writeNoException();
-                        reply.writeTypedObject(makeAppInfo(pkg, apk), 0);
+                        reply.writeTypedObject(info, 0);
+                        return true;
+                    }
+                    if ((installedPackagesTxn >= 0 && code == installedPackagesTxn)
+                            || (installedPackagesAsUserTxn >= 0
+                                    && code == installedPackagesAsUserTxn)) {
+                        java.util.List<PackageInfo> packages = new java.util.ArrayList<>();
+                        packages.add(makeHostedPackageInfo(pkg, apk));
+                        if (microgEnabled()) packages.add(makeGmsPackageInfo());
+                        reply.writeNoException();
+                        writePackageList(reply, packages);
                         return true;
                     }
                     if (code == 11) {
@@ -563,9 +687,14 @@
                         return true;
                     }
                     if (code == 20) {
-                        data.readInt();
+                        int uid = data.readInt();
+                        // The GMS provider is hosted in the app's sandbox, so a
+                        // uid lookup legitimately returns both packages.
+                        String[] names = microgEnabled() && uid == 0
+                                ? new String[] { pkg, GMS_PACKAGE }
+                                : new String[] { pkg };
                         reply.writeNoException();
-                        reply.writeStringArray(new String[] { pkg });
+                        reply.writeStringArray(names);
                         return true;
                     }
                     if (code == 105) {
```

## How to test

The lead builds and measures; nothing below was run on ART here.

1. Build the helper jar (repo layout):
   `bash scripts/build-java-helpers.sh`
   It compiles every `.java` under `alr/platform/bootstrap/java` with
   `javac --release 17 -cp ~/.cache/alr/tools/android36.jar`, packs the class
   tree, and runs D8 into `$ALR_BOOTSTRAP_CACHE/miniruntime.jar`.
2. Compile and dex the probe together with the provider:
   ```
   javac --release 17 -cp ~/.cache/alr/tools/android36.jar -d /tmp/gms-probe \
       fixture/GmsProbe.java $(find java -name '*.java')
   jar cf /tmp/gms-probe-classes.jar -C /tmp/gms-probe .
   java -cp ~/.cache/alr/tools/r8.jar com.android.tools.r8.D8 --min-api 36 \
       --output /tmp/gms-probe.jar /tmp/gms-probe-classes.jar
   ```
3. Run it on ART:
   `alr art --sysroot <android-sysroot> /tmp/gms-probe.jar GmsProbe`
   Expected: the `GmsProbe ...` lines ending in `GmsProbe PASS`.
   Alternatively set `ALR_FRAMEWORK_JAR=/tmp/gms-probe.jar` and
   `ALR_FRAMEWORK_MAIN=GmsProbe` and run `alr framework probe --sysroot ...`.
4. Package-manager check: launch an unmodified APK that calls
   `getPackageInfo("com.google.android.gms", 0)` (or use a tiny probe APK) with
   `alr framework activity <apk> --sysroot ...`, once with `ALR_MICROG` unset
   and once with `ALR_MICROG=0`; compare the logged version and presence.
5. Classloader check: if step 3 fails with `NoClassDefFoundError` for a
   `com.google.android.gms.*` class while `CLASSPATH` contains `mini.jar`,
   apply the `BOOTCLASSPATH` change above and repeat.

## Evidence (local only)

- All provider sources and `fixture/GmsProbe.java` compile with
  `javac --release 17 -cp ~/.cache/alr/tools/android36.jar` (javac 27,
  no errors).
- The updated `build-java-helpers.sh` was exercised in a staged copy of the
  repo layout and produced a 50 KB `miniruntime.jar` containing
  `classes.dex` via D8.
- `GmsProbe` ran to `GmsProbe PASS` on a desktop JVM with `android36.jar` as
  stubs (the stubbed `android.*` calls are the ones the code deliberately
  degrades around). It has **not** been run on ART, with a real Activity, or
  with an APK.

## Risks

- **Signature pinning.** Our signature is not Google's; apps using
  `checkSignatures` or certificate hashes will reject the package.
  `PackageInfo.signingInfo` is left null (only the legacy `signatures` array is
  filled), so API 28+ code that reads `signingInfo` may treat the package as
  unsigned.
- **Version checks.** `240000000` is plausible for 2026 but arbitrary; apps
  requiring a newer GMS version will still report outdated.
- **Internal classes.** Real GMS apps reference `com.google.android.gms.
  common.internal.zz*`, binder/AIDL interfaces, and resource IDs. Those will
  throw `NoClassDefFoundError`/`NoSuchMethodError`; the provider is a subset,
  not a drop-in GMS replacement.
- **AIDL shape.** `IObjectWrapper` is a plain interface, not `IInterface`;
  `Status`, `LocationResult` and `LocationAvailability` are not `Parcelable`.
  Code that parcels them or calls `Stub.asInterface` will fail.
- **Task failure type.** `Task.getResult()` on a failed task throws
  `IllegalStateException` with the cause; GMS throws its internal
  `RuntimeExecutionException`. Code catching that exact type will differ.
- **Overload gaps.** `enableAutoManage(FragmentActivity, ...)` needs androidx,
  which is not on the bootstrap classpath; only the `Activity` overload
  exists. Some newer APIs have other overloads we did not model.
- **No Play Store / remote services.** Anything that resolves errors through
  the Play Store, performs OAuth, Play Integrity/SafetyNet, or expects server
  data cannot work.
- **Resources.** `mini.jar` has no GMS resources; `createPackageContext` for
  GMS will not behave like the real APK.
- **Package-manager assumptions.** The `getInstalledPackages` transaction
  constants are resolved reflectively; if a name differs, only the old
  single-package behaviour remains. `ParceledListSlice` construction is also
  reflective.
- **Classpath.** `CLASSPATH` alone may not reach the app loader; see the
  `BOOTCLASSPATH` section.
- **Synthetic auth.** Tokens and accounts are fake and must never be trusted as
  real credentials; there is no network code in the provider.
- **Location.** Without a provider or permission the client reports
  unavailable; it never fabricates a fix (it may return a 0,0 default from
  `getCurrentLocation`, which callers should treat as unknown).

## Remaining work

- Confirm classloader visibility on the target ART build and choose
  `CLASSPATH` vs `BOOTCLASSPATH` from evidence.
- Confirm the `IPackageManager` transaction numbers and `ParceledListSlice`
  shape against Android 16; add `getPackageUid`/`checkSignatures` only if a
  real app needs them.
- Triage real APKs to grow the API surface (and add `FragmentActivity`
  overloads if androidx ever joins the bootstrap classpath).
- Implement a real sign-in result flow if an app needs `startActivityForResult`
  behaviour, or document the intent-only stub more loudly.
- Add `Parcelable` implementations where apps actually parcel results.
- Run the fixture under ART and a soak test with an unmodified APK before
  enabling anything beyond the current default-safe local stubs.
