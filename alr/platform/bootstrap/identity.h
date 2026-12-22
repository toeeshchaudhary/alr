/* Device identity and ABI list, shared by propserv.c and propinit.c.
 *
 * Call before build.prop is loaded: property adds are first-writer-wins, so these replace the
 * emulator image's values (sdk_phone64 / userdebug / test-keys, ro.kernel.qemu=1), which apps read
 * as "emulator / rooted / debug build". Nothing here names a real vendor or device.
 *
 *   ALR_PROPS="k=v;k=v"   per-run overrides, applied first (so they win over everything)
 *   ALR_IDENTITY=emulator keep the image's emulator identity (A/B debugging)
 *   ALR_NATIVE_ABI=arm64-v8a  advertise arm64 next to x86_64 (the Tachyon native bridge path)
 */
extern char *getenv(const char *);

static int alr_streq(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}

static void alr_identity(void (*add)(const char *, const char *)) {
    const char *extra = getenv("ALR_PROPS");
    if (extra) {
        char buf[2048];
        unsigned n = 0;
        while (extra[n] && n < sizeof buf - 1) { buf[n] = extra[n]; n++; }
        buf[n] = 0;
        char *p = buf;
        while (*p) {
            char *item = p, *eq = 0;
            while (*p && *p != ';') { if (*p == '=' && !eq) eq = p; p++; }
            if (*p) *p++ = 0;
            if (eq) { *eq = 0; add(item, eq + 1); }
        }
    }

    const char *abi = getenv("ALR_NATIVE_ABI");
    const char *translator = getenv("ALR_TRANSLATOR"); // Tachyon is there for whoever needs it
    int arm64 = (abi && alr_streq(abi, "arm64-v8a")) || (translator && alr_streq(translator, "1"));
    add("ro.product.cpu.abi", "x86_64");
    add("ro.product.cpu.abilist64", arm64 ? "x86_64,arm64-v8a" : "x86_64");
    add("ro.product.cpu.abilist32", ""); // no 32-bit code runs here, as on current phones
    add("ro.product.cpu.abilist", arm64 ? "x86_64,arm64-v8a" : "x86_64");

    const char *mode = getenv("ALR_IDENTITY");
    if (mode && alr_streq(mode, "emulator")) {
        add("ro.debuggable", "1");
        add("ro.secure", "0");
        add("ro.kernel.qemu", "1");
        return;
    }
    /* Same Android build (id + incremental) as the image, as a release build of a generic phone. */
#define ALR_FP "alr/alr_phone/alr_phone:16/BE2A.250530.026.D1/13818094:user/release-keys"
#define ALR_DESC "alr_phone-user 16 BE2A.250530.026.D1 13818094 release-keys"
    add("ro.product.brand", "alr");
    add("ro.product.manufacturer", "ALR");
    add("ro.product.model", "ALR Phone");
    add("ro.product.name", "alr_phone");
    add("ro.product.device", "alr_phone");
    add("ro.build.product", "alr_phone");
    add("ro.build.characteristics", "default");
    add("ro.build.flavor", "alr_phone-user");
    add("ro.build.description", ALR_DESC);
    add("ro.build.display.id", ALR_DESC);
    static const char *parts[] = {"ro.build", "ro.system.build", "ro.vendor.build", "ro.product.build",
                                  "ro.system_ext.build"};
    for (unsigned i = 0; i < sizeof parts / sizeof *parts; i++) {
        static const char *keys[][2] = {{".fingerprint", ALR_FP}, {".type", "user"}, {".tags", "release-keys"}};
        for (unsigned k = 0; k < 3; k++) {
            char name[64];
            unsigned n = 0;
            for (const char *s = parts[i]; *s; s++) name[n++] = *s;
            for (const char *s = keys[k][0]; *s; s++) name[n++] = *s;
            name[n] = 0;
            add(name, keys[k][1]);
        }
    }
    add("ro.debuggable", "0");
    add("ro.secure", "1");
#undef ALR_FP
#undef ALR_DESC
}
