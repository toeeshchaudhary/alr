/*
 * C test harness for libtachyon_bridge.so.
 *
 * Mirrors what ART's libnativebridge.so does: dlopen() the bridge, dlsym()
 * "NativeBridgeItf", then call the v8 NativeBridgeCallbacks table.
 *
 * Usage: harness <path to libtachyon_bridge.so> [path to arm64 fixture ELF]
 */
#include <dlfcn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef struct NativeBridgeNamespace NativeBridgeNamespace; /* opaque */

enum JNICallType {
  kJNICallTypeRegular = 1,
  kJNICallTypeCriticalNative = 2,
};

typedef struct NativeBridgeRuntimeCallbacks {
  const char* (*getMethodShorty)(void* env, void* mid);
  uint32_t (*getNativeMethodCount)(void* env, void* clazz);
  uint32_t (*getNativeMethods)(void* env, void* clazz, void* methods, uint32_t count);
} NativeBridgeRuntimeCallbacks;

typedef struct NativeBridgeRuntimeValues {
  const char* os_arch;
  const char* cpu_abi;
  const char* cpu_abi2;
  const char** supported_abis;
  int32_t abi_count;
} NativeBridgeRuntimeValues;

typedef bool (*NativeBridgeSignalHandlerFn)(int, void*, void*);

typedef struct NativeBridgeCallbacks {
  uint32_t version;
  bool (*initialize)(const NativeBridgeRuntimeCallbacks*, const char*, const char*);
  void* (*loadLibrary)(const char*, int);
  void* (*getTrampoline)(void*, const char*, const char*, uint32_t);
  bool (*isSupported)(const char*);
  const NativeBridgeRuntimeValues* (*getAppEnv)(const char*);
  bool (*isCompatibleWith)(uint32_t);
  NativeBridgeSignalHandlerFn (*getSignalHandler)(int);
  int (*unloadLibrary)(void*);
  const char* (*getError)(void);
  bool (*isPathSupported)(const char*);
  bool (*unused_initAnonymousNamespace)(const char*, const char*);
  NativeBridgeNamespace* (*createNamespace)(const char*, const char*, const char*, uint64_t,
                                            const char*, NativeBridgeNamespace*);
  bool (*linkNamespaces)(NativeBridgeNamespace*, NativeBridgeNamespace*, const char*);
  void* (*loadLibraryExt)(const char*, int, NativeBridgeNamespace*);
  NativeBridgeNamespace* (*getVendorNamespace)(void);
  NativeBridgeNamespace* (*getExportedNamespace)(const char*);
  void (*preZygoteFork)(void);
  void* (*getTrampolineWithJNICallType)(void*, const char*, const char*, uint32_t, int);
  void* (*getTrampolineForFunctionPointer)(const void*, const char*, uint32_t, int);
  bool (*isNativeBridgeFunctionPointer)(const void*);
} NativeBridgeCallbacks;

static int failures = 0;
#define CHECK(cond, what)                                                        \
  do {                                                                           \
    if (cond) {                                                                  \
      printf("PASS %s\n", what);                                                 \
    } else {                                                                     \
      printf("FAIL %s (line %d)\n", what, __LINE__);                             \
      failures++;                                                                \
    }                                                                            \
  } while (0)

static const char* mock_shorty(void* env, void* mid) {
  (void)env;
  (void)mid;
  return "V";
}
static uint32_t mock_count(void* env, void* clazz) {
  (void)env;
  (void)clazz;
  return 0;
}
static uint32_t mock_methods(void* env, void* clazz, void* methods, uint32_t count) {
  (void)env;
  (void)clazz;
  (void)methods;
  (void)count;
  return 0;
}

