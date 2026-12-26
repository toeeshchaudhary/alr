# Experimental microG and performance pass · 20 December 2026

The live build remains unchanged. The later YouTube trials used private Android sysroots. The provider path is experimental and disabled by default.

## Provider setup

Use the standard com.google.android.gms APK from the [microG release](https://github.com/microg/GmsCore/releases/tag/v0.3.18.252432). The pinned version used here is 0.3.18.252432. The following configuration applies to the staged framework engine. It does not enable host networking or install anything.

```sh
export ALR_MICROG_APK=/path/to/com.google.android.gms-252432036.apk
export ALR_MICROG_SHA256=1094fa60ace2367ac52bd08d1bd4f33fa8144ba930e355121b28234b8ebbf382
```

Unset both variables for the normal path. ALR_MICROG=1 no longer invents a package or signature. The standalone test doubles stay out of the runtime DEX.

The manager verifies the file digest, APK signature, pinned microG certificate, package name, split status and native ABI. The staged archive, exported action index, libraries and data directory are unique to the launch. The manager removes them on normal shutdown and handled errors. A forced manager kill may leave files. A fresh extraction and verification can cost startup time.

The framework code starts a separate app_process64 under the same sandbox, uses Android's archive metadata and requests real service creation and binding via IApplicationThread. The client receives the binder published by the service. Routing is restricted to package-scoped or explicit requests for exported, enabled services without a required permission. The action index is a simplified resolver. It cannot reproduce Android's full intent filter matching. The current implementation creates a separate service token per connection and lacks persistent service process management.

**Use trusted test APKs only.** The provider shares the sandbox and Linux identity of the hosted app. The package-manager UID is logical. This arrangement cannot protect credentials from the client. Do not enter account credentials. There is no persistent account store, signature substitution, push daemon, Google account integration, Play Store or Play Integrity implementation. The [microG prerequisites](https://github.com/microg/GmsCore/wiki/Prerequisites) include signature compatibility that this runtime does not provide. Clients enforcing the Google certificate can reject the real microG signer.

## Offline verification

- The official archive matched the published SHA-256 and passed the APK verifier. The manifest declared 39 exported services. Only the subset meeting the routing checks is eligible.
- Cargo passed nine APK tests and 20 manager tests excluding two audio tests. The separate opt-in archive test passed against the official binary and checked staging, native library extraction, action indexing and cleanup.
- Java compilation and D8 succeeded. The package visibility checks confirmed missing and disabled behavior on a host JVM. Eleven Android 16 Binder method shapes matched the installed framework DEX. This checks method descriptors only.
- The Vulkan host and ARM guest compiled. ALR_VK_BATCH_IO=1 now uses 256 KiB read-ahead and bypasses the extra copy for large reads. ALR_VK_CACHE_COPY_CB=1 enables four reusable copy command buffers. The CPU-side cache test verified three misses in 300 alternating accesses, eviction and invalidation. This is a unit test, not an FPS result.

```sh
cargo test --offline --manifest-path alr/Cargo.toml --bin alr microg:: -- --include-ignored
bash scripts/gms-probe/test-isolation.sh
python3 scripts/gms-probe/check-framework.py "$ALR_ANDROID_SYSROOT_ARM64/system/framework/framework.jar"
cc -Wall -Wextra -O2 alr/bridges/graphics/vk/tests/copy_cache_test.c -o /tmp/alr-cache-test
/tmp/alr-cache-test
```

## Remaining release checks

Exercise a client with its own Google SDK and verify both unavailable-service and successful Binder callbacks. Confirm provider initialization, library loading, crash handling, reconnect and shutdown. Test protected services and ambiguous intents for rejection. Validate provider isolation before any account use. Measure cache hit rate, correctness during resize and device loss, per-phase presented FPS and tail latency under actual GPU load before enabling either optimization by default.

## YouTube startup trial, 2026-12-20

Stock YouTube 20.40.45 (1557278144), Android 16 ARM64, Cortex-A76, microG
0.3.18.252432. The APK SHA-256 was
`b7659da492a1ebd8bd7cea2909be4ee1f58e00a2586d65a1c91b2e1e5ec6acd1`.
Tests used a private sysroot and no account or host networking.

* Both baseline runs (with and without microG) failed in Application.onCreate
  at Process.setThreadPriority. Both used the old launcher selector.
* A temporary guest preload ignored denied nice changes on the process's
  own threads. This exposed DisplayEventReceiver initialization error -19.
* With the preload, debug.choreographer.vsync=false and launcher alias
  resolution, ALR selected com.google.android.apps.youtube.app.watchwhile.MainActivity.
  Android logged a missing appops service and YouTube crashed calling
  AppOpsManager.startWatchingActive on null. Neither diagnostic workaround
  is enabled in the live runtime.
* The provider received a bindApplication request. A successful GMS client
  connection, home screen and playback remain unverified.

## Framework compatibility follow-up

Run framework setup again after updating native helpers. Use a separate
ARM64 sysroot for tests. With the two provider variables above, run

```sh
alr framework setup --sysroot "$SYSROOT"
ALR_BEST_EFFORT_PRIORITY=1 alr framework activity --sysroot "$SYSROOT" "$APK" --window --seconds 30
```

The priority helper first calls the kernel. It treats permission failures
for the caller's own threads as advisory, leaving the real nice value
unchanged. It grants no host privileges. An explicit ALR_TARGET_PRELOAD
takes precedence. The runtime sets debug.choreographer.vsync=false during
both setup and property service startup because PropServ recreates the area
on launch. This selects timer scheduling without a SurfaceFlinger connection.

AppOps supports startWatchingActive, stopWatchingActive and a negative
isOperationActive response. No operations are tracked and no callbacks are
delivered. Unsupported requests raise SecurityException.

With these changes YouTube registered its AppOps watcher and attempted to
start MainActivity. The SDK reported GooglePlayServicesMissingManifestValueException.
MiniRuntime now reads the hosted archive's application metadata via Android
PackageManager at bind time and copies it into ApplicationInfo.

The next ARM64 run with microG no longer logged the missing manifest value.
CronetInit crashed calling ConnectivityManager.getActiveNetwork() on a null
manager. Implement a connectivity service with accurate disconnected state
before testing network access. No successful GMS binding, visible YouTube
home screen, account sign-in or playback was verified.

Validation used the offline Rust workspace suite (71 passed, one ignored),
nine Python tests and the standalone runtime DEX and package visibility checks.

## Sign in with Google from other apps, 2026-12-26

The provider beside an app shares its sandbox, and the AccountManager and PackageManager it asks run in the app's own
process. So an account must never be there. The sign-in window is a second run of microG, as the hosted app, in its
own sandbox (`alr/manager/src/google.rs`, `java/alr/GoogleSignIn.java`):

1. The app starts `GOOGLE_SIGN_IN` or `ASSISTED_SIGNIN` (directly or through a PendingIntent of the provider). The
   intent goes to the package desk as a parcel. Nothing else of microG's can be opened this way.
2. The desk starts `alr __google` with the app's name. It runs in a view of the sysroot: links to Android, and its own
   `data`, `dev`, `linkerconfig` and `storage`, bound over the real ones in its mount namespace. One sysroot still
   has one app; the view has its own lock.
3. In the window PackageManager knows one other package, the asking app, from the registry's verified APK. It is also
   what getCallingActivity() answers, which microG compares with the package named in the request.
4. The activity's result goes back as a parcel.

Checked with a test app on play-services-auth 21.3.0 and Credential Manager 1.5.0: classic sign-in, One Tap, Credential
Manager and AuthorizationClient each open the window. Cancelling reaches the app, and so does Google's refusal of an
invalid test account. The signature sent to Google was that of the APK. From the app, during a sign-in: no account
file under /data, /dev, /storage or any /proc/N/root, none of the window's processes, no accounts, a request in the
name of the Play Store refused (DEVELOPER_ERROR), microG's settings and login screens not opened.

Done by hand on 2026-12-26: a sign-in with a real account in one real app. Open: more real apps; silentSignIn, GoogleAuthUtil.getToken and silent authorize(), which the
provider without an account answers with "sign-in required".
