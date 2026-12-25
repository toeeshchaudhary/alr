/* Generic ALR Vulkan HAL bridge.
 *
 * Android's libvulkan.so loads Vulkan drivers through the hwvulkan HAL
 * (HMI symbol + methods->open -> hwvulkan_device_t) and implements the Android
 * window-system integration (VK_KHR_swapchain <-> VK_ANDROID_native_buffer) in
 * the loader itself. Desktop Vulkan ICDs such as SwiftShader only implement the
 * standard ICD interface: no HAL entry point, no VK_ANDROID_native_buffer, and
 * no ANativeWindowBuffer hooks.
 *
 * This shim is a generic adapter for any standard ICD:
 *   1. exposes the hwvulkan HAL module and ICD instance/device entry points;
 *   2. negotiates the ICD loader interface version (Android's HAL path never
 *      calls vk_icdNegotiateLoaderICDInterfaceVersion, which locks Vulkan 1.1+
 *      drivers back to 1.0/1.0.5);
 *   3. advertises VK_ANDROID_native_buffer and implements the driver-side
 *      swapchain hooks the Android loader calls:
 *        vkGetSwapchainGrallocUsage*ANDROID, vkAcquireImageANDROID,
 *        vkQueueSignalReleaseImageANDROID;
 *   4. backs native-buffer swapchain images with ordinary ICD device memory and
 *      copies their rendered pixels into the AHardwareBuffer when presented, so
 *      the Android BufferQueue/ImageReader consumer sees the real frame.
 *
 * The ICD is linked as a normal shared-library dependency (libvk_swiftshader.so
 * today); swapping in another software ICD only needs relinking this shim.
 * Freestanding: no libc headers, raw syscalls for trace output.
 */

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef int i32;
typedef unsigned long u64;
typedef long i64;
typedef unsigned long usize;

#define NULLPTR ((void*)0)

/* ------------------------------------------------------------------ logging */
#if defined(__x86_64__)
static long sys_call3(long nr, long a0, long a1, long a2, long a3) {
    long ret;
    register long r10 asm("r10") = a3;
    asm volatile("syscall" : "=a"(ret) : "0"(nr), "D"(a0), "S"(a1), "d"(a2), "r"(r10) : "rcx", "r11", "memory");
    return ret;
}
static long sys_openat(long dirfd, const char* path, long flags, long mode) {
    return sys_call3(257, dirfd, (long)path, flags, mode);
}
static long sys_write(long fd, const void* buf, unsigned long n) {
    return sys_call3(1, fd, (long)buf, (long)n, 0);
}
static long sys_close(long fd) {
    return sys_call3(3, fd, 0, 0, 0);
}
#else
static long sys_openat(long dirfd, const char* path, long flags, long mode) {
    register long x0 asm("x0") = dirfd;
    register long x1 asm("x1") = (long)path;
    register long x2 asm("x2") = flags;
    register long x3 asm("x3") = mode;
    register long x8 asm("x8") = 56;
    asm volatile("svc #0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x8) : "memory");
    return x0;
}
static long sys_write(long fd, const void* buf, unsigned long n) {
    register long x0 asm("x0") = fd;
    register long x1 asm("x1") = (long)buf;
    register long x2 asm("x2") = (long)n;
    register long x8 asm("x8") = 64;
    asm volatile("svc #0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x8) : "memory");
    return x0;
}
static long sys_close(long fd) {
    register long x0 asm("x0") = fd;
    register long x8 asm("x8") = 57;
    asm volatile("svc #0" : "+r"(x0) : "r"(x8) : "memory");
    return x0;
}
#endif
static int g_logfd = -2;
static const char* g_logpath = "/data/vulkanshim.log";
static void log_open(void) {
    if (g_logfd == -2)
        g_logfd = (int)sys_openat(-100, g_logpath, 0x441 /*O_WRONLY|O_CREAT|O_APPEND*/, 0644);
}
static void log_str(const char* s) {
    usize n = 0;
    while (s[n]) n++;
    log_open();
    if (g_logfd >= 0) sys_write(g_logfd, s, n);
}
static void log_int(long v) {
    char b[24];
    int i = 0;
    if (v < 0) { log_str("-"); v = -v; }
    if (!v) { log_str("0"); return; }
    while (v) { b[i++] = (char)('0' + v % 10); v /= 10; }
    char o[24];
    int j = 0;
    while (i) o[j++] = b[--i];
    log_open();
    if (g_logfd >= 0) sys_write(g_logfd, o, (unsigned long)j);
}
static void log_hex(u64 v) {
    const char* hx = "0123456789abcdef";
    char b[18];
    b[0] = '0'; b[1] = 'x';
    for (int i = 0; i < 16; i++) b[2 + i] = hx[(v >> (60 - 4 * i)) & 0xf];
    log_open();
    if (g_logfd >= 0) sys_write(g_logfd, b, 18);
}
static int str_eq(const char* a, const char* b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}
extern void* memcpy(void*, const void*, usize);
extern void* memset(void*, int, usize);

/* ------------------------------------------------------------------- locks */
static volatile u32 g_lock;
#if defined(__x86_64__)
static void lock(void) {
    while (__atomic_exchange_n(&g_lock, 1u, __ATOMIC_ACQUIRE)) {
        __builtin_ia32_pause();
    }
}
static void unlock(void) {
    __atomic_store_n(&g_lock, 0u, __ATOMIC_RELEASE);
}
#else
static void lock(void) {
    u32 tmp = 0, one = 1;
    u32* p = (u32*)&g_lock;
    for (;;) {
        asm volatile("ldaxr %w0, [%1]" : "=&r"(tmp) : "r"(p) : "memory");
        if (tmp) continue;
        asm volatile("stlxr %w0, %w1, [%2]" : "=&r"(tmp) : "r"(one), "r"(p) : "memory");
        if (!tmp) break;
    }
}
static void unlock(void) {
    u32* p = (u32*)&g_lock;
    asm volatile("stlr wzr, [%0]" :: "r"(p) : "memory");
}

#endif

/* ---------------------------------------------------------- hwvulkan HAL ABI */
struct hw_module_t;
struct hw_module_methods_t;
struct hw_device_t {
    u32 tag;
    u32 version;
    struct hw_module_t* module;
    u64 reserved[12];
    int (*close)(struct hw_device_t*);
};
struct hw_module_t {
    u32 tag;
    u16 module_api_version;
    u16 hal_api_version;
    const char* id;
    const char* name;
    const char* author;
    struct hw_module_methods_t* methods;
    void* dso;
    u64 reserved[25];
};
struct hw_module_methods_t {
    int (*open)(const struct hw_module_t*, const char*, struct hw_device_t**);
};
typedef void* (*PFN_vkGetInstanceProcAddr)(void*, const char*);
typedef void* (*PFN_vkGetDeviceProcAddr)(void*, const char*);
struct hwvulkan_device_t {
    struct hw_device_t common;
    void* EnumerateInstanceExtensionProperties;
    void* CreateInstance;
    PFN_vkGetInstanceProcAddr GetInstanceProcAddr;
};

/* ------------------------------------------------------------ Vulkan basics */
#define VK_SUCCESS 0
#define VK_INCOMPLETE 5
#define VK_ERROR_OUT_OF_HOST_MEMORY (-1)
#define VK_ERROR_OUT_OF_DEVICE_MEMORY (-2)
#define VK_TIMEOUT 2

#define VK_STRUCTURE_TYPE_SUBMIT_INFO 4
#define VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO 5
#define VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE 6
#define VK_STRUCTURE_TYPE_FENCE_CREATE_INFO 8
#define VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO 12
#define VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO 14
#define VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO 3
#define VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO 39
#define VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO 40
#define VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO 42
#define VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER 45
#define VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_INFO 1000157001
#define VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR 1000060009
/* AOSP VK_ANDROID_native_buffer extension structs (android-16 headers) */
#define VK_STRUCTURE_TYPE_NATIVE_BUFFER_ANDROID 1000010000
#define VK_STRUCTURE_TYPE_SWAPCHAIN_IMAGE_CREATE_INFO_ANDROID 1000010001

#define VK_IMAGE_TYPE_2D 1
#define VK_IMAGE_TILING_OPTIMAL 0
#define VK_SHARING_MODE_EXCLUSIVE 0
#define VK_IMAGE_LAYOUT_UNDEFINED 0
#define VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL 6
#define VK_IMAGE_LAYOUT_PRESENT_SRC_KHR 1000001002
#define VK_IMAGE_ASPECT_COLOR_BIT 0x1
#define VK_IMAGE_USAGE_TRANSFER_SRC_BIT 0x1
#define VK_IMAGE_USAGE_TRANSFER_DST_BIT 0x2
#define VK_BUFFER_USAGE_TRANSFER_DST_BIT 0x2
#define VK_ACCESS_TRANSFER_READ_BIT 0x800
#define VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT 0x100
#define VK_PIPELINE_STAGE_TRANSFER_BIT 0x1000
#define VK_PIPELINE_STAGE_ALL_COMMANDS_BIT 0x10000
#define VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT 0x2000
#define VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT 0x1
#define VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT 0x2
#define VK_MEMORY_PROPERTY_HOST_COHERENT_BIT 0x4
#define VK_MEMORY_PROPERTY_HOST_CACHED_BIT 0x8
#define VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT 0x2
#define VK_COMMAND_BUFFER_LEVEL_PRIMARY 0
#define VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT 0x1
#define VK_QUEUE_FAMILY_IGNORED 0xffffffffu
#define VK_WHOLE_SIZE 0xffffffffffffffffUL

/* Android pixel formats (AHardwareBuffer_Format) and usage flags */
#define AHWB_FORMAT_R8G8B8A8_UNORM 1
#define AHWB_FORMAT_R8G8B8X8_UNORM 2
#define AHWB_FORMAT_R8G8B8_UNORM 3
#define AHWB_FORMAT_R5G6B5_UNORM 4
#define AHWB_FORMAT_R16G16B16A16_FLOAT 0x16
#define AHWB_FORMAT_R10G10B10A2_UNORM 0x2b
#define AHWB_USAGE_CPU_READ_OFTEN 3UL
#define AHWB_USAGE_CPU_WRITE_OFTEN (3UL << 4)
#define AHWB_USAGE_GPU_SAMPLED_IMAGE (1UL << 8)
#define AHWB_USAGE_GPU_FRAMEBUFFER (1UL << 9)

typedef u64 VkImage;
typedef u64 VkBuffer;
typedef u64 VkSemaphore;
typedef u64 VkFence;
typedef u64 VkCommandPool;
typedef u64 VkCommandBuffer;
typedef u64 VkDeviceMemory;

typedef struct { u32 width, height, depth; } VkExtent3D;
typedef struct { i32 x, y, z; } VkOffset3D;
typedef struct {
    u32 aspectMask;
    u32 baseMipLevel;
    u32 levelCount;
    u32 baseArrayLayer;
    u32 layerCount;
} VkImageSubresourceRange;
typedef struct {
    u32 aspectMask;
    u32 mipLevel;
    u32 baseArrayLayer;
    u32 layerCount;
} VkImageSubresourceLayers;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 imageType;
    u32 format;
    VkExtent3D extent;
    u32 mipLevels;
    u32 arrayLayers;
    u32 samples;
    u32 tiling;
    u32 usage;
    u32 sharingMode;
    u32 queueFamilyIndexCount;
    const u32* pQueueFamilyIndices;
    u32 initialLayout;
} VkImageCreateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 queueCreateInfoCount;
    const void* pQueueCreateInfos;
    u32 enabledLayerCount;
    u32 _pad1;
    const char* const* ppEnabledLayerNames;
    u32 enabledExtensionCount;
    u32 _pad2;
    const char* const* ppEnabledExtensionNames;
    const void* pEnabledFeatures;
} VkDeviceCreateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u64 image;
    u64 memory;
    u64 memoryOffset;
} VkBindImageMemoryInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u64 handle;   /* buffer_handle_t */
    i32 stride;
    i32 format;
    i32 usage;
    struct { u64 consumer; u64 producer; } usage2;
    u64 usage3;
    void* ahb;    /* struct AHardwareBuffer* */
} VkNativeBufferANDROID;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 waitSemaphoreCount;
    u32 _pad1;
    const u64* pWaitSemaphores;
    const u32* pWaitDstStageMask;
    u32 commandBufferCount;
    u32 _pad2;
    const u64* pCommandBuffers;
    u32 signalSemaphoreCount;
    u32 _pad3;
    const u64* pSignalSemaphores;
} VkSubmitInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 _pad1;
    const void* pInheritanceInfo;
} VkCommandBufferBeginInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 queueFamilyIndex;
} VkCommandPoolCreateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u64 commandPool;
    u32 level;
    u32 commandBufferCount;
} VkCommandBufferAllocateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 _pad1;
    u64 size;
    u32 usage;
    u32 sharingMode;
    u32 queueFamilyIndexCount;
    u32 _pad2;
    const u32* pQueueFamilyIndices;
} VkBufferCreateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u64 allocationSize;
    u32 memoryTypeIndex;
    u32 _pad1;
} VkMemoryAllocateInfo;
typedef struct {
    u64 size;
    u64 alignment;
    u32 memoryTypeBits;
    u32 _pad0;
} VkMemoryRequirements;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u64 memory;
    u64 offset;
    u64 size;
} VkMappedMemoryRange;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 flags;
    u32 _pad0b;
} VkFenceCreateInfo;
typedef struct {
    u32 sType; u32 _pad0;
    const void* pNext;
    u32 srcAccessMask;
    u32 dstAccessMask;
    u32 oldLayout;
    u32 newLayout;
    u32 srcQueueFamilyIndex;
    u32 dstQueueFamilyIndex;
    u64 image;
    VkImageSubresourceRange subresourceRange;
} VkImageMemoryBarrier;
typedef struct {
    u64 bufferOffset;
    u32 bufferRowLength;
    u32 bufferImageHeight;
    VkImageSubresourceLayers imageSubresource;
    VkOffset3D imageOffset;
    VkExtent3D imageExtent;
} VkBufferImageCopy;
typedef struct {
    u32 propertyFlags;
    u32 heapIndex;
} VkMemoryType;
typedef struct {
    u64 size;
    u32 flags;
    u32 _pad;
} VkMemoryHeap;
typedef struct {
    u32 memoryTypeCount;
    VkMemoryType memoryTypes[32];
    u32 memoryHeapCount;
    VkMemoryHeap memoryHeaps[16];
} VkPhysicalDeviceMemoryProperties;
typedef struct {
    char extensionName[256];
    u32 specVersion;
} VkExtensionProperties;
typedef struct {
    u32 width;
    u32 height;
    u32 layers;
    u32 format;
    u64 usage;
    u32 stride;
    u32 rfu0;
    u64 rfu1;
} AHardwareBuffer_Desc;

