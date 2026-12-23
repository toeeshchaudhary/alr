// Host only: ASTC LDR and ETC2/EAC textures on GPUs without them (every desktop GPU but Intel ones).
// Every phone has both. ("astc" in the names below stands for either.)
//
// The features and formats are reported as supported, such images are created as RGBA8 (R16 or RG16
// for EAC), and a copy from a buffer to such an image becomes a copy from a staging buffer. The
// blocks are decoded into it when the command buffer is submitted: that is when the app must have
// finished writing the source buffer. The GPU does it (texture_gpu.h), or this computer's cores for
// queues that cannot compute, without a working shader, and with ALR_VK_CPU_TEXTURES=1. Without this, engines decode the textures themselves, in
// translated guest code, on paths no phone ever takes: Unity's for ETC2 writes 32-bit texels into
// room for 16-bit ones, past the end of its upload buffer. ALR_VK_NO_ASTC=1 and ALR_VK_NO_ETC2=1
// turn it off.
//
// Not handled: copies out of such images and, on the cores, sources that are not host visible.
#pragma once
#include <pthread.h>
#include "astc.h"
#include "etc.h"

enum { EMULATE_ASTC=1, EMULATE_ETC2=2 };
typedef struct {
    uint8_t bw,bh,srgb;
    uint8_t etc;         // which kind of etc.h, or 0 for ASTC
    uint8_t block,texel; // bytes
    VkFormat real;       // what the GPU gets
    VkDevice device;
} AstcFormat;
typedef struct AstcChunk {
    VkDevice device;
    VkDescriptorSet set; // chunks in GPU memory, for the shader; the others are for the cores
    VkBuffer buffer;
    VkDeviceMemory memory;
    uint8_t *base;
    size_t size,used;
    unsigned jobs; // not yet released
    struct AstcChunk *next;
} AstcChunk;
typedef struct AstcJob {
    VkBuffer source;      // for the GPU, with the offset of the first block and the bytes to its last
    VkDeviceSize first,length;
    unsigned memory;      // token of the source buffer's memory
    size_t offset;        // of the first block in that memory; for the GPU, in the chunk
    size_t out_offset;    // of the first texel in the chunk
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
    VkCommandBuffer decode; // ours, to run before; once submitted
    unsigned family;        // its pool
    VkCommandBuffer *kids;  // secondary command buffers it executes
    unsigned count;
    struct AstcCommands *next;
} AstcCommands;

static AstcFormat astc_images[LIMIT];                       // by image token; bw==0: not emulated
static struct { unsigned memory; size_t offset; } bound[LIMIT]; // by buffer token
static AstcCommands *astc_commands;
static AstcChunk *astc_chunks;
static uint64_t copy_source,copy_image; // tokens seen by the packet walkers
/* phys only tells one from another: the app may have destroyed its instance since (Flutter makes one per engine). */
#define FAMILIES 16
static struct {
    VkPhysicalDevice phys;
    int emulate;
    VkPhysicalDeviceMemoryProperties memory;
    uint32_t families,max_storage;
    VkQueueFlags queues[FAMILIES];
} astc_gpu;
#include "texture_gpu.h"

