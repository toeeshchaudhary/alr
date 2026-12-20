# GMS provider probe (`alr-gms`)

The provider sources in `alr/platform/bootstrap/java/com/google/android/gms/`
are test doubles compiled only into this probe.

GmsProbe is a headless smoke test. Build it with the provider classes into one
dex/jar and run it as the framework main class:

```sh
mkdir -p /tmp/gmsprobe/classes
javac --release 17 -cp ~/.cache/alr/tools/android36.jar -d /tmp/gmsprobe/classes \
  scripts/gms-probe/GmsProbe.java $(find alr/platform/bootstrap/java/com -name '*.java')
jar --create --file /tmp/gmsprobe/classes.jar -C /tmp/gmsprobe/classes .
java -cp ~/.cache/alr/tools/r8.jar com.android.tools.r8.D8 --min-api 36 \
  --output /tmp/gmsprobe /tmp/gmsprobe/classes.jar
mkdir -p /tmp/gmsprobe/j && cp /tmp/gmsprobe/classes.dex /tmp/gmsprobe/j/ \
  && jar --create --file /tmp/gmsprobe/probe.jar -C /tmp/gmsprobe/j classes.dex
ALR_FRAMEWORK_JAR=/tmp/gmsprobe/probe.jar ALR_FRAMEWORK_MAIN=GmsProbe \
  ./alr/target/release/alr framework probe --sysroot ~/.cache/alr/android16-arm64/sysroot
```

Expected (last probe log lines): `GmsProbe availability=0 resolvable=true ...`,
`client connected=true callbacks=1`, `pending delivered=true code=0`,
`tasks result=7 listener=nine combined=2`, `location ... lastComplete=true callback=true`,
`signin account=true email=true unknown=false`, `auth accountId=true`,
`dynamic roundtrip=true`, `PASS`.

The normal runtime excludes the synthetic client classes. APKs load their own
libraries. See the [microG staging guide](../../plan/MICROG.md) for the real provider path.
The old ALR_MICROG=1 flag is ignored.

Run `bash scripts/gms-probe/test-isolation.sh` to check the normal helper DEX
and package visibility with the metadata switch unset, disabled and enabled.