/* -------------------------------------------------------- Android NDK calls */
extern void AHardwareBuffer_acquire(void* buffer);
extern void AHardwareBuffer_release(void* buffer);
extern void AHardwareBuffer_describe(const void* buffer, AHardwareBuffer_Desc* desc);
extern int AHardwareBuffer_lock(void* buffer, u64 usage, i32 fence, const void* rect, void** out);
extern int AHardwareBuffer_unlock(void* buffer, i32* fence);
extern int sync_wait(int fd, int timeout);
extern int close(int fd);
extern int eventfd(u32 value, int flags);
extern int fcntl(int fd, int op, ...);
extern int pthread_mutex_lock(void*);
extern int pthread_mutex_unlock(void*);
extern int pthread_cond_wait(void* cond, void* mutex);
extern int pthread_cond_broadcast(void*);
extern int pthread_create(long* thread, const void* attr, void* (*run)(void*), void* arg);
extern int pthread_setname_np(long thread, const char* name);

/* ------------------------------------------------------- ICD entry points */
extern void* vk_icdGetInstanceProcAddr(void*, const char*);
extern int vk_icdNegotiateLoaderICDInterfaceVersion(unsigned int*);

static PFN_vkGetDeviceProcAddr g_real_gdpa;
static void* g_instance;
static void* g_physdev;
static void* g_device;
static int g_negotiated;

static void* g_real_edenp;          /* from alr_gipa */
static void* g_real_create_device;  /* from alr_gipa */
static VkPhysicalDeviceMemoryProperties g_memprops;
static int g_memprops_valid;

/* functions obtained lazily from the real ICD's vkGetDeviceProcAddr */
#define REAL_DEV_DECL(name) static void* g_real_##name
REAL_DEV_DECL(vkCreateImage);
REAL_DEV_DECL(vkDestroyImage);
REAL_DEV_DECL(vkBindImageMemory2);
REAL_DEV_DECL(vkBindImageMemory);
REAL_DEV_DECL(vkGetImageMemoryRequirements);
REAL_DEV_DECL(vkAllocateMemory);
REAL_DEV_DECL(vkFreeMemory);
REAL_DEV_DECL(vkMapMemory);
REAL_DEV_DECL(vkInvalidateMappedMemoryRanges);
REAL_DEV_DECL(vkCreateCommandPool);
REAL_DEV_DECL(vkAllocateCommandBuffers);
REAL_DEV_DECL(vkBeginCommandBuffer);
REAL_DEV_DECL(vkEndCommandBuffer);
REAL_DEV_DECL(vkResetCommandBuffer);
REAL_DEV_DECL(vkCmdPipelineBarrier);
REAL_DEV_DECL(vkCmdCopyImageToBuffer);
REAL_DEV_DECL(vkCreateFence);
REAL_DEV_DECL(vkResetFences);
REAL_DEV_DECL(vkWaitForFences);
REAL_DEV_DECL(vkQueueSubmit);
REAL_DEV_DECL(vkGetDeviceQueue);
REAL_DEV_DECL(vkCreateBuffer);
REAL_DEV_DECL(vkDestroyBuffer);
REAL_DEV_DECL(vkGetBufferMemoryRequirements);
REAL_DEV_DECL(vkBindBufferMemory);
REAL_DEV_DECL(vkDestroyDevice);

static void* real_dev(const char* name) {
    if (!g_real_gdpa) return NULLPTR;
    return g_real_gdpa(g_device, name);
}
static void ensure_real(void** slot, const char* name) {
    if (!*slot) *slot = real_dev(name);
}

/* ---------------------------------------------------- tracked swapchain imgs */
#define MAX_SWAP_IMAGES 32
struct swap_img {
    VkImage image;
    u64 memory;
    void* ahb;
    void* device;
    u32 used;
    /* The native buffer itself, as memory the GPU can write: frames need no copy by the CPU then. */
    u64 shared, shared_mem;
    int shared_tried;
};
static struct swap_img g_imgs[MAX_SWAP_IMAGES];