int main(int argc, char** argv) {
  if (argc < 2) {
    fprintf(stderr, "usage: %s <libtachyon_bridge.so> [arm64-fixture.so]\n", argv[0]);
    return 2;
  }
  void* handle = dlopen(argv[1], RTLD_NOW);
  if (!handle) {
    fprintf(stderr, "dlopen failed: %s\n", dlerror());
    return 2;
  }
  const NativeBridgeCallbacks* itf =
      (const NativeBridgeCallbacks*)dlsym(handle, "NativeBridgeItf");
  CHECK(itf != NULL, "dlsym NativeBridgeItf");
  if (!itf) return 1;

  CHECK(itf->version == 8, "version == 8");
  CHECK(sizeof(NativeBridgeCallbacks) == 168, "struct size 168");
  CHECK(itf->initialize && itf->loadLibrary && itf->getTrampoline && itf->isSupported &&
            itf->getAppEnv && itf->isCompatibleWith && itf->getSignalHandler &&
            itf->unloadLibrary && itf->getError && itf->isPathSupported &&
            itf->createNamespace && itf->linkNamespaces && itf->loadLibraryExt &&
            itf->getVendorNamespace && itf->getExportedNamespace && itf->preZygoteFork &&
            itf->getTrampolineWithJNICallType && itf->getTrampolineForFunctionPointer &&
            itf->isNativeBridgeFunctionPointer,
        "all callbacks non-null");

  const char* err0 = itf->getError();
  CHECK(err0 != NULL && err0[0] == '\0', "getError initially empty");

  NativeBridgeRuntimeCallbacks rcbs = {mock_shorty, mock_count, mock_methods};
  CHECK(!itf->initialize(NULL, "/tmp/tachyon-harness-cache", NULL), "initialize null isa rejected");
  CHECK(itf->initialize(&rcbs, "/tmp/tachyon-harness-cache", "arm64"), "initialize arm64");
  CHECK(itf->initialize(&rcbs, "/tmp/other", "arm64-v8a"), "initialize idempotent");

  CHECK(itf->isCompatibleWith(3), "isCompatibleWith(3)");
  CHECK(itf->isCompatibleWith(8), "isCompatibleWith(8)");
  CHECK(!itf->isCompatibleWith(0), "!isCompatibleWith(0)");
  CHECK(!itf->isCompatibleWith(9), "!isCompatibleWith(9)");

  const NativeBridgeRuntimeValues* env = itf->getAppEnv("arm64");
  CHECK(env != NULL, "getAppEnv(arm64)");
  if (env) {
    CHECK(strcmp(env->os_arch, "arm64") == 0, "os_arch == arm64");
    CHECK(strcmp(env->cpu_abi, "arm64-v8a") == 0, "cpu_abi == arm64-v8a");
    CHECK(env->cpu_abi2 == NULL, "cpu_abi2 == NULL");
    CHECK(env->abi_count == 3, "abi_count == 3");
    CHECK(env->supported_abis && strcmp(env->supported_abis[0], "arm64-v8a") == 0,
          "supported_abis[0] == arm64-v8a");
    CHECK(strcmp(env->supported_abis[1], "armeabi-v7a") == 0, "supported_abis[1]");
    CHECK(strcmp(env->supported_abis[2], "armeabi") == 0, "supported_abis[2]");
  }
  CHECK(itf->getAppEnv("x86_64") == NULL, "getAppEnv(x86_64) == NULL");

  CHECK(itf->isSupported("/data/app/foo/lib/arm64/libx.so"), "isSupported arm64 path");
  CHECK(!itf->isSupported("/data/app/foo/lib/x86_64/libx.so"), "!isSupported x86_64 path");
  CHECK(itf->isPathSupported("/system/lib64/arm64:/vendor/lib64/arm64"),
        "isPathSupported good");
  CHECK(!itf->isPathSupported("/system/lib64:/vendor/lib64/arm64"),
        "!isPathSupported mixed");

  CHECK(itf->getSignalHandler(11) == NULL, "getSignalHandler stub returns NULL");
  itf->preZygoteFork();
  CHECK(itf->unused_initAnonymousNamespace(NULL, NULL), "initAnonymousNamespace stub");

  void* missing = itf->loadLibrary("/nonexistent/arm64/libnope.so", 2);
  CHECK(missing == NULL, "loadLibrary missing returns NULL");
  const char* err1 = itf->getError();
  CHECK(err1 != NULL && strstr(err1, "libnope.so") != NULL, "getError mentions missing lib");

  NativeBridgeNamespace* ns = itf->createNamespace("harness-ns", "/tmp", "/tmp", 0, "", NULL);
  CHECK(ns != NULL, "createNamespace");
  CHECK(itf->linkNamespaces(ns, ns, "libfoo.so"), "linkNamespaces");
  CHECK(!itf->linkNamespaces(NULL, ns, "libfoo.so"), "!linkNamespaces(NULL)");
  CHECK(itf->getExportedNamespace("system") != NULL, "getExportedNamespace(system)");
  CHECK(itf->getVendorNamespace() != NULL, "getVendorNamespace");
  CHECK(itf->getExportedNamespace("nope") == NULL, "getExportedNamespace(nope) == NULL");

  CHECK(itf->unloadLibrary(NULL) != 0, "unloadLibrary(NULL) != 0");

  /* Raw function pointer trampoline; default Executor is Noop -> returns 0. */
  void* tp = itf->getTrampolineForFunctionPointer((const void*)0x1234, "V", 1,
                                                  kJNICallTypeRegular);
  CHECK(tp != NULL, "getTrampolineForFunctionPointer");
  if (tp) {
    uint64_t (*fn)(void) = (uint64_t (*)(void))tp;
    CHECK(fn() == 0, "thunk called with Noop executor returns 0");
  }
  CHECK(!itf->isNativeBridgeFunctionPointer((const void*)0x1234),
        "!isNativeBridgeFunctionPointer(0x1234)");
  CHECK(!itf->isNativeBridgeFunctionPointer(NULL),
        "!isNativeBridgeFunctionPointer(NULL)");

  if (argc >= 3) {
    void* h = itf->loadLibrary(argv[2], 2);
    CHECK(h != NULL, "loadLibrary fixture");
    if (h) {
      void* t1 = itf->getTrampolineWithJNICallType(h, "JNI_OnLoad", "VI", 2,
                                                   kJNICallTypeRegular);
      CHECK(t1 != NULL, "getTrampolineWithJNICallType JNI_OnLoad");
      if (t1) {
        uint64_t (*fn)(void*, void*) = (uint64_t (*)(void*, void*))t1;
        CHECK(fn(NULL, NULL) == 0, "JNI_OnLoad thunk (Noop) returns 0");
      }
      void* t2 = itf->getTrampoline(h, "foo", "V", 1);
      CHECK(t2 != NULL, "getTrampoline foo");
      CHECK(itf->unloadLibrary(h) == 0, "unloadLibrary fixture");
      CHECK(itf->unloadLibrary(h) != 0, "double unload fails");
    }
    void* h2 = itf->loadLibrary(argv[2], 2);
    CHECK(h2 != NULL, "reload fixture after unload");
    if (h2) CHECK(itf->unloadLibrary(h2) == 0, "unload reloaded fixture");
  }

  dlclose(handle);
  printf("%s: %d failure(s)\n", failures ? "FAILED" : "OK", failures);
  return failures ? 1 : 0;
}
