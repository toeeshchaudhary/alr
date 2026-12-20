# Repeat-launch startup trace and minimal cache design

Scope: unchanged installed APKs, `main.rs` (`run_installed_framework`,
`cmd_framework_activity`, `run_engine_art`, `run_dalvik_uid`) and the two build
scripts. This is launch-work accounting only; the 19–20 Dec frame results do
not say anything about startup cost.

## What happens on every launch today

### `alr run <pkg> --engine framework`

1. `run_installed_framework` takes the per-package lock and holds it for the
   whole run. It reads `app.json`, runs `analyze_package` over every installed
   APK (ZIP, manifest, resources, DEX, ELF and mandatory signature checks), and
   compares package, versionCode, signer certs, split names/count and base
   `signature.verified` with the record.
2. `cmd_framework_activity` runs `bash scripts/build-java-helpers.sh` every
   launch. The script exits early only when `miniruntime.jar` is newer than
   `MiniRuntime.java`; the process spawn still happens and the timestamp key
   ignores `android36.jar`, `r8.jar`, `javac`, the script and flags.
3. Under `.alr-framework.lock` (held through presentation), it deletes
   `data/alr-framework/split-*.apk`, copies every split, then copies the base
   APK to `data/alr-framework/app.apk`, every launch.
4. It removes `data/alr-app/<pkg>/lib` and re-extracts every `lib/<abi>/*.so`
   from all APKs into it. The existing-file equality check is dead because the
   directory was just removed. For a native game this repeats the largest
   extraction on the launch path.