static struct swap_img* img_find(VkImage image) {
    for (int i = 0; i < MAX_SWAP_IMAGES; i++)
        if (g_imgs[i].used && g_imgs[i].image == image) return &g_imgs[i];
    return NULLPTR;
}
static struct swap_img* img_alloc_slot(void* device, VkImage image) {
    struct swap_img* s = img_find(image);
    if (s) return s;
    for (int i = 0; i < MAX_SWAP_IMAGES; i++) {
        if (!g_imgs[i].used) {
            g_imgs[i].used = 1;
            g_imgs[i].image = image;
            g_imgs[i].memory = 0;
            g_imgs[i].ahb = NULLPTR;
            g_imgs[i].device = device;
            g_imgs[i].shared = g_imgs[i].shared_mem = 0;
            g_imgs[i].shared_tried = 0;
            return &g_imgs[i];
        }
    }
    return NULLPTR;
}
static void img_remove(VkImage image) {
    struct swap_img* s = img_find(image);
    if (s) { s->used = 0; s->image = 0; s->memory = 0; s->ahb = NULLPTR; }
}

/* -------------------------------------------------------------- gpu helpers */
static void ensure_memprops(void) {
    if (g_memprops_valid || !g_physdev) return;
    typedef void (*PFN_GPMP)(void*, VkPhysicalDeviceMemoryProperties*);
    PFN_GPMP fn = (PFN_GPMP)vk_icdGetInstanceProcAddr(g_instance, "vkGetPhysicalDeviceMemoryProperties");
    if (fn) { fn(g_physdev, &g_memprops); g_memprops_valid = 1; }
}

static u32 pick_memory_type(u32 type_bits, u32 want) {
    ensure_memprops();
    // Prefer cached memory for the GPU-to-CPU staging buffer. Reading
    // write-combined upload memory is expensive on discrete cards.
    if (want & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT) {
        u32 preferred = want | VK_MEMORY_PROPERTY_HOST_CACHED_BIT;
        for (u32 i = 0; i < g_memprops.memoryTypeCount; i++)
            if ((type_bits & (1u << i)) &&
                (g_memprops.memoryTypes[i].propertyFlags & preferred) == preferred)
                return i;
    }
    for (u32 i = 0; i < g_memprops.memoryTypeCount; i++) {
        if (!(type_bits & (1u << i))) continue;
        u32 flags = g_memprops.memoryTypes[i].propertyFlags;
        if ((flags & want) == want) return i;
    }
    for (u32 i = 0; i < g_memprops.memoryTypeCount; i++)
        if (type_bits & (1u << i)) return i;
    return 0;
}

/* Allocate ICD device memory for `image` and bind it. Returns memory handle. */
static u64 image_alloc_bind(void* device, VkImage image) {
    ensure_real(&g_real_vkGetImageMemoryRequirements, "vkGetImageMemoryRequirements");
    ensure_real(&g_real_vkAllocateMemory, "vkAllocateMemory");
    ensure_real(&g_real_vkBindImageMemory, "vkBindImageMemory");
    if (!g_real_vkGetImageMemoryRequirements || !g_real_vkAllocateMemory ||
        !g_real_vkBindImageMemory) return 0;

    VkMemoryRequirements req = {0, 0, 0, 0};
    ((void (*)(void*, VkImage, VkMemoryRequirements*))g_real_vkGetImageMemoryRequirements)(
        device, image, &req);

    u32 idx = pick_memory_type(req.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    VkMemoryAllocateInfo ai = {0};
    ai.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO;
    ai.allocationSize = req.size;
    ai.memoryTypeIndex = idx;
    u64 mem = 0;
    i32 rc = ((i32 (*)(void*, const VkMemoryAllocateInfo*, const void*, u64*))g_real_vkAllocateMemory)(
        device, &ai, NULLPTR, &mem);
    if (rc != VK_SUCCESS) return 0;

    rc = ((i32 (*)(void*, VkImage, u64, u64))g_real_vkBindImageMemory)(device, image, mem, 0);
    if (rc != VK_SUCCESS) {
        ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
        if (g_real_vkFreeMemory)
            ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, mem, NULLPTR);
        return 0;
    }
    return mem;
}

/* -------------------------------------------------- pNext chain filtering */
static int is_android_pnext(u32 sType) {
    return sType == VK_STRUCTURE_TYPE_NATIVE_BUFFER_ANDROID ||
           sType == VK_STRUCTURE_TYPE_SWAPCHAIN_IMAGE_CREATE_INFO_ANDROID ||
           sType == VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR;
}
/* Removes Android-only structs from a pNext chain by patching the link that
 * points at them. Returns the first stripped node (chain head) if the head was
 * stripped; `*saved_link` / `*saved_next` let the caller restore the previous
 * pNext afterwards. The caller's info copy holds the head pointer. */
struct strip_state {
    void** link;
    const void* saved;
};
static void strip_android_pnext(const void** head, struct strip_state* st, int* nst,
                                const VkNativeBufferANDROID** first_native) {
    const void* prev = NULLPTR;
    const void* cur = *head;
    *nst = 0;
    while (cur) {
        u32 stype = *(const u32*)cur;
        const void* next = *(const void* const*)((const u8*)cur + 8);
        if (is_android_pnext(stype)) {
            if (stype == VK_STRUCTURE_TYPE_NATIVE_BUFFER_ANDROID && !*first_native)
                *first_native = (const VkNativeBufferANDROID*)cur;
            if (prev) {
                void** link = (void**)((u8*)prev + 8);
                if (*nst < 4) {
                    st[*nst].link = link;
                    st[*nst].saved = *link;
                    (*nst)++;
                }
                *link = (void*)next;
            } else {
                *head = next;
            }
        } else {
            prev = cur;
        }
        cur = next;
    }
}
static void restore_pnext(struct strip_state* st, int nst) {
    while (nst > 0) {
        nst--;
        *st[nst].link = (void*)st[nst].saved;
    }
}
static const VkNativeBufferANDROID* find_native_buffer(const void* head) {
    const void* cur = head;
    while (cur) {
        u32 stype = *(const u32*)cur;
        if (stype == VK_STRUCTURE_TYPE_NATIVE_BUFFER_ANDROID)
            return (const VkNativeBufferANDROID*)cur;
        cur = *(const void* const*)((const u8*)cur + 8);
    }
    return NULLPTR;
}

/* ----------------------------------------------------- device hook wrappers */
static i32 wrap_vkCreateImage(void* device, const VkImageCreateInfo* pInfo,
                              const void* allocator, VkImage* pImage);
static void wrap_vkDestroyImage(void* device, VkImage image, const void* allocator);
static void wrap_vkDestroyDevice(void* device, const void* allocator);
static void presents_finish(void* device, VkImage image);
static struct engine* engine_claim(void* device);
static i32 wrap_vkBindImageMemory2(void* device, u32 count,
                                   const VkBindImageMemoryInfo* pInfos);
typedef struct VkImportFenceFdInfoKHR VkImportFenceFdInfoKHR;
static i32 wrap_vkImportFenceFdKHR(void* device, const VkImportFenceFdInfoKHR* info);
typedef struct VkFenceGetFdInfoKHR VkFenceGetFdInfoKHR;
static i32 wrap_vkGetFenceFdKHR(void* device, const VkFenceGetFdInfoKHR* info, i32* fd);
static i32 wrap_vkAcquireImageANDROID(void* device, VkImage image, i32 nativeFenceFd,
                                      VkSemaphore semaphore, VkFence fence);
static i32 wrap_vkQueueSignalReleaseImageANDROID(void* queue, u32 waitCount,
                                                 const u64* waitSemaphores,
                                                 VkImage image, i32* pFence);
static i32 wrap_vkGetSwapchainGrallocUsageANDROID(void* device, u32 format, u32 imageUsage, i32* usage);
static i32 wrap_vkGetSwapchainGrallocUsage2ANDROID(void* device, u32 format, u32 imageUsage,
                                                   u32 swapchainUsage, u64* consumer, u64* producer);
static i32 wrap_vkGetSwapchainGrallocUsage3ANDROID(void* device, const void* info, u64* usage);
static i32 wrap_vkGetSwapchainGrallocUsage4ANDROID(void* device, const void* info, u64* usage);

static const struct {
    const char* name;
    void** real;
    void* wrap;
} g_wraps[] = {
    {"vkCreateImage", &g_real_vkCreateImage, (void*)wrap_vkCreateImage},
    {"vkDestroyDevice", &g_real_vkDestroyDevice, (void*)wrap_vkDestroyDevice},
    {"vkDestroyImage", &g_real_vkDestroyImage, (void*)wrap_vkDestroyImage},
    {"vkBindImageMemory2", &g_real_vkBindImageMemory2, (void*)wrap_vkBindImageMemory2},
    {"vkImportFenceFdKHR", NULLPTR, (void*)wrap_vkImportFenceFdKHR},
    {"vkGetFenceFdKHR", NULLPTR, (void*)wrap_vkGetFenceFdKHR},
    {"vkAcquireImageANDROID", NULLPTR, (void*)wrap_vkAcquireImageANDROID},
    {"vkQueueSignalReleaseImageANDROID", NULLPTR, (void*)wrap_vkQueueSignalReleaseImageANDROID},
    {"vkGetSwapchainGrallocUsageANDROID", NULLPTR, (void*)wrap_vkGetSwapchainGrallocUsageANDROID},
    {"vkGetSwapchainGrallocUsage2ANDROID", NULLPTR, (void*)wrap_vkGetSwapchainGrallocUsage2ANDROID},
    {"vkGetSwapchainGrallocUsage3ANDROID", NULLPTR, (void*)wrap_vkGetSwapchainGrallocUsage3ANDROID},
    {"vkGetSwapchainGrallocUsage4ANDROID", NULLPTR, (void*)wrap_vkGetSwapchainGrallocUsage4ANDROID},
};