static int astc_format(VkFormat f,AstcFormat *a) { // returns the family, or 0
    static const uint8_t size[14][2]={{4,4},{5,4},{5,5},{6,5},{6,6},{8,5},{8,6},{8,8},{10,5},{10,6},{10,8},
                                      {10,10},{12,10},{12,12}};
    static const struct { uint8_t kind,srgb; VkFormat real; } etc[]={
        {ETC_RGB,0,VK_FORMAT_R8G8B8A8_UNORM},{ETC_RGB,1,VK_FORMAT_R8G8B8A8_SRGB},
        {ETC_RGBA1,0,VK_FORMAT_R8G8B8A8_UNORM},{ETC_RGBA1,1,VK_FORMAT_R8G8B8A8_SRGB},
        {ETC_RGBA8,0,VK_FORMAT_R8G8B8A8_UNORM},{ETC_RGBA8,1,VK_FORMAT_R8G8B8A8_SRGB},
        {EAC_R,0,VK_FORMAT_R16_UNORM},{EAC_R_SIGNED,0,VK_FORMAT_R16_SNORM},
        {EAC_RG,0,VK_FORMAT_R16G16_UNORM},{EAC_RG_SIGNED,0,VK_FORMAT_R16G16_SNORM}};
    int e=(int)f-VK_FORMAT_ETC2_R8G8B8_UNORM_BLOCK,i=(int)f-VK_FORMAT_ASTC_4x4_UNORM_BLOCK;
    if (e>=0 && e<10) {
        int kind=etc[e].kind;
        *a=(AstcFormat){4,4,etc[e].srgb,kind,etc_block_bytes(kind),etc_texel_bytes(kind),etc[e].real,VK_NULL_HANDLE};
        return EMULATE_ETC2;
    }
    if (i<0 || i>=28) return 0;
    *a=(AstcFormat){size[i/2][0],size[i/2][1],i&1,0,16,4,i&1?VK_FORMAT_R8G8B8A8_SRGB:VK_FORMAT_R8G8B8A8_UNORM,VK_NULL_HANDLE};
    return EMULATE_ASTC;
}
static int astc_emulated(VkPhysicalDevice phys) {
    if (astc_gpu.phys!=phys) {
        VkPhysicalDeviceFeatures f;
        vkGetPhysicalDeviceFeatures(phys,&f);
        astc_gpu.phys=phys;
        vkGetPhysicalDeviceMemoryProperties(phys,&astc_gpu.memory);
        VkPhysicalDeviceProperties p;
        vkGetPhysicalDeviceProperties(phys,&p);
        astc_gpu.max_storage=p.limits.maxStorageBufferRange;
        VkQueueFamilyProperties q[FAMILIES];
        astc_gpu.families=FAMILIES;
        vkGetPhysicalDeviceQueueFamilyProperties(phys,&astc_gpu.families,q);
        for (uint32_t i=0;i<astc_gpu.families;i++) astc_gpu.queues[i]=q[i].queueFlags;
        astc_gpu.emulate=(!f.textureCompressionASTC_LDR && !getenv("ALR_VK_NO_ASTC")?EMULATE_ASTC:0)|
                         (!f.textureCompressionETC2 && !getenv("ALR_VK_NO_ETC2")?EMULATE_ETC2:0);
        if (astc_gpu.emulate) fprintf(stderr,"alr-vk: emulated texture formats:%s%s\n",
            astc_gpu.emulate&EMULATE_ASTC?" ASTC":"",astc_gpu.emulate&EMULATE_ETC2?" ETC2":"");
    }
    return astc_gpu.emulate;
}
static int astc_swap(VkFormat *f) { // the format the GPU really gets
    AstcFormat a;
    if (!(astc_format(*f,&a)&astc_gpu.emulate)) return 0;
    *f=a.real;
    return 1;
}
static void astc_once(const char *what) {
    static const char *said;
    if (said!=what) fprintf(stderr,"alr-vk: texture emulation: %s\n",said=what);
}

