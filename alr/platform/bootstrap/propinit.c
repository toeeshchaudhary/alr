typedef struct JNIEnv_ { void** functions; } JNIEnv_;
typedef struct JavaVM_ { void** functions; } JavaVM_;
extern int __system_property_area_init(void);
extern int __system_property_add(const char* name, unsigned int namelen, const char* value, unsigned int valuelen);
extern int open(const char*, int, ...);
extern int access(const char*, int);
extern long write(int, const void*, unsigned long);
extern int snprintf(char*, unsigned long, const char*, ...);
extern int close(int);
extern void* fopen(const char*, const char*);
extern char* fgets(char*, int, void*);
extern int fclose(void*);
static unsigned slen(const char* s) { unsigned n = 0; while (s[n]) n++; return n; }
static int logfd = -1;
static void L(const char* s) { if (logfd >= 0) write(logfd, s, slen(s)); }
static void add(const char* n, unsigned nl, const char* v, unsigned vl) {
    int r = __system_property_add(n, nl, v, vl);
    if (r != 0) {
        char b[300]; int k = snprintf(b, sizeof b, "addfail %s -> %d\n", n, r); write(logfd, b, k);
    }
}
static void addz(const char* n, const char* v) { add(n, slen(n), v, slen(v)); }
static int has_prefix(const char* s, const char* prefix) {
    while (*prefix && *s == *prefix) { s++; prefix++; }
    return !*prefix;
}
// `only`: load just the names that start with it; 0 loads all.
static void load_props(const char* path, const char* only) {
    void* f = fopen(path, "re");
    if (!f) { char b[200]; int k = snprintf(b, sizeof b, "no %s\n", path); write(logfd, b, k); return; }
    char line[1024];
    while (fgets(line, sizeof line, f)) {
        unsigned len = slen(line);
        while (len > 0 && (line[len-1] == '\n' || line[len-1] == '\r')) line[--len] = 0;
        if (len == 0 || line[0] == '#') continue;
        char* eq = 0;
        for (unsigned i = 0; i < len; i++) if (line[i] == '=') { eq = &line[i]; break; }
        if (!eq) continue;
        *eq = 0;
        if (only && !has_prefix(line, only)) continue;
        char* val = eq + 1;
        add(line, slen(line), val, slen(val));
    }
    fclose(f);
}
#include "identity.h"
int JNI_OnLoad(JavaVM_* vm, void* reserved) {
    (void)vm; (void)reserved;
    logfd = open("/data/propinit.log", 1 | 64 | 512, 0644);
    int rc = __system_property_area_init();
    char b[128]; int k = snprintf(b, sizeof b, "area_init -> %d\n", rc); write(logfd, b, k);
    // overrides / essentials first
    alr_identity(addz); // ABI list + device identity (identity.h); before build.prop
    addz("ro.zygote", "zygote64");
    // libcutils ashmem (CursorWindow, SharedMemory) only uses memfd when this is set; there is no /dev/ashmem here.
    addz("sys.use_memfd", "true");
    addz("ro.dalvik.vm.native.bridge", "0");
    // Tell libc to use the mmap property-area protocol (version 2) instead of talking
    // to init's /dev/socket/property_service, which is absent in a standalone chroot.
    addz("ro.property_service.version", "2");
    // Emulator/GSI HAL selection (init.ranchu.rc normally sets these from bootconfig).
    {
        // GLES goes through ANGLE (on the Vulkan HAL) whenever the host Vulkan bridge is
        // available; the emulator EGL driver needs goldfish pipes that do not exist here.
        // ALR_EGL overrides (e.g. ALR_EGL=emulation).
        extern char *getenv(const char *);
        const char *egl = getenv("ALR_EGL");
        if (!egl || !egl[0]) {
            const char *hv = getenv("ALR_HOST_VULKAN");
            int host = hv && hv[0] == '1' && !hv[1] &&
                       access("/vendor/lib64/hw/vulkan.alrhost.so", 4) == 0 &&
                       access("/system/lib64/libEGL_angle.so", 4) == 0;
            egl = host ? "angle" : "emulation";
        }
        addz("ro.hardware.egl", egl);
    }
    int software_vk = access("/vendor/lib64/hw/vulkan.alr.so", 4) == 0 &&
                      access("/vendor/lib64/libvk_swiftshader.so", 4) == 0;
    extern char *getenv(const char *);
    const char *mode = getenv("ALR_HOST_VULKAN");
    int host_vk = mode && mode[0] == '1' && !mode[1] &&
                  access("/vendor/lib64/hw/vulkan.alrhost.so", 4) == 0;
    addz("ro.hardware.vulkan", host_vk ? "alrhost" : (software_vk ? "alr" : "ranchu"));
    addz("ro.opengles.version", "196610");
    addz("ro.cpuvulkan.version", "4206592");
    addz("ro.hardware.gralloc", "ranchu");
    // MiniRuntime has no SurfaceFlinger display event connection.
    // Let Choreographer schedule callbacks on the Looper timer instead.
    addz("debug.choreographer.vsync", "false");
    // everything from the image's build.prop files
    load_props("/system/build.prop", 0);
    load_props("/vendor/build.prop", 0);
    // How ART must run to match the image's precompiled framework: which garbage collector. The rest of
    // these files is the emulator's identity and features ALR does not have.
    load_props("/product/etc/build.prop", "ro.dalvik.");
    load_props("/system_ext/etc/build.prop", "ro.dalvik.");
    addz("sys.boot_completed", "1");
    close(logfd);
    return 0x00010006;
}