/* ----------------------------------------------------- instance hook wrappers */
static i32 wrap_vkEnumerateDeviceExtensionProperties(void* physdev, const char* layer,
                                                     u32* pCount, VkExtensionProperties* pProps);
static i32 wrap_vkCreateDevice(void* physdev, const VkDeviceCreateInfo* pInfo,
                               const void* allocator, void** pDevice);

static void* alr_gdpa(void* dev, const char* name);
static void* alr_gipa(void* instance, const char* name);

/* ------------------------------------------------------ extension filtering */
#define MAX_EXTS 384
static VkExtensionProperties g_exts[MAX_EXTS];

static i32 wrap_vkEnumerateDeviceExtensionProperties(void* physdev, const char* layer,
                                                     u32* pCount, VkExtensionProperties* pProps) {
    if (!g_real_edenp) return VK_ERROR_OUT_OF_HOST_MEMORY;
    typedef i32 (*PFN_EDEP)(void*, const char*, u32*, VkExtensionProperties*);
    PFN_EDEP real = (PFN_EDEP)g_real_edenp;

    if (layer) return real(physdev, layer, pCount, pProps);

    u32 total = 0;
    i32 rc = real(physdev, NULLPTR, &total, NULLPTR);
    if (rc != VK_SUCCESS && rc != VK_INCOMPLETE) return rc;
    if (total > MAX_EXTS) total = MAX_EXTS;
    u32 got = total;
    lock();
    rc = real(physdev, NULLPTR, &got, g_exts);
    if (rc != VK_SUCCESS && rc != VK_INCOMPLETE) { unlock(); return rc; }

    /* Filtered list = driver list minus its KHR_swapchain/native_buffer entries,
     * plus the extensions answered in this file. */
    u32 out_n = 0;
    static VkExtensionProperties filtered[MAX_EXTS + 2];
    for (u32 i = 0; i < got; i++) {
        const char* n = g_exts[i].extensionName;
        if (str_eq(n, "VK_KHR_swapchain")) continue;
        if (str_eq(n, "VK_ANDROID_native_buffer")) continue;
        if (str_eq(n, "VK_KHR_external_fence_fd")) continue;
        if (out_n < MAX_EXTS) filtered[out_n++] = g_exts[i];
    }
    /* spec version 11: AOSP struct carries usage3 + AHardwareBuffer* */
    static const struct { const char* name; u32 version; } own[] = {
        {"VK_ANDROID_native_buffer", 11}, {"VK_KHR_external_fence_fd", 1}};
    for (usize k = 0; k < sizeof(own) / sizeof(own[0]); k++, out_n++) {
        usize i = 0;
        do filtered[out_n].extensionName[i] = own[k].name[i]; while (own[k].name[i++]);
        filtered[out_n].specVersion = own[k].version;
    }

    if (!pProps) {
        *pCount = out_n;
        unlock();
        return VK_SUCCESS;
    }
    u32 cap = *pCount;
    u32 n = out_n < cap ? out_n : cap;
    for (u32 i = 0; i < n; i++) pProps[i] = filtered[i];
    *pCount = n;
    unlock();
    return out_n > cap ? VK_INCOMPLETE : VK_SUCCESS;
}


static i32 wrap_vkCreateDevice(void* physdev, const VkDeviceCreateInfo* pInfo,
                               const void* allocator, void** pDevice) {
    typedef i32 (*PFN_CD)(void*, const void*, const void*, void**);
    if (!g_real_create_device) return VK_ERROR_OUT_OF_HOST_MEMORY;
    PFN_CD real = (PFN_CD)g_real_create_device;

    /* The loader passes VK_ANDROID_native_buffer to the ICD (mapped from the
     * app's VK_KHR_swapchain request); standard ICDs don't know that name. */
    VkDeviceCreateInfo info = *pInfo;
    const char* names[64];
    u32 n = 0;
    if (info.enabledExtensionCount > 64) return real(physdev, pInfo, allocator, pDevice);
    for (u32 i = 0; i < info.enabledExtensionCount; i++) {
        const char* nm = info.ppEnabledExtensionNames[i];
        if (str_eq(nm, "VK_ANDROID_native_buffer")) continue;
        if (str_eq(nm, "VK_KHR_external_fence_fd")) continue;
        names[n++] = nm;
    }
    info.enabledExtensionCount = n;
    info.ppEnabledExtensionNames = names;

    i32 rc = real(physdev, &info, allocator, pDevice);
    if (rc == VK_SUCCESS && pDevice && *pDevice) {
        lock();
        g_device = *pDevice;
        g_physdev = physdev;
        g_memprops_valid = 0;
        ensure_memprops(); /* now: the instance may be gone when they are needed */
        engine_claim(*pDevice);
        unlock();
        log_str("[alr-vk] vkCreateDevice ok\n");
    } else {
        log_str("[alr-vk] vkCreateDevice rc=");
        log_int(rc);
        log_str("\n");
    }
    return rc;
}

/* ------------------------------------------------------------- copy engine */
/* A frame on its way to the screen. The GPU still draws it when the application goes on with the next
 * one, as with any driver: a thread waits for it, copies it into the native buffer and then signals the
 * release fence that the application's present call handed to the consumer. */
#define PRESENTS 4
struct present {
    int busy;            /* under g_present_lock */
    int fd;              /* the release fence: an eventfd, which sync_wait() polls like a sync file */
    void* device;
    VkImage image;
    void* ahb;           /* null: nothing to copy, the frame only has to be finished */
    AHardwareBuffer_Desc desc;
    VkCommandBuffer cb;
    VkFence fence;
    VkBuffer stage;
    VkDeviceMemory stage_mem;
    u64 stage_size;
    void* stage_ptr;
    VkBuffer shared;     /* the native buffer as a VkBuffer: the GPU writes it, nothing is left to copy */
};

/* What the HAL needs of its own on a device. An application can have several at once: engines make one for
 * a moment to look at the driver, while another one draws. */
#define ENGINES 8
struct engine {
    void* device;        /* null: free. Under lock(), like the rest of it */
    int ready, failed;
    VkCommandPool pool;
    VkCommandBuffer cb_signal;
    void* queue0;
    struct present presents[PRESENTS];
};
static struct engine g_engines[ENGINES];
static struct present* g_order[ENGINES * PRESENTS]; /* submitted and not finished, oldest first */
static u32 g_ordered;
static u64 g_present_lock[8], g_present_changed[8]; /* pthread mutex and condition */
static int g_present_thread;

/* The place of `device`, or null when there is none left. Under lock(). */
static struct engine* engine_claim(void* device) {
    struct engine* e = NULLPTR;
    if (!device) return NULLPTR;
    for (u32 i = 0; i < ENGINES && !e; i++) if (g_engines[i].device == device) e = &g_engines[i];
    for (u32 i = 0; i < ENGINES && !e; i++) if (!g_engines[i].device) e = &g_engines[i];
    if (!e) { log_str("[alr-vk] too many devices\n"); return NULLPTR; }
    e->device = device;
    return e;
}

/* The same, ready for use; null when it cannot be. Under lock(). */
static struct engine* engine_of(void* device) {
    struct engine* e = engine_claim(device);
    if (!e) return NULLPTR;
    if (e->ready) return e;
    if (e->failed) return NULLPTR;
    e->failed = 1; /* until it has all it needs */
    ensure_real(&g_real_vkCreateCommandPool, "vkCreateCommandPool");
    ensure_real(&g_real_vkAllocateCommandBuffers, "vkAllocateCommandBuffers");
    ensure_real(&g_real_vkCreateFence, "vkCreateFence");
    ensure_real(&g_real_vkGetDeviceQueue, "vkGetDeviceQueue");
    ensure_real(&g_real_vkResetCommandBuffer, "vkResetCommandBuffer");
    if (!g_real_vkCreateCommandPool || !g_real_vkAllocateCommandBuffers ||
        !g_real_vkCreateFence || !g_real_vkGetDeviceQueue) return NULLPTR;
    VkCommandPoolCreateInfo pci = {0};
    pci.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO;
    pci.flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
    pci.queueFamilyIndex = 0;
    i32 rc = ((i32 (*)(void*, const VkCommandPoolCreateInfo*, const void*, VkCommandPool*))g_real_vkCreateCommandPool)(
        device, &pci, NULLPTR, &e->pool);
    if (rc != VK_SUCCESS) return NULLPTR;

    VkCommandBufferAllocateInfo aci = {0};
    aci.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO;
    aci.commandPool = e->pool;
    aci.level = VK_COMMAND_BUFFER_LEVEL_PRIMARY;
    aci.commandBufferCount = 1 + PRESENTS;
    VkCommandBuffer cbs[1 + PRESENTS] = {0};
    rc = ((i32 (*)(void*, const VkCommandBufferAllocateInfo*, VkCommandBuffer*))g_real_vkAllocateCommandBuffers)(
        device, &aci, cbs);
    if (rc != VK_SUCCESS) return NULLPTR;
    e->cb_signal = cbs[0];