/* ---- queries and object creation ---- */
static void astc_features(VkPhysicalDevice phys,VkPhysicalDeviceFeatures *f) {
    int e=astc_emulated(phys);
    if (e&EMULATE_ASTC) f->textureCompressionASTC_LDR=1;
    if (e&EMULATE_ETC2) f->textureCompressionETC2=1;
}
static void astc_hide(VkPhysicalDeviceFeatures *f) {
    if (astc_gpu.emulate&EMULATE_ASTC) f->textureCompressionASTC_LDR=0;
    if (astc_gpu.emulate&EMULATE_ETC2) f->textureCompressionETC2=0;
}
static void astc_enable(const VkDeviceCreateInfo *info) { // the driver must not see the features
    if (!astc_gpu.emulate) return;
    if (info->pEnabledFeatures) astc_hide((VkPhysicalDeviceFeatures*)info->pEnabledFeatures);
    for (VkBaseOutStructure *s=(void*)info->pNext;s;s=s->pNext)
        if (s->sType==VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2)
            astc_hide(&((VkPhysicalDeviceFeatures2*)s)->features);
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
    if (!(astc_format(i->format,&a)&astc_gpu.emulate)) return (AstcFormat){0};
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
#define CHUNK_SIZE (32u<<20)
static AstcChunk *gpu_chunk(VkDevice dev,size_t size) {
    unsigned n=0;
    for (AstcChunk *c=astc_chunks;c;c=c->next) if (c->set) {
        if (c->device==dev && c->size-c->used>=size) return c;
        n++;
    }
    if (n>=GPU_CHUNKS || size>gpu_limit()) return NULL;
    AstcChunk *c=calloc(1,sizeof(*c));
    if (!c) return NULL;
    c->device=dev;
    c->size=size>CHUNK_SIZE?size:CHUNK_SIZE;
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=c->size,
        .usage=VK_BUFFER_USAGE_TRANSFER_SRC_BIT|VK_BUFFER_USAGE_TRANSFER_DST_BIT|VK_BUFFER_USAGE_STORAGE_BUFFER_BIT};
    VkDescriptorSetAllocateInfo si={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,.descriptorPool=shader.sets,
        .descriptorSetCount=1,.pSetLayouts=&shader.layout};
    if (vkCreateBuffer(dev,&bi,NULL,&c->buffer)!=VK_SUCCESS ||
        !gpu_memory(dev,c->buffer,VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT,0,&c->memory) ||
        vkAllocateDescriptorSets(dev,&si,&c->set)!=VK_SUCCESS) {
        vkDestroyBuffer(dev,c->buffer,NULL);
        vkFreeMemory(dev,c->memory,NULL);
        free(c);
        return NULL;
    }
    VkDescriptorBufferInfo info[2]={{c->buffer,0,VK_WHOLE_SIZE},{shader.tables,0,VK_WHOLE_SIZE}};
    VkWriteDescriptorSet write={.sType=VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,.dstSet=c->set,.descriptorCount=2,
        .descriptorType=VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,.pBufferInfo=info};
    vkUpdateDescriptorSets(dev,1,&write,0,NULL);
    c->next=astc_chunks;
    astc_chunks=c;
    return c;
}
static AstcChunk *astc_chunk(VkDevice dev,size_t size) {
    for (AstcChunk *c=astc_chunks;c;c=c->next)
        if (c->device==dev && !c->set && c->size-c->used>=size) return c;
    AstcChunk *c=calloc(1,sizeof(*c));
    if (!c) return NULL;
    c->device=dev;
    c->size=size>CHUNK_SIZE?size:CHUNK_SIZE;
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=c->size,.usage=VK_BUFFER_USAGE_TRANSFER_SRC_BIT};
    VkMemoryRequirements req;
    if (vkCreateBuffer(dev,&bi,NULL,&c->buffer)!=VK_SUCCESS) { free(c); return NULL; }
    vkGetBufferMemoryRequirements(dev,c->buffer,&req);
    const VkPhysicalDeviceMemoryProperties mem=astc_gpu.memory;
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
static void astc_trim(VkDevice dev,int all) { // free unused chunks but a few
    int kept=0; // new ones take time in the middle of a game
    for (AstcChunk **p=&astc_chunks;*p;) {
        AstcChunk *c=*p;
        if (c->device!=dev || (!all && (c->jobs || (c->size==CHUNK_SIZE && kept++<4)))) { p=&c->next; continue; }
        *p=c->next;
        if (c->set) vkFreeDescriptorSets(dev,shader.sets,1,&c->set);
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
        if (c->decode) vkFreeCommandBuffers(shader.device,shader.pools[c->family],1,&c->decode);
        astc_free_jobs(c);
        free(c->kids);
        free(c);
    }
}

