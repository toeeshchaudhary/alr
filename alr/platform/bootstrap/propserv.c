/* Android 16 property-service daemon (bionic JNI_OnLoad library).
 * Runs inside real ART (PropServ.dex loads libpropserv.so); initializes the Bionic
 * property area in a freshly generated /dev/__properties__, loads build.prop files and
 * serves the property_service SETPROP/SETPROP2 protocol on /dev/socket/property_service. */
typedef unsigned int u32;
typedef unsigned long ulong;
extern int __system_property_area_init(void);
extern int __system_property_add(const char*, unsigned, const char*, unsigned);
extern const void* __system_property_find(const char*);
extern int __system_property_update(void*, const char*, unsigned);
extern int socket(int, int, int);
extern int bind(int, const void*, unsigned);
extern int listen(int, int);
extern int accept(int, void*, unsigned*);
extern long read(int, void*, ulong);
extern long write(int, const void*, ulong);
extern int close(int);
extern int unlink(const char*);
extern int open(const char*, int, ...);
extern int access(const char*, int);
extern int chmod(const char*, unsigned);
extern void* fopen(const char*, const char*);
extern char* fgets(char*, int, void*);
extern int fclose(void*);
extern ulong strlen(const char*);
extern void* __errno(void);

static int logfd = -1;
static unsigned slen(const char* s) { unsigned n = 0; while (s[n]) n++; return n; }
static void slog(const char* s) { if (logfd >= 0) write(logfd, s, slen(s)); }
static void slog2(const char* a, const char* b, int rc) {
    char buf[256]; int i = 0;
    while (a && *a && i < 240) buf[i++] = *a++;
    buf[i++] = '=';
    while (b && *b && i < 250) buf[i++] = *b++;
    buf[i++] = ' '; buf[i++] = 'r'; buf[i++] = 'c'; buf[i++] = '=';
    if (rc < 0) { buf[i++] = '-'; rc = -rc; }
    if (rc == 0) buf[i++] = '0';
    else { char t[12]; int k = 0; while (rc && k < 11) { t[k++] = '0' + (rc % 10); rc /= 10; } while (k) buf[i++] = t[--k]; }
    buf[i++] = '\n';
    if (logfd >= 0) write(logfd, buf, i);
}
static void addz(const char* n, const char* v) {
    int r = __system_property_add(n, slen(n), v, slen(v));
    if (r != 0) slog2("addfail", n, r);
}
#include "identity.h"
static int has_prefix(const char* s, const char* prefix) {
    while (*prefix && *s == *prefix) { s++; prefix++; }
    return !*prefix;
}
// `only`: load just the names that start with it; 0 loads all.
static void load_props(const char* path, const char* only) {
    void* f = fopen(path, "re");
    if (!f) { slog("no "); slog(path); slog("\n"); return; }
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
        addz(line, eq + 1);
    }
    fclose(f);
}
static int read_full(int fd, void* buf, unsigned n) {
    char* p = (char*)buf; unsigned got = 0;
    while (got < n) {
        long r = read(fd, p + got, n - got);
        if (r <= 0) return -1;
        got += (unsigned)r;
    }
    return 0;
}
static int set_prop(const char* name, const char* value) {
    unsigned nl = slen(name), vl = slen(value);
    const void* pi = __system_property_find(name);
    int rc;
    if (pi) rc = __system_property_update((void*)pi, value, vl);
    else rc = __system_property_add(name, nl, value, vl);
    slog2("set", name, rc);
    return rc;
}
struct sockaddr_un { unsigned short sun_family; char sun_path[108]; };
int JNI_OnLoad(void* vm, void* reserved) {
    (void)vm; (void)reserved;
    logfd = open("/data/propserv.log", 0x241, 0644);
    int rc = __system_property_area_init();
    slog2("area_init", "propserv", rc);
    alr_identity(addz); // ABI list + device identity (identity.h); before build.prop
    addz("ro.zygote", "zygote64");
    // libcutils ashmem (CursorWindow, SharedMemory) only uses memfd when this is set; there is no /dev/ashmem here.
    addz("sys.use_memfd", "true");
    // PackageInstaller sessions take plain files instead of talking FileBridge over a socket.
    addz("fw.revocable_fd", "true");
    addz("ro.dalvik.vm.native.bridge", "0");
    addz("ro.property_service.version", "2");
    addz("media.c2.hal.selection", "aidl"); // there is no hwservicemanager for the HIDL codecs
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
    // PropServ recreates the property area on every framework launch.
    addz("debug.choreographer.vsync", "false");
    load_props("/system/build.prop", 0);
    load_props("/vendor/build.prop", 0);
    // How ART must run to match the image's precompiled framework: which garbage collector. The rest of
    // these files is the emulator's identity and features ALR does not have.
    load_props("/product/etc/build.prop", "ro.dalvik.");
    load_props("/system_ext/etc/build.prop", "ro.dalvik.");
    addz("sys.boot_completed", "1");
    unlink("/dev/socket/property_service");
    int s = socket(1, 1, 0);
    if (s < 0) { slog("socket fail\n"); }
    struct sockaddr_un a; a.sun_family = 1;
    const char* p = "/dev/socket/property_service";
    unsigned i = 0; while (p[i]) { a.sun_path[i] = p[i]; i++; } a.sun_path[i] = 0;
    if (bind(s, &a, sizeof a) != 0) slog("bind fail\n");
    listen(s, 16);
    chmod("/dev/socket/property_service", 0666);
    slog("propserv listening\n");
    for (;;) {
        int c = accept(s, 0, 0);
        if (c < 0) continue;
        u32 cmd = 0;
        if (read_full(c, &cmd, 4) != 0) { close(c); continue; }
        if (cmd == 0x00020001u) {
            char name[256], val[4096];
            u32 nl = 0, vl = 0;
            if (read_full(c, &nl, 4) != 0 || nl >= sizeof name) { close(c); continue; }
            if (read_full(c, name, nl) != 0) { close(c); continue; }
            name[nl] = 0;
            if (read_full(c, &vl, 4) != 0 || vl >= sizeof val) { close(c); continue; }
            if (read_full(c, val, vl) != 0) { close(c); continue; }
            val[vl] = 0;
            int r = set_prop(name, val) == 0 ? 0 : 0xff;
            write(c, &r, 4);
        } else if (cmd == 1) {
            char buf[200]; buf[0] = 0;
            if (read_full(c, buf, 184) == 0) {
                buf[92] = 0; buf[184] = 0;
                set_prop(buf, buf + 92);
            }
        }
        close(c);
    }
    return 0x00010006;
}
