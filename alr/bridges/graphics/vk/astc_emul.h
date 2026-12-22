// Host only: ASTC LDR textures on GPUs without ASTC (every desktop GPU but recent Intel ones).
//
// The feature and formats are reported as supported, ASTC images are created as RGBA8, and a copy
// from a buffer to such an image becomes a copy from a staging buffer. The blocks are decoded into
// it, on all cores, just before the command buffer is submitted: that is when the app must have
// finished writing the source buffer. Without this, engines decode ASTC themselves, in translated
// guest code. ALR_VK_NO_ASTC=1 turns it off.
//
// Not handled (logged once): sources that are not host visible, and copies out of ASTC images.
#pragma once
#include <pthread.h>
#include "astc.h"

typedef struct { uint8_t bw,bh,srgb; VkDevice device; } AstcFormat;
typedef struct AstcChunk {
    VkDevice device;
    VkBuffer buffer;
    VkDeviceMemory memory;
    uint8_t *base;
    size_t size,used;
    unsigned jobs; // not yet released
    struct AstcChunk *next;
} AstcChunk;
typedef struct AstcJob {
    unsigned memory;      // token of the source buffer's memory
    size_t offset;        // of the first block in that memory
    size_t row,slice;     // source bytes per block row and per layer or depth slice
    unsigned w,h,slices;
    AstcFormat format;
    AstcChunk *chunk;
    uint8_t *out;
    struct AstcJob *next;
} AstcJob;
typedef struct AstcCommands { // a command buffer with pending jobs
    VkCommandBuffer buffer;
    unsigned pool;
    AstcJob *jobs;
    struct AstcCommands *next;
} AstcCommands;

static AstcFormat astc_images[LIMIT];                       // by image token; bw==0: not ASTC
static struct { unsigned memory; size_t offset; } bound[LIMIT]; // by buffer token
static AstcCommands *astc_commands;
static AstcChunk *astc_chunks;
static uint64_t copy_source,copy_image; // tokens seen by the packet walkers
static struct { VkPhysicalDevice phys; int emulate; } astc_gpu;

static int astc_format(VkFormat f,AstcFormat *a) {
    static const uint8_t size[14][2]={{4,4},{5,4},{5,5},{6,5},{6,6},{8,5},{8,6},{8,8},{10,5},{10,6},{10,8},
                                      {10,10},{12,10},{12,12}};
    int i=(int)f-VK_FORMAT_ASTC_4x4_UNORM_BLOCK;
    if (i<0 || i>=28) return 0;
    if (a) *a=(AstcFormat){size[i/2][0],size[i/2][1],i&1,VK_NULL_HANDLE};
    return 1;
}
static int astc_emulated(VkPhysicalDevice phys) {
    if (astc_gpu.phys!=phys) {
        VkPhysicalDeviceFeatures f;
        vkGetPhysicalDeviceFeatures(phys,&f);
        astc_gpu.phys=phys;
        astc_gpu.emulate=!f.textureCompressionASTC_LDR && !getenv("ALR_VK_NO_ASTC");
        if (astc_gpu.emulate) fprintf(stderr,"alr-vk: ASTC textures are decoded on the host\n");
    }
    return astc_gpu.emulate;
}
static int astc_swap(VkFormat *f) { // the format the GPU really gets
    AstcFormat a;
    if (!astc_gpu.emulate || !astc_format(*f,&a)) return 0;
    *f=a.srgb?VK_FORMAT_R8G8B8A8_SRGB:VK_FORMAT_R8G8B8A8_UNORM;
    return 1;
}
static void astc_once(const char *what) {
    static const char *said;
    if (said!=what) fprintf(stderr,"alr-vk: ASTC emulation: %s\n",said=what);
}

/* ---- queries and object creation ---- */
static void astc_features(VkPhysicalDevice phys,VkPhysicalDeviceFeatures *f) {
    if (astc_emulated(phys)) f->textureCompressionASTC_LDR=1;
}
static void astc_enable(const VkDeviceCreateInfo *info) { // the driver must not see the feature
    if (!astc_gpu.emulate) return;
    if (info->pEnabledFeatures) ((VkPhysicalDeviceFeatures*)info->pEnabledFeatures)->textureCompressionASTC_LDR=0;
    for (VkBaseOutStructure *s=(void*)info->pNext;s;s=s->pNext)
        if (s->sType==VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2)
            ((VkPhysicalDeviceFeatures2*)s)->features.textureCompressionASTC_LDR=0;
}
static void astc_properties(VkFormatProperties *p) { // what a GPU offers for a compressed format
    p->linearTilingFeatures=p->bufferFeatures=0;
    p->optimalTilingFeatures&=VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT|VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT|
        VK_FORMAT_FEATURE_BLIT_SRC_BIT|VK_FORMAT_FEATURE_TRANSFER_SRC_BIT|VK_FORMAT_FEATURE_TRANSFER_DST_BIT;
}
#define ASTC_USAGE (VK_IMAGE_USAGE_TRANSFER_SRC_BIT|VK_IMAGE_USAGE_TRANSFER_DST_BIT|VK_IMAGE_USAGE_SAMPLED_BIT|\
                    VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT)