    VkFenceCreateInfo fci = {0};
    fci.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO;
    for (u32 i = 0; i < PRESENTS; i++) {
        e->presents[i].cb = cbs[1 + i];
        rc = ((i32 (*)(void*, const VkFenceCreateInfo*, const void*, VkFence*))g_real_vkCreateFence)(
            device, &fci, NULLPTR, &e->presents[i].fence);
        if (rc != VK_SUCCESS) return NULLPTR;
    }

    ((void (*)(void*, u32, u32, void**))g_real_vkGetDeviceQueue)(device, 0, 0, &e->queue0);
    e->failed = 0;
    e->ready = 1;
    return e;
}

static int engine_ensure_stage(void* device, struct present* p, u64 need) {
    if (p->stage && p->stage_size >= need) return 1;
    ensure_real(&g_real_vkCreateBuffer, "vkCreateBuffer");
    ensure_real(&g_real_vkGetBufferMemoryRequirements, "vkGetBufferMemoryRequirements");
    ensure_real(&g_real_vkAllocateMemory, "vkAllocateMemory");
    ensure_real(&g_real_vkBindBufferMemory, "vkBindBufferMemory");
    ensure_real(&g_real_vkMapMemory, "vkMapMemory");
    ensure_real(&g_real_vkDestroyBuffer, "vkDestroyBuffer");
    ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
    if (!g_real_vkCreateBuffer || !g_real_vkGetBufferMemoryRequirements ||
        !g_real_vkAllocateMemory || !g_real_vkBindBufferMemory || !g_real_vkMapMemory ||
        !g_real_vkDestroyBuffer || !g_real_vkFreeMemory) return 0;

    if (p->stage) {
        ((void (*)(void*, u64, const void*))g_real_vkDestroyBuffer)(device, p->stage, NULLPTR);
        ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, p->stage_mem, NULLPTR);
        p->stage = 0; p->stage_mem = 0; p->stage_size = 0; p->stage_ptr = NULLPTR;
    }
    if (need < 4096) need = 4096;

    VkBufferCreateInfo bci = {0};
    bci.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO;
    bci.size = need;
    bci.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    bci.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    i32 rc = ((i32 (*)(void*, const VkBufferCreateInfo*, const void*, VkBuffer*))g_real_vkCreateBuffer)(
        device, &bci, NULLPTR, &p->stage);
    if (rc != VK_SUCCESS) return 0;

    VkMemoryRequirements req = {0, 0, 0, 0};
    ((void (*)(void*, VkBuffer, VkMemoryRequirements*))g_real_vkGetBufferMemoryRequirements)(
        device, p->stage, &req);
    u32 idx = pick_memory_type(req.memoryTypeBits,
                               VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    VkMemoryAllocateInfo mai = {0};
    mai.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO;
    mai.allocationSize = req.size;
    mai.memoryTypeIndex = idx;
    rc = ((i32 (*)(void*, const VkMemoryAllocateInfo*, const void*, u64*))g_real_vkAllocateMemory)(
        device, &mai, NULLPTR, &p->stage_mem);
    if (rc != VK_SUCCESS) return 0;
    rc = ((i32 (*)(void*, VkBuffer, u64, u64))g_real_vkBindBufferMemory)(device, p->stage, p->stage_mem, 0);
    if (rc != VK_SUCCESS) return 0;
    void* ptr = NULLPTR;
    rc = ((i32 (*)(void*, u64, u64, u64, u32, void**))g_real_vkMapMemory)(
        device, p->stage_mem, 0, req.size, 0, &ptr);
    if (rc != VK_SUCCESS) return 0;
    p->stage_ptr = ptr;
    p->stage_size = req.size;
    return 1;
}

static void free_shared(void* device, u64 buffer, u64 mem) {
    if (buffer) ((void (*)(void*, u64, const void*))g_real_vkDestroyBuffer)(device, buffer, NULLPTR);
    if (mem) ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, mem, NULLPTR);
}

static u32 format_bpp(u32 ahwb_format) {
    switch (ahwb_format) {
        case AHWB_FORMAT_R5G6B5_UNORM: return 2;
        case AHWB_FORMAT_R16G16B16A16_FLOAT: return 8;
        case AHWB_FORMAT_R8G8B8_UNORM: return 3;
        case AHWB_FORMAT_R8G8B8A8_UNORM:
        case AHWB_FORMAT_R8G8B8X8_UNORM:
        case AHWB_FORMAT_R10G10B10A2_UNORM:
        default: return 4;
    }
}

#ifdef GUEST
typedef struct { int version, numFds, numInts, data[]; } native_handle;
extern const native_handle* AHardwareBuffer_getNativeHandle(const void*);
extern int alr_allocate_shared(void*, const void*, int file, u64* memory, int* shared);

/* Make the native buffer of `si` memory of the GPU's. Its file holds the pixels from the start, row after row
 * (mapper_alr.c). Tried once per image; without it the CPU copies, as with any other buffer. Under lock(). */
