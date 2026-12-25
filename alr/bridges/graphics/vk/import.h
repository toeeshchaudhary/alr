// Host-only optional fast path. Expose an extra coherent system-memory type
// only for ordinary buffers and linear images that can import a Linux host
// allocation. Keep original memory indices intact for everything else.
//
// Sharing is also what makes coherent memory coherent: other mappings are
// copies, refreshed for the guest only by vkInvalidateMappedMemoryRanges, which
// an app need not call on a coherent type (Unity reads GPU culling results back
// through a mapped linear image without it).
#pragma once
#define HOST_ALLOC VK_EXTERNAL_MEMORY_HANDLE_TYPE_HOST_ALLOCATION_BIT_EXT
typedef struct Imported {
    int file;
    void *base;
    size_t len;
} Imported;
static Imported imports[LIMIT], pending_import;
static unsigned char can_import[LIMIT]; // by buffer or image token
static struct {
    unsigned real, extra, visible;
    size_t align; // 0: not looked at yet, or not possible
} direct;
// One GPU has a handle in every instance, and an app has several of those too.
static VkPhysicalDevice seen[16];
static unsigned nseen;
static int importable_from(VkPhysicalDevice phys) {
    for (unsigned i=0;phys && i<nseen;i++) if (seen[i]==phys) return 1;
    return 0;
}
// The devices that can import. An app has several: Android's own drawing, a game's, one an engine makes for
// a moment to look at the driver.
typedef PFN_vkGetMemoryHostPointerPropertiesEXT HostQuery;
static struct { VkDevice device; VkPhysicalDevice phys; HostQuery query; } importers[16];
static HostQuery importer(VkDevice device,VkPhysicalDevice *phys) {
    for (unsigned i=0;i<sizeof(importers)/sizeof(importers[0]);i++)
        if (importers[i].device==device) { if(phys)*phys=importers[i].phys; return importers[i].query; }
    return NULL;
}
static void forget_importer(VkDevice device) {
    for (unsigned i=0;device && i<sizeof(importers)/sizeof(importers[0]);i++)
        if (importers[i].device==device) importers[i].device=NULL;
}