static int astc_unsupported(VkImageTiling tiling,VkImageUsageFlags usage,VkImageCreateFlags flags) {
    return tiling!=VK_IMAGE_TILING_OPTIMAL || (!(flags&VK_IMAGE_CREATE_EXTENDED_USAGE_BIT) && usage&~ASTC_USAGE);
}
static AstcFormat astc_image_info(VkDevice dev,const VkImageCreateInfo *info) { // returns what the app asked for
    AstcFormat a={0};
    VkImageCreateInfo *i=(void*)info;
    if (!astc_gpu.emulate || !astc_format(i->format,&a)) return (AstcFormat){0};
    a.device=dev;
    astc_swap(&i->format);
    i->flags&=~VK_IMAGE_CREATE_BLOCK_TEXEL_VIEW_COMPATIBLE_BIT;
    for (VkBaseOutStructure *s=(void*)i->pNext;s;s=s->pNext)
        if (s->sType==VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO) {
            VkImageFormatListCreateInfo *l=(void*)s;
            for (uint32_t k=0;k<l->viewFormatCount;k++) astc_swap((VkFormat*)&l->pViewFormats[k]);
        }
    return a;
}

/* ---- staging memory ---- */
static AstcChunk *astc_chunk(VkDevice dev,size_t size) {
    for (AstcChunk *c=astc_chunks;c;c=c->next)
        if (c->device==dev && c->size-c->used>=size) return c;
    AstcChunk *c=calloc(1,sizeof(*c));
    if (!c) return NULL;
    c->device=dev;
    c->size=size>(32u<<20)?size:32u<<20;
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=c->size,.usage=VK_BUFFER_USAGE_TRANSFER_SRC_BIT};
    VkMemoryRequirements req;
    VkPhysicalDeviceMemoryProperties mem;
    if (vkCreateBuffer(dev,&bi,NULL,&c->buffer)!=VK_SUCCESS) { free(c); return NULL; }
    vkGetBufferMemoryRequirements(dev,c->buffer,&req);
    vkGetPhysicalDeviceMemoryProperties(astc_gpu.phys,&mem);
    VkMemoryPropertyFlags want=VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT|VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    unsigned pick=UINT32_MAX;
    for (unsigned i=0;i<mem.memoryTypeCount;i++) {
        VkMemoryPropertyFlags f=mem.memoryTypes[i].propertyFlags;
        if (!(req.memoryTypeBits>>i&1) || (f&want)!=want) continue;
        if (pick==UINT32_MAX || !(f&VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)) pick=i; // system memory
    }
    VkMemoryAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=req.size,.memoryTypeIndex=pick};
    if (pick==UINT32_MAX || vkAllocateMemory(dev,&ai,NULL,&c->memory)!=VK_SUCCESS ||
        vkBindBufferMemory(dev,c->buffer,c->memory,0)!=VK_SUCCESS ||
        vkMapMemory(dev,c->memory,0,VK_WHOLE_SIZE,0,(void**)&c->base)!=VK_SUCCESS) {
        vkDestroyBuffer(dev,c->buffer,NULL);
        vkFreeMemory(dev,c->memory,NULL);
        free(c);
        return NULL;
    }
    c->next=astc_chunks;
    astc_chunks=c;
    return c;
}
static void astc_trim(VkDevice dev,int all) { // free unused chunks but one
    int kept=0;
    for (AstcChunk **p=&astc_chunks;*p;) {
        AstcChunk *c=*p;
        if (c->device!=dev || (!all && (c->jobs || (c->size==32u<<20 && !kept++)))) { p=&c->next; continue; }
        *p=c->next;
        vkDestroyBuffer(dev,c->buffer,NULL);
        vkFreeMemory(dev,c->memory,NULL);
        free(c);
    }
}
static void astc_free_jobs(AstcCommands *c) {
    VkDevice dev=VK_NULL_HANDLE;
    while (c->jobs) {
        AstcJob *j=c->jobs;
        c->jobs=j->next;
        dev=j->chunk->device;
        if (!--j->chunk->jobs) j->chunk->used=0;
        free(j);
    }
    if (dev) astc_trim(dev,0);
}
// The app reset, freed or restarted command buffers, so the GPU is done with their copies.
static void astc_forget(VkCommandBuffer buffer,unsigned pool) {
    for (AstcCommands **p=&astc_commands;*p;) {
        AstcCommands *c=*p;
        if (buffer?c->buffer!=buffer:c->pool!=pool) { p=&c->next; continue; }
        *p=c->next;
        astc_free_jobs(c);
        free(c);
    }
}