static void share_native(void* device, struct swap_img* si, const AHardwareBuffer_Desc* desc) {
    if (si->shared_tried) return;
    si->shared_tried = 1;
    extern char* getenv(const char*);
    const char* copy = getenv("ALR_FRAME_COPY");
    const native_handle* h = AHardwareBuffer_getNativeHandle(si->ahb);
    if ((copy && str_eq(copy, "1")) || !h || h->numFds != 1 || desc->layers != 1) return;
    ensure_real(&g_real_vkCreateBuffer, "vkCreateBuffer");
    ensure_real(&g_real_vkGetBufferMemoryRequirements, "vkGetBufferMemoryRequirements");
    ensure_real(&g_real_vkBindBufferMemory, "vkBindBufferMemory");
    ensure_real(&g_real_vkDestroyBuffer, "vkDestroyBuffer");
    ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
    if (!g_real_vkCreateBuffer || !g_real_vkGetBufferMemoryRequirements || !g_real_vkBindBufferMemory ||
        !g_real_vkDestroyBuffer || !g_real_vkFreeMemory) return;
    VkBufferCreateInfo bci = {0};
    bci.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO;
    bci.size = (u64)(desc->stride ? desc->stride : desc->width) * desc->height * format_bpp(desc->format);
    bci.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    bci.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    u64 buffer = 0, mem = 0;
    if (((i32 (*)(void*, const VkBufferCreateInfo*, const void*, VkBuffer*))g_real_vkCreateBuffer)(
            device, &bci, NULLPTR, &buffer) != VK_SUCCESS) return;
    VkMemoryRequirements req = {0, 0, 0, 0};
    ((void (*)(void*, VkBuffer, VkMemoryRequirements*))g_real_vkGetBufferMemoryRequirements)(device, buffer, &req);
    VkMemoryAllocateInfo mai = {0};
    mai.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO;
    mai.allocationSize = req.size;
    mai.memoryTypeIndex = pick_memory_type(req.memoryTypeBits,
                                           VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    int shared = 0;
    if (alr_allocate_shared(device, &mai, h->data[0], &mem, &shared) != VK_SUCCESS) mem = 0;
    if (!mem || !shared || ((i32 (*)(void*, VkBuffer, u64, u64))g_real_vkBindBufferMemory)(device, buffer, mem, 0) != VK_SUCCESS) {
        free_shared(device, buffer, mem);
        log_str("[alr-vk] native buffer not shared with the GPU\n");
        return;
    }
    si->shared = buffer;
    si->shared_mem = mem;
}
#endif

/* Copy a rendered swapchain image into the Android native buffer. Runs after
 * waiting on the caller's render-finished semaphores (they are consumed). */
extern void* malloc(usize);
extern void free(void*);

// The HAL's own command buffers only signal acquisition or copy an image
// to a GPU-written readback buffer. They never consume guest CPU uploads.
#ifdef GUEST
extern int alr_present_wait(void*, u64);
extern int alr_internal_submit(void*, u32, const void*, u64);
#define internal_submit alr_internal_submit
#else
#define internal_submit ((i32 (*)(void*, u32, const VkSubmitInfo*, VkFence))g_real_vkQueueSubmit)
#endif

// Every binary semaphore supplied to present must be consumed exactly once.
static i32 submit_present(void* device, void* queue, struct present* p, u32 count, const u64* semaphores) {
    u32 local[8];
    u32* stages = count <= 8 ? local : malloc((usize)count * sizeof(u32));
    if (!stages) return VK_ERROR_OUT_OF_HOST_MEMORY;
    for (u32 i = 0; i < count; ++i) stages[i] = VK_PIPELINE_STAGE_TRANSFER_BIT;
    VkSubmitInfo info = {0};
    info.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO;
    info.waitSemaphoreCount = count;
    info.pWaitSemaphores = semaphores;
    info.pWaitDstStageMask = stages;
    info.commandBufferCount = 1;
    info.pCommandBuffers = &p->cb;
    i32 rc = ((i32 (*)(void*, u32, const VkFence*))g_real_vkResetFences)(device, 1, &p->fence);
    if (rc == VK_SUCCESS) rc = internal_submit(queue, 1, &info, p->fence);
    if (stages != local) free(stages);
    return rc;
}

/* Present thread: the GPU is done with `p`; copy its pixels into the native buffer. */
static void copy_to_native(struct present* p) {
    /* Make device writes visible (no-op for coherent memory). */
    VkMappedMemoryRange mr = {0};
    mr.sType = VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE;
    mr.memory = p->stage_mem;
    mr.offset = 0;
    mr.size = p->stage_size;
    ((void (*)(void*, u32, const VkMappedMemoryRange*))g_real_vkInvalidateMappedMemoryRanges)(p->device, 1, &mr);

    const AHardwareBuffer_Desc desc = p->desc;
    void* dst = NULLPTR;
    int lrc = AHardwareBuffer_lock(p->ahb, AHWB_USAGE_CPU_WRITE_OFTEN, -1, NULLPTR, &dst);
    if (lrc != 0 || !dst) {
        log_str("[alr-vk] ahb lock rc="); log_int(lrc); log_str(" usage="); log_int((i64)desc.usage);
        log_str(" w="); log_int(desc.width); log_str(" h="); log_int(desc.height);
        log_str(" stride="); log_int(desc.stride); log_str(" fmt="); log_int(desc.format); log_str("\n");
        return;
    }
    u32 bpp = format_bpp(desc.format);
    u32 src_row = desc.width * bpp;
    u32 dst_stride = (desc.stride ? desc.stride : desc.width) * bpp;
    u32 row_copy = src_row < dst_stride ? src_row : dst_stride;
    const u8* src = (const u8*)p->stage_ptr;
    u8* out = (u8*)dst;
    if (src_row == dst_stride) {
        memcpy(out, src, (usize)src_row * desc.height);
    } else for (u32 y = 0; y < desc.height; y++)
        memcpy(out + (usize)y * dst_stride, src + (usize)y * src_row, row_copy);
    AHardwareBuffer_unlock(p->ahb, NULLPTR);
}

static void signal_and_close(int fd) {
    if (fd < 0) return;
    u64 one = 1;
    sys_write(fd, &one, sizeof(one));
    close(fd);
}

static void* present_thread(void* unused) {
    (void)unused;
    pthread_mutex_lock(g_present_lock);
    for (;;) {
        while (!g_ordered) pthread_cond_wait(g_present_changed, g_present_lock);
        struct present* p = g_order[0];
        pthread_mutex_unlock(g_present_lock);
#ifdef GUEST
        i32 rc = alr_present_wait(p->device, p->fence);
#else
        i32 rc = ((i32 (*)(void*, u32, const VkFence*, u32, u64))g_real_vkWaitForFences)(
            p->device, 1, &p->fence, 1, ~0UL);
#endif
        if (rc != VK_SUCCESS) { log_str("[alr-vk] present wait rc="); log_int(rc); log_str("\n"); }
        else if (p->ahb && !p->shared) copy_to_native(p);
        if (p->ahb) AHardwareBuffer_release(p->ahb);
        signal_and_close(p->fd);
        pthread_mutex_lock(g_present_lock);
        for (u32 i = 1; i < g_ordered; i++) g_order[i - 1] = g_order[i];
        g_ordered--;
        p->busy = 0;
        pthread_cond_broadcast(g_present_changed);
    }
    return NULLPTR;
}

/* Wait until no frame of `image` (0: of any image of `device`) is on its way. */
static void presents_finish(void* device, VkImage image) {
    pthread_mutex_lock(g_present_lock);
    for (;;) {
        int busy = 0;
        for (u32 i = 0; i < ENGINES * PRESENTS && !busy; i++) {
            struct present* p = &g_engines[i / PRESENTS].presents[i % PRESENTS];
            busy = p->busy && (image ? p->image == image : p->device == device);
        }
        if (!busy) break;
        pthread_cond_wait(g_present_changed, g_present_lock);
    }
    pthread_mutex_unlock(g_present_lock);
}

static struct present* present_take(struct engine* e, VkImage image) {
    struct present* p = NULLPTR;
    pthread_mutex_lock(g_present_lock);
    if (!g_present_thread) {
        long thread;
        g_present_thread = pthread_create(&thread, NULLPTR, present_thread, NULLPTR) ? -1 : 1;
        if (g_present_thread > 0) pthread_setname_np(thread, "alr-present");
        else log_str("[alr-vk] no present thread\n");
    }
    while (g_present_thread > 0 && !p) {
        for (u32 i = 0; i < PRESENTS && !p; i++) if (!e->presents[i].busy) p = &e->presents[i];
        if (!p) pthread_cond_wait(g_present_changed, g_present_lock);
    }
    if (p) { p->busy = 1; p->device = e->device; p->image = image; p->ahb = NULLPTR; p->fd = -1; p->shared = 0; }
    pthread_mutex_unlock(g_present_lock);
    return p;
}

static void present_drop(struct present* p) {
    pthread_mutex_lock(g_present_lock);
    p->busy = 0;
    pthread_cond_broadcast(g_present_changed);
    pthread_mutex_unlock(g_present_lock);
}

static void record_copy(struct present* p) {
    VkImageMemoryBarrier b1 = {0};
    b1.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER;
    b1.srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    b1.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
    b1.oldLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
    b1.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
    b1.srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
    b1.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
    b1.image = p->image;
    b1.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    b1.subresourceRange.baseMipLevel = 0;
    b1.subresourceRange.levelCount = 1;
    b1.subresourceRange.baseArrayLayer = 0;
    b1.subresourceRange.layerCount = 1;
    typedef void (*PFN_CPB)(VkCommandBuffer, u32, u32, u32, u32, const void*, u32, const void*, u32,
                            const VkImageMemoryBarrier*);
    ((PFN_CPB)g_real_vkCmdPipelineBarrier)(p->cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, NULLPTR, 0, NULLPTR, 1, &b1);

    VkBufferImageCopy region = {0};
    region.imageSubresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    region.imageSubresource.layerCount = 1;
    region.imageExtent.width = p->desc.width;
    region.imageExtent.height = p->desc.height;
    region.imageExtent.depth = 1;
    if (p->shared) region.bufferRowLength = p->desc.stride;
    ((void (*)(VkCommandBuffer, VkImage, u32, VkBuffer, u32, const VkBufferImageCopy*))
         g_real_vkCmdCopyImageToBuffer)(p->cb, p->image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                                        p->shared ? p->shared : p->stage, 1, &region);

    VkImageMemoryBarrier b2 = b1;
    b2.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
    b2.dstAccessMask = 0;
    b2.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
    b2.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
    ((PFN_CPB)g_real_vkCmdPipelineBarrier)(p->cb, VK_PIPELINE_STAGE_TRANSFER_BIT,
        VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, NULLPTR, 0, NULLPTR, 1, &b2);
}

/* Under lock(): submit what `p` is for (a copy into `ahb`, or nothing but the semaphores). On success the
 * present thread owns `p`, and `*fence` is the release fence, -1 for one that has signalled. */
static int present_start(void* queue, struct present* p, void* ahb,
                         u32 waitCount, const u64* waitSemaphores, i32* fence) {
    void* device = p->device;
    ensure_real(&g_real_vkBeginCommandBuffer, "vkBeginCommandBuffer");
    ensure_real(&g_real_vkEndCommandBuffer, "vkEndCommandBuffer");
    ensure_real(&g_real_vkResetCommandBuffer, "vkResetCommandBuffer");
    ensure_real(&g_real_vkCmdPipelineBarrier, "vkCmdPipelineBarrier");
    ensure_real(&g_real_vkCmdCopyImageToBuffer, "vkCmdCopyImageToBuffer");
    ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
    ensure_real(&g_real_vkResetFences, "vkResetFences");
    ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
    ensure_real(&g_real_vkInvalidateMappedMemoryRanges, "vkInvalidateMappedMemoryRanges");
    if (!g_real_vkResetCommandBuffer || !g_real_vkBeginCommandBuffer || !g_real_vkEndCommandBuffer || !g_real_vkCmdPipelineBarrier ||
        !g_real_vkCmdCopyImageToBuffer || !g_real_vkQueueSubmit || !g_real_vkWaitForFences ||
        !g_real_vkResetFences || !g_real_vkInvalidateMappedMemoryRanges) return 0;

    // Benchmark only. Keep Android image recycling and wait for the real
    // rendering submission, but do not transfer the pixels to the CPU.
    static int skip_readback = -1;  // protected by the release lock
    if (skip_readback < 0) {
        extern char* getenv(const char*);
        const char* sink = getenv("ALR_FRAME_SINK");
        skip_readback = sink && str_eq(sink, "no-readback");
        if (skip_readback) log_str("[alr-vk] benchmark: skipping GPU readback\n");
    }
    if (skip_readback) ahb = NULLPTR;
    if (ahb) {
        AHardwareBuffer_Desc desc = {0};
        AHardwareBuffer_describe(ahb, &desc);
        p->desc = desc;
        if (!desc.width || !desc.height) { log_str("[alr-vk] describe zero\n"); return 0; }
#ifdef GUEST
        struct swap_img* si = img_find(p->image);
        if (si) { share_native(device, si, &desc); p->shared = si->shared; }
#endif
        if (!p->shared && !engine_ensure_stage(device, p, (u64)desc.width * desc.height * format_bpp(desc.format))) {
            log_str("[alr-vk] stage create failed\n");
            return 0;
        }
    }
    if (((i32 (*)(VkCommandBuffer, u32))g_real_vkResetCommandBuffer)(p->cb, 0) != VK_SUCCESS) return 0;
    VkCommandBufferBeginInfo bi = {0};
    bi.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    if (((i32 (*)(VkCommandBuffer, const VkCommandBufferBeginInfo*))g_real_vkBeginCommandBuffer)(p->cb, &bi) != VK_SUCCESS) return 0;
    if (ahb) record_copy(p);
    if (((i32 (*)(VkCommandBuffer))g_real_vkEndCommandBuffer)(p->cb) != VK_SUCCESS) return 0;
    if (submit_present(device, queue, p, waitCount, waitSemaphores) != VK_SUCCESS) return 0;

    /* Without a fence to hand out, the caller waits for the frame instead. */
    int ours = fence ? eventfd(0, 02000000 /* EFD_CLOEXEC */) : -1;
    int theirs = ours >= 0 ? fcntl(ours, 1030 /* F_DUPFD_CLOEXEC */, 0) : -1;
    if (ours >= 0 && theirs < 0) { close(ours); ours = -1; }
    if (ahb) AHardwareBuffer_acquire(ahb);
    p->ahb = ahb;
    p->fd = ours;
    if (fence) *fence = theirs;
    VkImage image = p->image;
    pthread_mutex_lock(g_present_lock);
    g_order[g_ordered++] = p;
    pthread_cond_broadcast(g_present_changed);
    pthread_mutex_unlock(g_present_lock);
    if (ours < 0) presents_finish(device, image);
    return 1;
}

/* ------------------------------------------------------- wrapped device API */
static i32 wrap_vkCreateImage(void* device, const VkImageCreateInfo* pInfo,
                              const void* allocator, VkImage* pImage) {
    typedef i32 (*PFN_CI)(void*, const VkImageCreateInfo*, const void*, VkImage*);
    if (!g_real_vkCreateImage) g_real_vkCreateImage = real_dev("vkCreateImage");
    PFN_CI real = (PFN_CI)g_real_vkCreateImage;

    const VkNativeBufferANDROID* nb = find_native_buffer(pInfo->pNext);
    if (!nb) return real(device, pInfo, allocator, pImage);

    lock();
    VkImageCreateInfo info = *pInfo;
    /* our copy must be allowed to read the rendered image */
    info.usage |= VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    struct strip_state st[4];
    int nst = 0;
    const VkNativeBufferANDROID* first_nb = nb;
    strip_android_pnext(&info.pNext, st, &nst, &first_nb);
    i32 rc = real(device, &info, allocator, pImage);
    restore_pnext(st, nst);
    if (rc != VK_SUCCESS) { unlock(); return rc; }

    u64 mem = image_alloc_bind(device, *pImage);
    struct swap_img* si = mem ? img_alloc_slot(device, *pImage) : NULLPTR;
    if (!mem || !si) {
        unlock();
        wrap_vkDestroyImage(device, *pImage, allocator);
        if (mem) {
            ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
            if (g_real_vkFreeMemory)
                ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, mem, NULLPTR);
        }
        log_str("[alr-vk] createImage alloc/bind failed\n");
        return mem ? VK_ERROR_OUT_OF_HOST_MEMORY : VK_ERROR_OUT_OF_DEVICE_MEMORY;
    }
    si->memory = mem;
    si->ahb = first_nb->ahb;
    if (si->ahb) AHardwareBuffer_acquire(si->ahb);
    log_str("[alr-vk] createImage native img="); log_hex(*pImage);
    log_str(" mem="); log_hex(mem); log_str(" ahb="); log_hex((u64)first_nb->ahb);
    log_str(" fmt="); log_int(first_nb->format); log_str(" stride="); log_int(first_nb->stride);
    log_str("\n");
    unlock();
    return rc;
}