static void astc_reset(VkDevice dev) { // the device goes away
    while (astc_commands) astc_forget(astc_commands->buffer,0);
    astc_trim(dev,1);
    if (shader.device==dev) gpu_reset();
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
            size_t pitch=(size_t)j->w*j->format.texel;
            const uint8_t *in=w.in+r/rows*j->slice+r%rows*j->row;
            uint8_t *out=j->out+(r/rows*j->h+y)*pitch;
            unsigned h=left<j->format.bh?left:j->format.bh;
            if (j->format.etc) etc_row(in,j->format.etc,j->w,h,out,pitch);
            else astc_row(in,j->format.bw,j->format.bh,j->format.srgb,j->w,h,out,pitch);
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
        (size_t)(j->w+j->format.bw-1)/j->format.bw*j->format.block;
    if (j->offset>sizes[j->memory] || len>sizes[j->memory]-j->offset) return NULL;
    if (imports[j->memory].base) return (uint8_t*)imports[j->memory].base+j->offset;
    Map *m=&mapping[j->memory]; // the guest writes the shared copy
    if (!m->shared || j->offset<m->offset || j->offset-m->offset+len>m->size) return NULL;
    return m->shared+(j->offset-m->offset);
}
static void astc_decode(AstcJob *jobs) {
    size_t n=0;
    for (AstcJob *j=jobs;j;j=j->next) n+=!j->chunk->set;
    if (!n) return;
    AstcWork *work=malloc(n*sizeof(*work));
    if (!work) fail();
    n=0;
    for (AstcJob *j=jobs;j;j=j->next) if (!j->chunk->set) {
        const uint8_t *in=astc_source(j);
        if (in) work[n++]=(AstcWork){j,in};
        else {
            astc_once("a source buffer is not readable by the host");
            memset(j->out,0,(size_t)j->w*j->h*j->slices*j->format.texel);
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
static AstcCommands *astc_commands_of(VkCommandBuffer buffer,unsigned pool) {
    AstcCommands *c=astc_find(buffer);
    if (c) return c;
    c=calloc(1,sizeof(*c));
    if (!c) fail();
    *c=(AstcCommands){.buffer=buffer,.pool=pool,.next=astc_commands};
    return astc_commands=c;
}
static void astc_execute(VkCommandBuffer buffer,unsigned pool,uint32_t n,const VkCommandBuffer *kids) {
    for (uint32_t i=0;astc_commands && i<n;i++) {
        if (!astc_find(kids[i])) continue;
        AstcCommands *c=astc_commands_of(buffer,pool);
        c->kids=realloc(c->kids,(c->count+1)*sizeof(*c->kids));
        if (!c->kids) fail();
        c->kids[c->count++]=kids[i];
    }
}
static void gpu_barrier(VkCommandBuffer cb,VkPipelineStageFlags from,VkAccessFlags wrote,VkPipelineStageFlags to,VkAccessFlags reads) {
    VkMemoryBarrier m={.sType=VK_STRUCTURE_TYPE_MEMORY_BARRIER,.srcAccessMask=wrote,.dstAccessMask=reads};
    vkCmdPipelineBarrier(cb,from,to,0,1,&m,0,NULL,0,NULL);
}
static void gpu_record(AstcCommands *c) {
    unsigned family=families[c->pool]-1;
    VkCommandPoolCreateInfo pi={.sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,.queueFamilyIndex=family,
        .flags=VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT};
    if (!shader.pools[family] && vkCreateCommandPool(shader.device,&pi,NULL,&shader.pools[family])!=VK_SUCCESS) fail();
    VkCommandBufferAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=shader.pools[family],.commandBufferCount=1};
    VkCommandBufferBeginInfo bi={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,.flags=VK_COMMAND_BUFFER_USAGE_SIMULTANEOUS_USE_BIT};
    VkCommandBuffer cb;
    if (vkAllocateCommandBuffers(shader.device,&ai,&cb)!=VK_SUCCESS || vkBeginCommandBuffer(cb,&bi)!=VK_SUCCESS) fail();
    c->decode=cb;
    c->family=family;
    // Earlier work may have written the source, or still read what was in this memory before.
    gpu_barrier(cb,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,VK_ACCESS_MEMORY_WRITE_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT|VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_ACCESS_TRANSFER_READ_BIT|VK_ACCESS_TRANSFER_WRITE_BIT|VK_ACCESS_SHADER_WRITE_BIT);
    for (AstcJob *j=c->jobs;j;j=j->next) if (j->chunk->set) {
        VkBufferCopy copy={j->first,j->offset,j->length};
        vkCmdCopyBuffer(cb,j->source,j->chunk->buffer,1,&copy);
    }
    gpu_barrier(cb,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_WRITE_BIT,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_ACCESS_SHADER_READ_BIT);
    VkPipeline bound_pipeline=VK_NULL_HANDLE;
    VkDescriptorSet bound_set=VK_NULL_HANDLE;
    for (AstcJob *j=c->jobs;j;j=j->next) if (j->chunk->set) {
        const AstcFormat *f=&j->format;
        VkPipeline p=f->etc?shader.etc:shader.astc;
        if (p!=bound_pipeline) vkCmdBindPipeline(cb,VK_PIPELINE_BIND_POINT_COMPUTE,bound_pipeline=p);
        if (j->chunk->set!=bound_set) {
            bound_set=j->chunk->set;
            vkCmdBindDescriptorSets(cb,VK_PIPELINE_BIND_POINT_COMPUTE,shader.pipelines,0,1,&bound_set,0,NULL);
        }
        GpuPush push={j->offset/4,j->out_offset/4,j->row/4,j->slice/4,(j->w+f->bw-1)/f->bw,(j->h+f->bh-1)/f->bh,j->slices,
            f->bw,f->bh,f->etc?f->etc:f->srgb};
        vkCmdPushConstants(cb,shader.pipelines,VK_SHADER_STAGE_COMPUTE_BIT,0,sizeof(push),&push);
        vkCmdDispatch(cb,(push.columns+7)/8,(push.rows*push.slices+7)/8,1);
    }
    gpu_barrier(cb,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_ACCESS_SHADER_WRITE_BIT,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_READ_BIT);
    if (vkEndCommandBuffer(cb)!=VK_SUCCESS) fail();
}
// Decode what `buffer` needs. Command buffers that must run before it are added to `out`.
static uint32_t astc_submit(VkCommandBuffer buffer,VkCommandBuffer *out) {
    AstcCommands *c=astc_find(buffer);
    uint32_t n=0;
    if (!c) return 0;
    for (unsigned i=0;i<c->count;i++) n+=astc_submit(c->kids[i],out?out+n:NULL);
    int on_gpu=0;
    for (AstcJob *j=c->jobs;j;j=j->next) on_gpu|=j->chunk->set!=VK_NULL_HANDLE;
    if (!out) return n+on_gpu; // only counting
    astc_decode(c->jobs);
    if (!on_gpu) return n;
    if (!c->decode) gpu_record(c);
    out[n]=c->decode;
    return n+1;
}
// The packet's own arrays are too short for more. These live until the thread's next submission.
static __thread void **astc_lists;
static __thread unsigned astc_list_count;
static void astc_release_lists(void) {
    while (astc_list_count) free(astc_lists[--astc_list_count]);
}
static void *astc_list(size_t size) {
    astc_lists=realloc(astc_lists,(astc_list_count+1)*sizeof(*astc_lists));
    void *p=calloc(1,size);
    if (!astc_lists || !p) fail();
    return astc_lists[astc_list_count++]=p;
}
static void astc_submits(uint32_t n,const VkSubmitInfo *s) {
    astc_release_lists();
    for (uint32_t i=0;astc_commands && i<n;i++) {
        uint32_t count=s[i].commandBufferCount,more=0;
        for (uint32_t k=0;k<count;k++) more+=astc_submit(s[i].pCommandBuffers[k],NULL);
        VkCommandBuffer *list=astc_list((count+more)*sizeof(*list)+1);
        uint32_t at=0;
        for (uint32_t k=0;k<count;k++) {
            at+=astc_submit(s[i].pCommandBuffers[k],list+at);
            list[at++]=s[i].pCommandBuffers[k];
        }
        ((VkSubmitInfo*)s)[i].pCommandBuffers=list;
        ((VkSubmitInfo*)s)[i].commandBufferCount=at;
    }
}
static void astc_submits2(uint32_t n,const VkSubmitInfo2 *s) {
    astc_release_lists();
    for (uint32_t i=0;astc_commands && i<n;i++) {
        uint32_t count=s[i].commandBufferInfoCount,more=0;
        for (uint32_t k=0;k<count;k++) more+=astc_submit(s[i].pCommandBufferInfos[k].commandBuffer,NULL);
        VkCommandBufferSubmitInfo *list=astc_list((count+more)*sizeof(*list)+1);
        VkCommandBuffer *first=astc_list(more*sizeof(*first)+1);
        uint32_t at=0;
        for (uint32_t k=0;k<count;k++) {
            uint32_t m=astc_submit(s[i].pCommandBufferInfos[k].commandBuffer,first);
            for (uint32_t q=0;q<m;q++) {
                list[at]=s[i].pCommandBufferInfos[k]; // for the device mask
                list[at].pNext=NULL;
                list[at++].commandBuffer=first[q];
            }
            list[at++]=s[i].pCommandBufferInfos[k];
        }
        ((VkSubmitInfo2*)s)[i].pCommandBufferInfos=list;
        ((VkSubmitInfo2*)s)[i].commandBufferInfoCount=at;
    }
}

/* ---- copies ---- */
// If the image is an emulated one, returns the staging buffer to copy from and rewrites the region.
static VkBuffer astc_copy(VkCommandBuffer buffer,unsigned pool,VkBuffer source,VkDeviceSize *offset,uint32_t *row_length,
                          uint32_t *image_height,const VkImageSubresourceLayers *sub,const VkExtent3D *e) {
    AstcFormat a=astc_images[copy_image];
    unsigned stride=*row_length?*row_length:e->width,height=*image_height?*image_height:e->height;
    size_t row=(size_t)(stride+a.bw-1)/a.bw*a.block,slices=(size_t)e->depth*sub->layerCount;
    size_t slice=row*((height+a.bh-1)/a.bh),columns=(e->width+a.bw-1)/a.bw,rows=(e->height+a.bh-1)/a.bh;
    size_t length=(slices-1)*slice+(rows-1)*row+columns*a.block,blocks=(length+15)&~15UL;
    size_t whole=(columns*a.bw*rows*a.bh*a.texel*slices+15)&~15UL; // the shader writes whole blocks
    size_t size=((size_t)e->width*e->height*a.texel*slices+15)&~15UL;
    if (!size || whole>(1UL<<31) || blocks>(1UL<<31)) return VK_NULL_HANDLE;
    AstcChunk *chunk=NULL;
    // More work groups than any texture has: 65535 is what every GPU allows.
    if (families[pool] && gpu_ready(a.device) && rows*slices/8<65535) chunk=gpu_chunk(a.device,blocks+whole);
    int on_gpu=chunk!=NULL;
    if (!on_gpu) chunk=astc_chunk(a.device,size);
    AstcJob *job=calloc(1,sizeof(*job));
    if (!chunk || !job) { free(job); astc_once("out of staging memory"); return VK_NULL_HANDLE; }
    *job=(AstcJob){.row=row,.slice=slice,.w=e->width,.h=e->height,.slices=slices,.format=a,.chunk=chunk};
    if (on_gpu) {
        job->source=source;
        job->first=*offset;
        job->length=length;
        job->offset=chunk->used;
        job->out_offset=chunk->used+blocks;
        size=blocks+whole;
        *row_length=columns*a.bw;
        *image_height=rows*a.bh;
    } else {
        job->memory=bound[copy_source].memory;
        job->offset=bound[copy_source].offset+*offset;
        job->out_offset=chunk->used;
        job->out=chunk->base+chunk->used;
        *row_length=*image_height=0;
    }
    AstcCommands *c=astc_commands_of(buffer,pool);
    job->next=c->jobs;
    c->jobs=job;
    *offset=job->out_offset;
    chunk->used+=size;
    chunk->jobs++;
    return chunk->buffer;
}
static void astc_buffer_to_image(unsigned pool,VkCommandBuffer cb,VkBuffer src,VkImage dst,VkImageLayout layout,
                                 uint32_t n,const VkBufferImageCopy *regions) {
    if (!astc_images[copy_image].bw) { vkCmdCopyBufferToImage(cb,src,dst,layout,n,regions); return; }
    for (uint32_t i=0;i<n;i++) {
        VkBufferImageCopy r=regions[i];
        VkBuffer from=astc_copy(cb,pool,src,&r.bufferOffset,&r.bufferRowLength,&r.bufferImageHeight,&r.imageSubresource,&r.imageExtent);
        if (from) vkCmdCopyBufferToImage(cb,from,dst,layout,1,&r);
    }
}
static void astc_buffer_to_image2(unsigned pool,VkCommandBuffer cb,const VkCopyBufferToImageInfo2 *info) {
    if (!astc_images[copy_image].bw) { vkCmdCopyBufferToImage2(cb,info); return; }
    for (uint32_t i=0;i<info->regionCount;i++) {
        VkBufferImageCopy2 r=info->pRegions[i];
        VkCopyBufferToImageInfo2 one=*info;
        one.srcBuffer=astc_copy(cb,pool,info->srcBuffer,&r.bufferOffset,&r.bufferRowLength,&r.bufferImageHeight,&r.imageSubresource,&r.imageExtent);
        one.regionCount=1;
        one.pRegions=&r;
        if (one.srcBuffer) vkCmdCopyBufferToImage2(cb,&one);
    }
}