static void astc_reset(VkDevice dev) { // the device goes away
    while (astc_commands) astc_forget(astc_commands->buffer,0);
    astc_trim(dev,1);
}
static void astc_bind(uint64_t buffer,uint64_t memory,size_t offset) {
    if (buffer>=LIMIT || memory>=LIMIT) fail();
    bound[buffer].memory=memory;
    bound[buffer].offset=offset;
}

/* ---- decoding ---- */
typedef struct { AstcJob *job; const uint8_t *in; } AstcWork;
static struct {
    pthread_mutex_t lock;
    pthread_cond_t start,done;
    AstcWork *work;
    size_t count,index,next; // next: block row (over all slices) of work[index] to hand out
    unsigned busy;
    int threads;
} astc_pool={.lock=PTHREAD_MUTEX_INITIALIZER,.start=PTHREAD_COND_INITIALIZER,.done=PTHREAD_COND_INITIALIZER,.threads=-1};

static void astc_run(void) { // with the lock held
    while (astc_pool.index<astc_pool.count) {
        AstcWork w=astc_pool.work[astc_pool.index];
        AstcJob *j=w.job;
        unsigned rows=(j->h+j->format.bh-1)/j->format.bh;
        size_t from=astc_pool.next,total=(size_t)rows*j->slices,n=1+16384/((size_t)j->w*j->format.bh);
        if (n>total-from) n=total-from;
        astc_pool.next+=n;
        if (astc_pool.next==total) { astc_pool.index++; astc_pool.next=0; }
        astc_pool.busy++;
        pthread_mutex_unlock(&astc_pool.lock);
        for (size_t r=from;r<from+n;r++) {
            unsigned y=r%rows*j->format.bh,left=j->h-y;
            size_t pitch=(size_t)j->w*4;
            astc_row(w.in+r/rows*j->slice+r%rows*j->row,j->format.bw,j->format.bh,j->format.srgb,j->w,
                     left<j->format.bh?left:j->format.bh,j->out+(r/rows*j->h+y)*pitch,pitch);
        }
        pthread_mutex_lock(&astc_pool.lock);
        astc_pool.busy--;
    }
    if (!astc_pool.busy) pthread_cond_signal(&astc_pool.done);
}
static void *astc_worker(void *arg) {
    pthread_mutex_lock(&astc_pool.lock);
    for (;;) {
        astc_run();
        pthread_cond_wait(&astc_pool.start,&astc_pool.lock);
    }
    return arg;
}
static const uint8_t *astc_source(const AstcJob *j) {
    size_t rows=(j->h+j->format.bh-1)/j->format.bh,len=(j->slices-1)*j->slice+(rows-1)*j->row+
        (size_t)(j->w+j->format.bw-1)/j->format.bw*16;
    if (j->offset>sizes[j->memory] || len>sizes[j->memory]-j->offset) return NULL;
    if (imports[j->memory].base) return (uint8_t*)imports[j->memory].base+j->offset;
    Map *m=&mapping[j->memory]; // the guest writes the shared copy
    if (!m->shared || j->offset<m->offset || j->offset-m->offset+len>m->size) return NULL;
    return m->shared+(j->offset-m->offset);
}
static void astc_decode(AstcJob *jobs) {
    size_t n=0;
    for (AstcJob *j=jobs;j;j=j->next) n++;
    if (!n) return;
    AstcWork *work=malloc(n*sizeof(*work));
    if (!work) fail();
    n=0;
    for (AstcJob *j=jobs;j;j=j->next) {
        const uint8_t *in=astc_source(j);
        if (in) work[n++]=(AstcWork){j,in};
        else {
            astc_once("a source buffer is not readable by the host");
            memset(j->out,0,(size_t)j->w*j->h*j->slices*4);
        }
    }
    pthread_mutex_lock(&astc_pool.lock);
    if (astc_pool.threads<0) {
        long cores=sysconf(_SC_NPROCESSORS_ONLN);
        astc_pool.threads=cores>16?15:cores>2?cores-2:1; // leave room for the game's own threads
        astc_init();
        for (int i=0;i<astc_pool.threads;i++) {
            pthread_t t;
            if (!pthread_create(&t,NULL,astc_worker,NULL)) pthread_detach(t);
        }
    }
    astc_pool.work=work;
    astc_pool.count=n;
    astc_pool.index=astc_pool.next=0;
    pthread_cond_broadcast(&astc_pool.start);
    astc_run();
    while (astc_pool.busy) pthread_cond_wait(&astc_pool.done,&astc_pool.lock);
    astc_pool.count=astc_pool.index=0;
    pthread_mutex_unlock(&astc_pool.lock);
    free(work);
}
static AstcCommands *astc_find(VkCommandBuffer buffer) {
    for (AstcCommands *c=astc_commands;c;c=c->next) if (c->buffer==buffer) return c;
    return NULL;
}
static void astc_submit(VkCommandBuffer buffer) {
    AstcCommands *c=astc_commands?astc_find(buffer):NULL;
    if (c) astc_decode(c->jobs);
}
static void astc_submits(uint32_t n,const VkSubmitInfo *s) {
    for (uint32_t i=0;astc_commands && i<n;i++)
        for (uint32_t k=0;k<s[i].commandBufferCount;k++) astc_submit(s[i].pCommandBuffers[k]);
}
static void astc_submits2(uint32_t n,const VkSubmitInfo2 *s) {
    for (uint32_t i=0;astc_commands && i<n;i++)
        for (uint32_t k=0;k<s[i].commandBufferInfoCount;k++) astc_submit(s[i].pCommandBufferInfos[k].commandBuffer);
}