static void wrap_vkDestroyImage(void* device, VkImage image, const void* allocator) {
    typedef void (*PFN_DI)(void*, VkImage, const void*);
    if (!g_real_vkDestroyImage) g_real_vkDestroyImage = real_dev("vkDestroyImage");
    PFN_DI real = (PFN_DI)g_real_vkDestroyImage;
    presents_finish(device, image);
    lock();
    struct swap_img* si = img_find(image);
    if (si) {
        u64 mem = si->memory;
        void* ahb = si->ahb;
        u64 shared = si->shared, shared_mem = si->shared_mem;
        img_remove(image);
        unlock();
        real(device, image, allocator);
        if (mem) {
            ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
            if (g_real_vkFreeMemory)
                ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, mem, NULLPTR);
        }
        free_shared(device, shared, shared_mem);
        if (ahb) AHardwareBuffer_release(ahb);
        return;
    }
    unlock();
    real(device, image, allocator);
}

static void wrap_vkDestroyDevice(void* device, const void* allocator) {
    if (!device) return;
    presents_finish(device, 0); /* the application uses the device no more, so none can follow */
    lock();
    for (u32 i = 0; i < MAX_SWAP_IMAGES; i++) if (g_imgs[i].used && g_imgs[i].device == device) {
        if (g_imgs[i].ahb) AHardwareBuffer_release(g_imgs[i].ahb);
        img_remove(g_imgs[i].image);
    }
    if (device == g_device) g_device = NULLPTR;
    for (u32 i = 0; i < ENGINES; i++) {
        struct engine* e = &g_engines[i];
        if (e->device == device) memset(e, 0, sizeof(*e)); /* its objects go with the device */
        else if (e->device && !g_device) g_device = e->device;
    }
    unlock();
    ((void (*)(void*, const void*))g_real_vkDestroyDevice)(device, allocator);
}

static i32 wrap_vkBindImageMemory2(void* device, u32 count,
                                   const VkBindImageMemoryInfo* pInfos) {
    typedef i32 (*PFN_BIM2)(void*, u32, const VkBindImageMemoryInfo*);
    if (!g_real_vkBindImageMemory2) g_real_vkBindImageMemory2 = real_dev("vkBindImageMemory2");
    PFN_BIM2 real = (PFN_BIM2)g_real_vkBindImageMemory2;

    int any = 0;
    for (u32 i = 0; i < count; i++)
        if (find_native_buffer(pInfos[i].pNext)) { any = 1; break; }
    if (!any) return real(device, count, pInfos);

    lock();
    i32 result = VK_SUCCESS;
    for (u32 i = 0; i < count && result == VK_SUCCESS; i++) {
        VkBindImageMemoryInfo bi = pInfos[i];
        const VkNativeBufferANDROID* nb = find_native_buffer(bi.pNext);
        if (!nb) { result = real(device, 1, &bi); continue; }
        struct strip_state st[4];
        int nst = 0;
        const VkNativeBufferANDROID* first_nb = nb;
        strip_android_pnext(&bi.pNext, st, &nst, &first_nb);
        u64 mem = image_alloc_bind(device, bi.image);
        if (!mem) { restore_pnext(st, nst); result = VK_ERROR_OUT_OF_DEVICE_MEMORY; break; }
        bi.memory = mem;
        bi.memoryOffset = 0;
        result = real(device, 1, &bi);
        restore_pnext(st, nst);
        if (result == VK_SUCCESS) {
            struct swap_img* si = img_alloc_slot(device, bi.image);
            if (si) {
                si->memory = mem;
                si->ahb = first_nb->ahb;
                if (si->ahb) AHardwareBuffer_acquire(si->ahb);
            }
        }
    }
    unlock();
    return result;
}

static u64 swapchain_producer_usage(void) {
    return AHWB_USAGE_GPU_FRAMEBUFFER | AHWB_USAGE_GPU_SAMPLED_IMAGE |
           AHWB_USAGE_CPU_READ_OFTEN | AHWB_USAGE_CPU_WRITE_OFTEN;
}

static i32 wrap_vkGetSwapchainGrallocUsageANDROID(void* device, u32 format, u32 imageUsage, i32* usage) {
    (void)device; (void)format; (void)imageUsage;
    if (usage) *usage = (i32)swapchain_producer_usage();
    return VK_SUCCESS;
}
static i32 wrap_vkGetSwapchainGrallocUsage2ANDROID(void* device, u32 format, u32 imageUsage,
                                                   u32 swapchainUsage, u64* consumer, u64* producer) {
    (void)device; (void)format; (void)imageUsage; (void)swapchainUsage;
    if (consumer) *consumer = 0;
    if (producer) *producer = swapchain_producer_usage();
    return VK_SUCCESS;
}
static i32 wrap_vkGetSwapchainGrallocUsage3ANDROID(void* device, const void* info, u64* usage) {
    (void)device; (void)info;
    if (usage) *usage = swapchain_producer_usage();
    return VK_SUCCESS;
}
static i32 wrap_vkGetSwapchainGrallocUsage4ANDROID(void* device, const void* info, u64* usage) {
    (void)device; (void)info;
    if (usage) *usage = swapchain_producer_usage();
    return VK_SUCCESS;
}