5. `framework_probe_locked` regenerates and writes `PropServ.dex`
   (`build_propserv`), copies `miniruntime.jar` to `mini.jar`, reads
   `libpropserv.so`, and clears `dev/__properties__` except `property_info`
   (apparently required by propserv's `O_EXCL` initialisation). `run_dalvik_uid`
   takes the sysroot-wide `.alr-art.lock`, writes `libpropserv.so` into
   `data/alr-run/framework-probe/lib`, rewrites `ld.config.txt` before and after
   the run, then deletes the lib directory. The lock serialises all launches on
   that sysroot, including different packages.

### `alr run --engine art`

`run_engine_art` reads all DEX and native `.so` bytes from the APKs, deletes
`data/alr-run/<pkg>`, rewrites `launcher.dex` and `app-N.dex`, and
`run_dalvik_uid` rewrites and then deletes the native lib directory and
rewrites `ld.config.txt` twice. The interpreter engine similarly re-reads all
DEX/libs into memory each launch.

### Scripts (setup only, not each launch)

- `build-java-helpers.sh`: one-time `javac`/`d8` on a timestamp miss. No lock,
  so concurrent launches can both build. `r8.jar`/`android36.jar` are fetched
  on existence only (no hash or atomic download); a truncated file sticks.
- `bootstrap-framework.sh`: `propgen` depends only on `propgen_main.cpp` mtime
  (not `propgen_stubs.cpp`, AOSP sources or compiler); `build_so` checks source,
  script and map mtimes but not compiler/headers/flags; `alr-vk-host` is always
  rebuilt when `ALR_BUILD_VULKAN_BRIDGE=1`. OpenSL header hashes are verified on
  each call but are small and setup-only.

### Avoidable work

Avoidable: per-launch APK/split copies, native-lib extraction, DEX/launcher
staging, repeated `PropServ.dex`/jar writes and lib staging, the bash script
spawn (and timestamp misses), and whole-run serialisation on framework/ART
locks. Unavoidable: signature verification (reads every APK byte) and fresh
frame/input/property reset needed by the current runtime.

Hash work: do not add a separate whole-APK content-hash pass if it can be
combined with the already mandatory signature-verification read. Hash each APK
at most once per launch. Do not re-hash extracted libraries; the APK content
key already identifies their bytes. Signature checks are never skipped: no
cache hit is accepted unless every base and split signature verified and
matches the installed record this launch.

## Minimal cache design

Two content-addressed, immutable caches; both are generic and app-independent.

- **Stage cache** (per sysroot, e.g. `data/alr-cache/stage/<key>/`):
  `app.apk`, `split-0.apk`, ..., and `lib/<abi>/*.so` (conflict rule: same
  name with different bytes across base/splits is an error, as today).
- **Helper/tool cache** (existing `$ALR_BOOTSTRAP_CACHE`): keyed
  `miniruntime-<key>.jar` plus a small stamp; similarly content-keyed
  `PropServ.dex` and `ld.config.txt` text if wanted.

Each cache entry contains a `stamp` written last (JSON or line format) with:
schema version, key, relative file list and sizes (and output hash for small
jars). A directory without a valid matching stamp is ignored and rebuilt.
Write all files into a temporary sibling directory, then atomically rename the
stamp (or directory) into place; readers never observe partial entries.

**Placement without changing guest paths:** each run already has its own
user/mount namespace. Bind-mount the immutable keyed stage directory over
`/data/alr-framework` and the keyed lib directory over `/data/alr-app/<pkg>/lib`
inside the run namespace (same mechanism as app storage), alongside the
`app.apk` path. Every launch then sees fixed guest paths, concurrent launches
can use different keys, and `.alr-framework.lock`/`.alr-art.lock` are needed
only to populate/validate caches, not held through presentation. Release the
package lock after staging/signature validation; the stage is immutable.
`ld.config.txt` for a per-run lib path can be rendered into the run's mount
namespace instead of rewriting and restoring the shared sysroot file. If bind
mounts are not available, per-run keyed paths plus a generic `ALR_*_DIR`
environment variable require a small MiniRuntime/launcher change.

## Correctness keys and invalidation

**APK stage key** = schema constant + package + selected ABI + ordered list of
parts: base `(role=base, SHA-256 of APK bytes)`, then each split in the staged
order `(role=split, split name, SHA-256 of APK bytes)`. Include split name and
order because classpath order and duplicate-library conflict handling depend on
them, and include ABI because only one ABI's libraries are extracted.

- Any byte change to base or any split changes the key, regardless of
  versionCode, signer certificate, filename or mtime. Same signer/version can
  sign different bytes, and the install command can reject same-name/same-
  version reinstalls, so the registry record is not a content identity.
- Add/remove/rename/reorder splits changes the key; stale `split-N.apk` files
  cannot leak because each key has its own directory.
- A new sysroot ABI or cache layout/parser change bumps schema or ABI and
  misses cleanly.
- An interrupted build has no stamp and is rebuilt. Missing/short files fail
  stamp size checks. Optional full output hashes catch cache corruption for
  small artifacts; do not add a per-launch hash of large `.so` files.
- Prune old keys only when no run can hold them (e.g. install/uninstall, or
  best-effort after taking the key's build lock); never delete a directory a
  running guest may open lazily.

**Helper key** = schema + SHA-256 of `MiniRuntime.java`,
`build-java-helpers.sh`, `android36.jar`, `r8.jar` + `javac` identity/release
+ D8 min-api and flags. Check the stamp before spawning bash; a valid hit skips
the script process entirely. Download tools atomically to temp and verify
pinned SHA-256 values before use so a bad download cannot poison the key.
`PropServ.dex`/launcher keys include the ALR version/build helper, not APK
content; launcher key also includes the activity class name.

## Concurrency

Use a `flock` per cache key (`<cache>/locks/<key>.lock`). Double-check the
stamp after acquiring it, build into a unique temp dir on the same filesystem,
write files, then publish the stamp/rename atomically; on a lost rename race,
verify the winner's stamp and discard the temp dir. Readers take no build lock
once the stamp is valid. Keep per-package lock only through record/signature
validation and staging, and replace the sysroot-wide framework/ART lock hold
with per-run mounts; SIGTERM/kill leaves an incomplete temp dir that is ignored
and cleaned lazily.

## Verification and open items

Test: run the same unchanged package twice and trace `openat`/write syscalls or
`strace -c`; the second launch must not copy/extract APKs or libs, run
`javac`/`d8`, write `PropServ.dex`, or rewrite the shared `ld.config.txt`, and
must still perform signature verification. Then test a re-signed changed APK
with one flipped byte and same timestamps, split add/remove/rename/reorder,
deleted/corrupt stamp, an interrupted build, and simultaneous launches of the
same and different packages; compare lib hashes, logs and output frames against
the uncached first launch. Also strace a tampered APK to confirm rejection
before any cache hit.

Untested assumptions: the `alr_apk` API can expose or share the signature
verification read for the content hash; identity details of the bind mount
mechanism used by `sys::mount_app_storage`; whether ART/dalvikvm writes beside
classpath DEX files (if so, keep those per-run writable, not in the immutable
cache); file ownership/permissions of host-created cache dirs inside the
user-namespace chroot; and whether MiniRuntime/launcher currently hard-codes
`data/alr-framework`/`data/alr-app` paths (bind mounts avoid needing a Java
change).