static void drop_import(Imported *m) {
    if (m->base) {
        munmap(m->base,m->len);
        close(m->file);
        *m=(Imported){0};
    }
}
static int make_import(Imported *m, size_t len) {
    int f=memfd_create("alr-vk-direct",MFD_CLOEXEC|MFD_ALLOW_SEALING);
    if (f<0) return 0;
    if (ftruncate(f,len) || fcntl(f,F_ADD_SEALS,F_SEAL_SHRINK|F_SEAL_GROW|F_SEAL_SEAL)<0) {
        close(f); return 0;
    }
    void *base=mmap(NULL,len,PROT_READ|PROT_WRITE,MAP_SHARED,f,0);
    if (base==MAP_FAILED) { close(f); return 0; }
    *m=(Imported){f,base,len};
    return 1;
}
// The guest's own memory, shared as a file: a native buffer the GPU is to draw into.
static int take_import(Imported *m, size_t len) {
    struct stat s;
    if (given_file<0 || fstat(given_file,&s) || !S_ISREG(s.st_mode) || (size_t)s.st_size<len) return 0;
    void *base=mmap(NULL,len,PROT_READ|PROT_WRITE,MAP_SHARED,given_file,0);
    if (base==MAP_FAILED) return 0;
    *m=(Imported){given_file,base,len};
    given_file=-1;
    return 1;
}
static int has_import(VkPhysicalDevice phys) {
    if (getenv("ALR_VK_NO_IMPORT")) return 0;
    VkExtensionProperties exts[512];
    uint32_t n=512;
    if (vkEnumerateDeviceExtensionProperties(phys,NULL,&n,exts)<0) return 0;
    for(unsigned i=0;i<n;i++)
        if(!strcmp(exts[i].extensionName,VK_EXT_EXTERNAL_MEMORY_HOST_EXTENSION_NAME))return 1;
    return 0;
}
static void look_at(VkPhysicalDevice phys,const VkPhysicalDeviceMemoryProperties *p) {
    if (p->memoryTypeCount>=VK_MAX_MEMORY_TYPES || !has_import(phys)) return;
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(phys,&props);
    if (props.apiVersion<VK_API_VERSION_1_1) return;
    VkPhysicalDeviceExternalMemoryHostPropertiesEXT host={
        .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_MEMORY_HOST_PROPERTIES_EXT};
    VkPhysicalDeviceProperties2 props2={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,.pNext=&host};
    vkGetPhysicalDeviceProperties2(phys,&props2);
    if (!host.minImportedHostPointerAlignment || host.minImportedHostPointerAlignment>4096) return;
    unsigned pick=UINT32_MAX, visible=0;
    for(unsigned i=0;i<p->memoryTypeCount;i++) {
        VkMemoryPropertyFlags flags=p->memoryTypes[i].propertyFlags;
        if(flags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT) visible|=1u<<i;
        if((flags & (VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT|VK_MEMORY_PROPERTY_HOST_COHERENT_BIT))
             !=(VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT|VK_MEMORY_PROPERTY_HOST_COHERENT_BIT))continue;
        if(flags & (VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT|VK_MEMORY_PROPERTY_PROTECTED_BIT))continue;
        if(pick==UINT32_MAX || (flags & VK_MEMORY_PROPERTY_HOST_CACHED_BIT))pick=i;
    }
    if(pick==UINT32_MAX)return;
    // Memory type numbers are per GPU: a second, different one goes without.
    if(direct.align && (direct.real!=pick || direct.extra!=p->memoryTypeCount || direct.visible!=visible))return;
    direct.real=pick;
    direct.extra=p->memoryTypeCount;
    direct.visible=visible;
    direct.align=4096;
    seen[nseen++]=phys;
}
static void memory_types(VkPhysicalDevice phys,VkPhysicalDeviceMemoryProperties *p) {
    if(!importable_from(phys) && nseen<sizeof(seen)/sizeof(seen[0])) look_at(phys,p);
    if(importable_from(phys) && p->memoryTypeCount==direct.extra) {
        p->memoryTypes[direct.extra]=p->memoryTypes[direct.real];
        p->memoryTypeCount++;
    }
}
static VkResult create_device(VkPhysicalDevice phys,const VkDeviceCreateInfo *info,
                              const VkAllocationCallbacks *cb,VkDevice *dev) {
    VkPhysicalDeviceMemoryProperties mem;
    vkGetPhysicalDeviceMemoryProperties(phys,&mem);
    memory_types(phys,&mem);
    unsigned slot=0;
    while (slot<sizeof(importers)/sizeof(importers[0]) && importers[slot].device) slot++;
    if(!importable_from(phys) || slot==sizeof(importers)/sizeof(importers[0]) || info->enabledExtensionCount>=128)
        return vkCreateDevice(phys,info,cb,dev);
    const char *names[129];
    VkDeviceCreateInfo ci=*info;
    for(unsigned i=0;i<ci.enabledExtensionCount;i++) names[i]=info->ppEnabledExtensionNames[i];
    names[ci.enabledExtensionCount++]=VK_EXT_EXTERNAL_MEMORY_HOST_EXTENSION_NAME;
    ci.ppEnabledExtensionNames=names;
    VkResult rc=vkCreateDevice(phys,&ci,cb,dev);
    if(rc!=VK_SUCCESS) return vkCreateDevice(phys,info,cb,dev);
    HostQuery query=(HostQuery)vkGetDeviceProcAddr(*dev,"vkGetMemoryHostPointerPropertiesEXT");
    if(query){ importers[slot].device=*dev; importers[slot].phys=phys; importers[slot].query=query; }
    return rc;
}
static int importable_buffer(VkDevice device,const VkBufferCreateInfo *info) {
    VkPhysicalDevice phys;
    if (!importer(device,&phys) || info->flags || info->pNext) return 0;
    VkPhysicalDeviceExternalBufferInfo bi={
        .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_BUFFER_INFO,
        .usage=info->usage,.handleType=HOST_ALLOC};
    VkExternalBufferProperties bp={.sType=VK_STRUCTURE_TYPE_EXTERNAL_BUFFER_PROPERTIES};
    vkGetPhysicalDeviceExternalBufferProperties(phys,&bi,&bp);
    VkExternalMemoryFeatureFlags flags=bp.externalMemoryProperties.externalMemoryFeatures;
    return (flags & VK_EXTERNAL_MEMORY_FEATURE_IMPORTABLE_BIT) &&
           !(flags & VK_EXTERNAL_MEMORY_FEATURE_DEDICATED_ONLY_BIT);
}
static VkResult create_buffer(VkDevice dev,const VkBufferCreateInfo *info,
                              const VkAllocationCallbacks *cb,VkBuffer *out,int *eligible) {
    *eligible=importable_buffer(dev,info);
    if(*eligible) {
        VkExternalMemoryBufferCreateInfo ext={.sType=VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO,
                                            .handleTypes=HOST_ALLOC};
        VkBufferCreateInfo ci=*info;
        ci.pNext=&ext;
        if(vkCreateBuffer(dev,&ci,cb,out)==VK_SUCCESS)return VK_SUCCESS;
        *eligible=0;
    }
    return vkCreateBuffer(dev,info,cb,out);
}
static int importable_image(VkDevice device,const VkImageCreateInfo *info) {
    // Externally backed images must start UNDEFINED, not PREINITIALIZED.
    VkPhysicalDevice phys;
    if (!importer(device,&phys) || info->flags || info->pNext ||
        info->tiling!=VK_IMAGE_TILING_LINEAR || info->initialLayout!=VK_IMAGE_LAYOUT_UNDEFINED) return 0;
    VkPhysicalDeviceExternalImageFormatInfo ext={
        .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO,.handleType=HOST_ALLOC};
    VkPhysicalDeviceImageFormatInfo2 fi={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2,
        .pNext=&ext,.format=info->format,.type=info->imageType,.tiling=info->tiling,.usage=info->usage};
    VkExternalImageFormatProperties xp={.sType=VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES};
    VkImageFormatProperties2 fp={.sType=VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2,.pNext=&xp};
    if (vkGetPhysicalDeviceImageFormatProperties2(phys,&fi,&fp)!=VK_SUCCESS) return 0;
    const VkImageFormatProperties *max=&fp.imageFormatProperties;
    if (info->extent.width>max->maxExtent.width || info->extent.height>max->maxExtent.height ||
        info->extent.depth>max->maxExtent.depth || info->mipLevels>max->maxMipLevels ||
        info->arrayLayers>max->maxArrayLayers || !(info->samples & max->sampleCounts)) return 0;
    VkExternalMemoryFeatureFlags flags=xp.externalMemoryProperties.externalMemoryFeatures;
    return (flags & VK_EXTERNAL_MEMORY_FEATURE_IMPORTABLE_BIT) &&
           !(flags & VK_EXTERNAL_MEMORY_FEATURE_DEDICATED_ONLY_BIT);
}
static VkResult create_image(VkDevice dev,const VkImageCreateInfo *info,
                             const VkAllocationCallbacks *cb,VkImage *out,int *eligible) {
    *eligible=importable_image(dev,info);
    if(*eligible) {
        VkExternalMemoryImageCreateInfo ext={.sType=VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
                                           .handleTypes=HOST_ALLOC};
        VkImageCreateInfo ci=*info;
        ci.pNext=&ext;
        if(vkCreateImage(dev,&ci,cb,out)==VK_SUCCESS)return VK_SUCCESS;
        *eligible=0;
    }
    return vkCreateImage(dev,info,cb,out);
}
static void buffer_types(VkMemoryRequirements *req,unsigned id) {
    if(!can_import[id] || !(req->memoryTypeBits & (1u<<direct.real)))return;
    req->memoryTypeBits=(req->memoryTypeBits & ~direct.visible) | (1u<<direct.extra);
}
static VkResult allocate_memory(VkDevice dev,const VkMemoryAllocateInfo *info,
                                const VkAllocationCallbacks *cb,VkDeviceMemory *out) {
    if(info->memoryTypeIndex!=direct.extra)
        return vkAllocateMemory(dev,info,cb,out);
    VkMemoryAllocateInfo ci=*info;
    ci.memoryTypeIndex=direct.real;
    HostQuery query=importer(dev,NULL);
    if(!query)
        return vkAllocateMemory(dev,&ci,cb,out);
    size_t size=info->allocationSize;
    size_t whole=(size+direct.align-1)&~(direct.align-1);
    for (int own=given_file<0; !info->pNext && size && size<=(1UL<<31) && own<2; own++) {
        if (!(own?make_import:take_import)(&pending_import,whole)) continue;
        VkMemoryHostPointerPropertiesEXT hp={.sType=VK_STRUCTURE_TYPE_MEMORY_HOST_POINTER_PROPERTIES_EXT};
        VkImportMemoryHostPointerInfoEXT ext={.sType=VK_STRUCTURE_TYPE_IMPORT_MEMORY_HOST_POINTER_INFO_EXT,
            .pHostPointer=pending_import.base,.handleType=HOST_ALLOC};
        if(query(dev,HOST_ALLOC,ext.pHostPointer,&hp)==VK_SUCCESS &&
           (hp.memoryTypeBits & (1u<<direct.real))) {
            ci.pNext=&ext;
            ci.allocationSize=pending_import.len;
            if(vkAllocateMemory(dev,&ci,cb,out)==VK_SUCCESS){
                if(!own) header.map_offset=SHARED_FILE;
                if(getenv("ALR_VK_PROFILE"))fprintf(stderr,"alr-vk: shared %zu bytes\n",size);
                return VK_SUCCESS;
            }
        }
        drop_import(&pending_import);
        ci.pNext=NULL;
        ci.allocationSize=size;
    }
    return vkAllocateMemory(dev,&ci,cb,out);
}