/* ---- copies ---- */
// If the image is an emulated one, returns the staging buffer to copy from and rewrites the region.
static VkBuffer astc_copy(VkCommandBuffer buffer,unsigned pool,VkDeviceSize *offset,uint32_t *row_length,
                          uint32_t *image_height,const VkImageSubresourceLayers *sub,const VkExtent3D *e) {
    AstcFormat a=astc_images[copy_image];
    unsigned stride=*row_length?*row_length:e->width,height=*image_height?*image_height:e->height;
    size_t row=(size_t)(stride+a.bw-1)/a.bw*16,slices=(size_t)e->depth*sub->layerCount;
    size_t size=((size_t)e->width*e->height*4*slices+15)&~15UL;
    if (!size || size>(1UL<<31)) return VK_NULL_HANDLE;
    AstcChunk *chunk=astc_chunk(a.device,size);
    AstcJob *job=calloc(1,sizeof(*job));
    if (!chunk || !job) { free(job); astc_once("out of staging memory"); return VK_NULL_HANDLE; }
    *job=(AstcJob){.memory=bound[copy_source].memory,.offset=bound[copy_source].offset+*offset,.row=row,
        .slice=row*((height+a.bh-1)/a.bh),.w=e->width,.h=e->height,.slices=slices,.format=a,.chunk=chunk,
        .out=chunk->base+chunk->used};
    AstcCommands *c=astc_find(buffer);
    if (!c) {
        c=calloc(1,sizeof(*c));
        if (!c) fail();
        *c=(AstcCommands){buffer,pool,NULL,astc_commands};
        astc_commands=c;
    }
    job->next=c->jobs;
    c->jobs=job;
    *offset=chunk->used;
    *row_length=*image_height=0;
    chunk->used+=size;
    chunk->jobs++;
    return chunk->buffer;
}
static void astc_buffer_to_image(unsigned pool,VkCommandBuffer cb,VkBuffer src,VkImage dst,VkImageLayout layout,
                                 uint32_t n,const VkBufferImageCopy *regions) {
    if (!astc_images[copy_image].bw) { vkCmdCopyBufferToImage(cb,src,dst,layout,n,regions); return; }
    for (uint32_t i=0;i<n;i++) {
        VkBufferImageCopy r=regions[i];
        VkBuffer from=astc_copy(cb,pool,&r.bufferOffset,&r.bufferRowLength,&r.bufferImageHeight,&r.imageSubresource,&r.imageExtent);
        if (from) vkCmdCopyBufferToImage(cb,from,dst,layout,1,&r);
    }
}
static void astc_buffer_to_image2(unsigned pool,VkCommandBuffer cb,const VkCopyBufferToImageInfo2 *info) {
    if (!astc_images[copy_image].bw) { vkCmdCopyBufferToImage2(cb,info); return; }
    for (uint32_t i=0;i<info->regionCount;i++) {
        VkBufferImageCopy2 r=info->pRegions[i];
        VkCopyBufferToImageInfo2 one=*info;
        one.srcBuffer=astc_copy(cb,pool,&r.bufferOffset,&r.bufferRowLength,&r.bufferImageHeight,&r.imageSubresource,&r.imageExtent);
        one.regionCount=1;
        one.pRegions=&r;
        if (one.srcBuffer) vkCmdCopyBufferToImage2(cb,&one);
    }
}