static i32 wrap_vkAcquireImageANDROID(void* device, VkImage image, i32 nativeFenceFd,
                                      VkSemaphore semaphore, VkFence vkFence) {
    if (nativeFenceFd >= 0) {
        sync_wait(nativeFenceFd, -1);
        close(nativeFenceFd);
    }
    /* A consumer that skips a frame gives its buffer back before that frame is finished. */
    presents_finish(device, image);
    if (!semaphore && !vkFence) return VK_SUCCESS;
    lock();
    struct engine* e = engine_of(device);
    if (!e) { log_str("[alr-vk] acquire: no engine\n"); unlock(); return VK_SUCCESS; }
    ensure_real(&g_real_vkBeginCommandBuffer, "vkBeginCommandBuffer");
    ensure_real(&g_real_vkEndCommandBuffer, "vkEndCommandBuffer");
    ensure_real(&g_real_vkResetCommandBuffer, "vkResetCommandBuffer");
    ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
    if (!g_real_vkBeginCommandBuffer || !g_real_vkEndCommandBuffer ||
        !g_real_vkResetCommandBuffer || !g_real_vkQueueSubmit) {
        unlock(); return VK_SUCCESS;
    }
#ifdef GUEST
    // A signal-only submit has no command buffers. Preserve queue order and
    // both outputs without three synchronous guest command-recording RPCs.
    // Keep the existing path available for comparison on other drivers.
    static int signal_only = -1;  // protected by lock()
    if (signal_only < 0) {
        extern char* getenv(const char*);
        const char* value = getenv("ALR_VK_SIGNAL_ONLY");
        signal_only = value && str_eq(value, "1");
        if (signal_only) log_str("[alr-vk] signal-only acquire enabled\n");
    }
    if (signal_only && e->queue0) {
        VkSubmitInfo signal = {0};
        signal.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO;
        signal.signalSemaphoreCount = semaphore ? 1 : 0;
        signal.pSignalSemaphores = semaphore ? &semaphore : NULLPTR;
        i32 rc = internal_submit(e->queue0, 1, &signal, vkFence);
        unlock();
        return rc;
    }
#endif
    VkCommandBuffer cb = e->cb_signal;
    ((i32 (*)(VkCommandBuffer, u32))g_real_vkResetCommandBuffer)(cb, 0);
    VkCommandBufferBeginInfo bi = {0};
    bi.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    ((void (*)(VkCommandBuffer, const VkCommandBufferBeginInfo*))g_real_vkBeginCommandBuffer)(cb, &bi);
    ((void (*)(VkCommandBuffer))g_real_vkEndCommandBuffer)(cb);

    VkSubmitInfo sinfo = {0};
    sinfo.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO;
    sinfo.commandBufferCount = 1;
    sinfo.pCommandBuffers = &cb;
    sinfo.signalSemaphoreCount = semaphore ? 1 : 0;
    sinfo.pSignalSemaphores = &semaphore;
    i32 rc = internal_submit(
        e->queue0, 1, &sinfo, vkFence);
    if (rc != VK_SUCCESS) { log_str("[alr-vk] acquire submit rc="); log_int(rc); log_str("\n"); }
    unlock();
    return rc;
}

/* VK_KHR_external_fence_fd, answered here because the host's sync files mean nothing in the guest. Android's
 * loader needs it: it gives an application its "present finished" fence (VK_EXT_swapchain_maintenance1) by
 * importing the release fence, and calls the import without checking that the driver has it. */
struct VkImportFenceFdInfoKHR {
    u32 sType; const void* pNext; VkFence fence; u32 flags; u32 handleType; i32 fd;
};
static i32 wrap_vkImportFenceFdKHR(void* device, const VkImportFenceFdInfoKHR* info) {
    if (info->fd >= 0) {
        sync_wait(info->fd, -1);
        close(info->fd);
    }
    lock();
    i32 rc = VK_ERROR_OUT_OF_HOST_MEMORY;
    struct engine* e = engine_of(device);
    if (e) {
        ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
        if (g_real_vkQueueSubmit && e->queue0) rc = internal_submit(e->queue0, 0, NULLPTR, info->fence);
    }
    unlock();
    return rc;
}

/* Exporting waits for the fence and hands out -1, which stands for a sync file that has signalled. As the
 * extension asks, the export also resets the fence. */
struct VkFenceGetFdInfoKHR { u32 sType; const void* pNext; VkFence fence; u32 handleType; };
static i32 wrap_vkGetFenceFdKHR(void* device, const VkFenceGetFdInfoKHR* info, i32* fd) {
    if (info->handleType != 8 /* SYNC_FD */) return VK_ERROR_OUT_OF_HOST_MEMORY;
    lock();
    int ok = engine_of(device) != NULLPTR;
    ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
    ensure_real(&g_real_vkResetFences, "vkResetFences");
    ok = ok && g_real_vkWaitForFences && g_real_vkResetFences;
    unlock();
    if (!ok) return VK_ERROR_OUT_OF_HOST_MEMORY;
    i32 rc = ((i32 (*)(void*, u32, const VkFence*, u32, u64))g_real_vkWaitForFences)(
        device, 1, &info->fence, 1, ~0UL);
    if (rc != VK_SUCCESS) return rc;
    *fd = -1;
    return ((i32 (*)(void*, u32, const VkFence*))g_real_vkResetFences)(device, 1, &info->fence);
}

static i32 wrap_vkQueueSignalReleaseImageANDROID(void* queue, u32 waitCount,
                                                 const u64* waitSemaphores,
                                                 VkImage image, i32* pFence) {
    if (pFence) *pFence = -1;
    lock();
    struct swap_img* si = img_find(image);
    struct engine* e = engine_of(si ? si->device : g_device);
    unlock();
    /* Not under lock(): this may wait for an earlier frame. */
    struct present* p = e ? present_take(e, image) : NULLPTR;
    if (!p) { log_str("[alr-vk] present: no engine\n"); return VK_ERROR_OUT_OF_HOST_MEMORY; }
    lock();
    si = img_find(image);
    void* ahb = si ? si->ahb : NULLPTR;
    /* An image that is not tracked: still consume the semaphores, so that the application's queue is not
     * left waiting on an unsignalled binary semaphore. */
    int todo = ahb || (waitCount && waitSemaphores);
    int ok = todo && present_start(queue, p, ahb, waitCount, waitSemaphores, pFence);
    unlock();
    if (todo && !ok) log_str("[alr-vk] copy FAILED\n");
    if (!ok) present_drop(p);
    return VK_SUCCESS;
}

/* --------------------------------------------------- dispatch entry points */
static void* alr_gdpa(void* dev, const char* name) {
    if (!name) return NULLPTR;
    if (str_eq(name, "vkGetDeviceProcAddr")) return (void*)alr_gdpa;
    if (!g_real_gdpa) {
        g_real_gdpa = (PFN_vkGetDeviceProcAddr)vk_icdGetInstanceProcAddr(g_instance, "vkGetDeviceProcAddr");
    }
    for (usize i = 0; i < sizeof(g_wraps) / sizeof(g_wraps[0]); i++) {
        if (str_eq(name, g_wraps[i].name)) {
            if (g_wraps[i].real && !*g_wraps[i].real)
                *g_wraps[i].real = g_real_gdpa ? g_real_gdpa(dev, name) : NULLPTR;
            if (!g_wraps[i].real || *g_wraps[i].real)
                return g_wraps[i].wrap;
            return NULLPTR;
        }
    }
    return g_real_gdpa ? g_real_gdpa(dev, name) : NULLPTR;
}

static void* alr_gipa(void* instance, const char* name) {
    if (!name) return NULLPTR;
    if (instance) g_instance = instance;
    if (str_eq(name, "vkGetDeviceProcAddr")) {
        if (!g_real_gdpa)
            g_real_gdpa = (PFN_vkGetDeviceProcAddr)vk_icdGetInstanceProcAddr(instance, name);
        return (void*)alr_gdpa;
    }
    if (str_eq(name, "vkEnumerateDeviceExtensionProperties")) {
        if (!g_real_edenp) g_real_edenp = vk_icdGetInstanceProcAddr(instance, name);
        return (void*)wrap_vkEnumerateDeviceExtensionProperties;
    }
    if (str_eq(name, "vkCreateDevice")) {
        if (!g_real_create_device) g_real_create_device = vk_icdGetInstanceProcAddr(instance, name);
        return (void*)wrap_vkCreateDevice;
    }
    return vk_icdGetInstanceProcAddr(instance, name);
}

/* ------------------------------------------------------------ HAL module */
static struct hwvulkan_device_t g_dev;
static struct hw_module_t g_module;
static int open_device(const struct hw_module_t* module, const char* id,
                       struct hw_device_t** device);
static struct hw_module_methods_t g_methods = { .open = open_device };

__attribute__((visibility("default"))) struct hw_module_t HMI = {
    .tag = 0x48574d54u, /* HARDWARE_MODULE_TAG "HWMT" */
    .module_api_version = 1,
    .hal_api_version = 0x0100,
    .id = "vulkan",
    .name = "ALR Vulkan HAL bridge",
    .author = "ALR",
    .methods = &g_methods,
    .dso = 0,
};

static int open_device(const struct hw_module_t* module, const char* id,
                       struct hw_device_t** device) {
    (void)module;
    if (!id || id[0] != 'v' || id[1] != 'k' || id[2] != '0' || id[3] != 0) return -22;
    if (!g_negotiated) {
        g_negotiated = 1;
        /* Standard ICDs negotiate with the loader to unlock Vulkan 1.1+; the
         * Android HAL path never calls this, so negotiate on its behalf. */
        unsigned int v = 7;
        vk_icdNegotiateLoaderICDInterfaceVersion(&v);
    }
    g_dev.common.tag = 0x48574454u; /* HARDWARE_DEVICE_TAG "HWDT" */
    g_dev.common.version = 0x00010000u; /* HWVULKAN_DEVICE_API_VERSION_0_1 */
    g_dev.common.module = &HMI;
    g_dev.common.close = 0;
    g_dev.EnumerateInstanceExtensionProperties =
        vk_icdGetInstanceProcAddr(NULLPTR, "vkEnumerateInstanceExtensionProperties");
    g_dev.CreateInstance = vk_icdGetInstanceProcAddr(NULLPTR, "vkCreateInstance");
    g_dev.GetInstanceProcAddr = (PFN_vkGetInstanceProcAddr)alr_gipa;
    *device = &g_dev.common;
    return 0;
}
