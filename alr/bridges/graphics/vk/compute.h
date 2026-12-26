// Host only: compute shaders whose storage buffers are in this computer's memory.
//
// A phone's GPU shares its memory with the processor, so engines put everything there that both use, and
// let compute shaders work on it: Unity bends the skin of its characters that way. A graphics card fetches
// each value such a shader reads over PCI Express, one small piece at a time, and a shader that should take
// microseconds takes milliseconds.
//
// So such a buffer gets a twin in the card's memory. Descriptors that only compute shaders use name the twin;
// around each dispatch, what they cover is copied there, and what the shader may write is copied back.
// Copying is what the bus is good at. Data that several dispatches in a row read is copied once: until a command
// that could change a buffer some other way. All other uses, and the app, see the buffer itself, with the same
// contents at the same time as before. ALR_VK_COMPUTE_COPY=0 turns it off.
//
// Left as they are: dynamic, arrayed and update-after-bind descriptors, and large ranges.
#pragma once
#include <pthread.h>

#define TWIN_RANGE (8u<<20)   // most bytes to copy for one descriptor
#define TWIN_BUFFER (64u<<20) // largest buffer with a twin
#define TWIN_TOTAL (512ul<<20)
#define TWIN_CHUNK (16u<<20)
#define TWIN_SLOTS 16         // storage buffers in a set, or in a shader
#define TWIN_SETS 32
enum { T_BUFFER=1, T_MEMORY, T_LAYOUT, T_SET, T_MODULE, T_PIPELINE, T_COMMANDS };
typedef struct TwinChunk { VkDevice device; VkDeviceMemory memory; VkDeviceSize size,used; unsigned type,twins; struct TwinChunk *next; } TwinChunk;
typedef struct { VkBuffer buffer; VkDeviceSize offset,size; uint32_t binding; } TwinSlot;
typedef struct { uint64_t memory; VkDeviceSize at,size; VkBuffer twin; } TwinFresh;
#define TWIN_FRESH 64
typedef struct Twin {
    uint64_t key;
    int kind;
    VkDevice device;
    uint64_t parent;                  // a set's pool, a buffer's memory
    VkDeviceSize at;                  // where in it the buffer is
    VkDeviceSize size;                // a buffer's
    int slow;                         // a buffer or memory in this computer's memory, where the app can reach it
    int refused;                      // no twin to be had
    VkBuffer twin;
    TwinChunk *chunk;
    unsigned n;                       // slots or uses
    int unread;                       // a shader with more uses than fit, or that makes no sense: it may use and write all
    TwinSlot slots[TWIN_SLOTS];       // a set's; only .binding in a layout. No .buffer: not a twin
    struct { uint32_t set,binding; int writes; } uses[TWIN_SLOTS]; // a module's or pipeline's
    int texels;                       // a shader that may write buffers through storage texel descriptors
    uint64_t bound[TWIN_SETS],pipeline; // a command buffer's, and what its twins have already:
    TwinFresh *fresh;
    unsigned nfresh;
    struct Twin *next;
} Twin;
static Twin *twin_table[65536];
static TwinChunk *twin_chunks;
static VkDeviceSize twin_total;
static struct { VkDevice device; VkPhysicalDeviceMemoryProperties memory; } twin_devices[16];
// Pipelines are made on several connections at once.
static pthread_mutex_t twin_lock=PTHREAD_MUTEX_INITIALIZER;

static int twins_wanted(void) {
    static int on=-1;
    if (on<0) { const char *v=getenv("ALR_VK_COMPUTE_COPY"); on=!v || strcmp(v,"0"); }
    return on;
}
static Twin **twin_at(int kind,uint64_t key) {
    Twin **p=&twin_table[((key^(key>>32)^kind)*0x9E3779B97F4A7C15ul)>>48];
    while (*p && ((*p)->key!=key || (*p)->kind!=kind)) p=&(*p)->next;
    return p;
}
static Twin *twin_find(int kind,uint64_t key) { return *twin_at(kind,key); }
static Twin *twin_new(int kind,uint64_t key,VkDevice device) { // drops what an earlier object of that handle left
    Twin **p=twin_at(kind,key), *next=NULL;
    if (*p) next=(*p)->next;
    else *p=malloc(sizeof(Twin));
    if (!*p) fail();
    **p=(Twin){.key=key,.kind=kind,.device=device,.next=next};
    return *p;
}
static const VkPhysicalDeviceMemoryProperties *twin_memory(VkDevice device) {
    for (unsigned i=0;i<16;i++) if (twin_devices[i].device==device) return &twin_devices[i].memory;
    return NULL;
}
static void twin_drop(Twin *b) { // a buffer's twin, a command buffer's list
    free(b->fresh);
    b->fresh=NULL;
    if (!b->twin) return;
    vkDestroyBuffer(b->device,b->twin,NULL);
    b->twin=VK_NULL_HANDLE;
    TwinChunk *c=b->chunk;
    if (--c->twins) return;
    TwinChunk **p=&twin_chunks;
    while (*p!=c) p=&(*p)->next;
    *p=c->next;
    vkFreeMemory(c->device,c->memory,NULL);
    twin_total-=c->size;
    free(c);
}
static void twin_forget(int kind,uint64_t key) {
    pthread_mutex_lock(&twin_lock);
    Twin **p=twin_at(kind,key), *t=*p;
    if (t) { *p=t->next; twin_drop(t); free(t); }
    pthread_mutex_unlock(&twin_lock);
}
static void twin_sweep(VkDevice device,int kind,uint64_t parent) { // of a pool, or all of a device
    pthread_mutex_lock(&twin_lock);
    for (unsigned i=0;i<65536;i++)
        for (Twin **p=&twin_table[i];*p;) {
            Twin *t=*p;
            if (t->device==device && (!kind || (t->kind==kind && t->parent==parent))) { *p=t->next; twin_drop(t); free(t); }
            else p=&t->next;
        }
    pthread_mutex_unlock(&twin_lock);
}
static VkBuffer twin_of(Twin *b) {
    if (b->twin || b->refused) return b->twin;
    b->refused=1; // unless all goes well
    const VkPhysicalDeviceMemoryProperties *mem=twin_memory(b->device);
    if (!mem || b->size>TWIN_BUFFER) return VK_NULL_HANDLE;
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=b->size,
        .usage=VK_BUFFER_USAGE_STORAGE_BUFFER_BIT|VK_BUFFER_USAGE_TRANSFER_SRC_BIT|VK_BUFFER_USAGE_TRANSFER_DST_BIT};
    VkBuffer twin;
    if (vkCreateBuffer(b->device,&bi,NULL,&twin)!=VK_SUCCESS) return VK_NULL_HANDLE;
    VkMemoryRequirements req;
    vkGetBufferMemoryRequirements(b->device,twin,&req);
    TwinChunk *c=twin_chunks;
    VkDeviceSize at=0;
    for (;c;c=c->next) {
        at=(c->used+req.alignment-1)/req.alignment*req.alignment;
        if (c->device==b->device && req.memoryTypeBits>>c->type&1 && at<=c->size && req.size<=c->size-at) break;
    }
    if (!c) {
        VkMemoryAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=req.size>TWIN_CHUNK?req.size:TWIN_CHUNK};
        unsigned i=0;
        while (i<mem->memoryTypeCount && !(req.memoryTypeBits>>i&1 &&
            (mem->memoryTypes[i].propertyFlags&(VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT|VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT))==VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)) i++;
        ai.memoryTypeIndex=i;
        VkDeviceMemory memory;
        if (i==mem->memoryTypeCount || twin_total+ai.allocationSize>TWIN_TOTAL ||
            vkAllocateMemory(b->device,&ai,NULL,&memory)!=VK_SUCCESS) {
            vkDestroyBuffer(b->device,twin,NULL);
            return VK_NULL_HANDLE;
        }
        c=malloc(sizeof(*c));
        if (!c) fail();
        *c=(TwinChunk){.device=b->device,.memory=memory,.size=ai.allocationSize,.type=i,.next=twin_chunks};
        twin_chunks=c;
        twin_total+=c->size;
        at=0;
    }
    c->used=at+req.size;
    c->twins++;
    b->twin=twin; b->chunk=c;
    if (vkBindBufferMemory(b->device,twin,c->memory,at)!=VK_SUCCESS) { twin_drop(b); return VK_NULL_HANDLE; }
    b->refused=0;
    return twin;
}

static void twin_device(VkPhysicalDevice phys,VkDevice device) {
    if (!twins_wanted()) return;
    VkPhysicalDeviceProperties p;
    vkGetPhysicalDeviceProperties(phys,&p);
    if (p.deviceType!=VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU) return; // shares its memory, as on a phone
    for (unsigned i=0;i<16;i++) if (!twin_devices[i].device) {
        vkGetPhysicalDeviceMemoryProperties(phys,&twin_devices[i].memory);
        twin_devices[i].device=device;
        return;
    }
}
static void twin_device_gone(VkDevice device) { // before it is destroyed
    if (!device || !twin_memory(device)) return;
    twin_sweep(device,0,0);
    for (unsigned i=0;i<16;i++) if (twin_devices[i].device==device) twin_devices[i].device=VK_NULL_HANDLE;
}
static VkBufferUsageFlags twin_usage(VkDevice device,VkBufferUsageFlags usage) { // what copying needs
    return usage&VK_BUFFER_USAGE_STORAGE_BUFFER_BIT && twin_memory(device) ?
        usage|VK_BUFFER_USAGE_TRANSFER_SRC_BIT|VK_BUFFER_USAGE_TRANSFER_DST_BIT : usage;
}
static void twin_buffer(VkDevice device,const VkBufferCreateInfo *info,VkBuffer buffer) {
    if (!twin_memory(device) || !(info->usage&VK_BUFFER_USAGE_STORAGE_BUFFER_BIT) || info->flags) return;
    pthread_mutex_lock(&twin_lock);
    Twin **p=twin_at(T_BUFFER,(uint64_t)buffer);
    if (*p) twin_drop(*p);
    twin_new(T_BUFFER,(uint64_t)buffer,device)->size=info->size;
    pthread_mutex_unlock(&twin_lock);
}
static void twin_allocated(VkDevice device,unsigned type,VkDeviceMemory memory) {
    const VkPhysicalDeviceMemoryProperties *mem=twin_memory(device);
    if (!mem) return;
    if (type==direct.extra) type=direct.real;
    pthread_mutex_lock(&twin_lock);
    twin_new(T_MEMORY,(uint64_t)memory,device)->slow=type<mem->memoryTypeCount &&
        !(mem->memoryTypes[type].propertyFlags&VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    pthread_mutex_unlock(&twin_lock);
}
static void twin_bind(VkBuffer buffer,VkDeviceMemory memory,VkDeviceSize at) {
    pthread_mutex_lock(&twin_lock);
    Twin *b=twin_find(T_BUFFER,(uint64_t)buffer), *m=twin_find(T_MEMORY,(uint64_t)memory);
    if (b) { b->slow=m && m->slow; b->parent=(uint64_t)memory; b->at=at; }
    pthread_mutex_unlock(&twin_lock);
}
static VkResult twin_bind_buffer(VkDevice d,VkBuffer b,VkDeviceMemory m,VkDeviceSize o) {
    twin_bind(b,m,o);
    return vkBindBufferMemory(d,b,m,o);
}
static VkResult twin_bind_buffer2(VkDevice d,uint32_t n,const VkBindBufferMemoryInfo *infos) {
    for (uint32_t i=0;i<n;i++) twin_bind(infos[i].buffer,infos[i].memory,infos[i].memoryOffset);
    return vkBindBufferMemory2(d,n,infos);
}
static void twin_destroy_buffer(VkDevice d,VkBuffer b,const VkAllocationCallbacks *cb) {
    if (b) twin_forget(T_BUFFER,(uint64_t)b);
    vkDestroyBuffer(d,b,cb);
}
static void twin_free_memory(VkDevice d,VkDeviceMemory m,const VkAllocationCallbacks *cb) {
    if (m) twin_forget(T_MEMORY,(uint64_t)m);
    vkFreeMemory(d,m,cb);
}

static VkResult twin_create_layout(VkDevice d,const VkDescriptorSetLayoutCreateInfo *info,const VkAllocationCallbacks *cb,VkDescriptorSetLayout *out) {
    VkResult rc=vkCreateDescriptorSetLayout(d,info,cb,out);
    if (rc!=VK_SUCCESS || !twin_memory(d)) return rc;
    pthread_mutex_lock(&twin_lock);
    Twin *t=twin_new(T_LAYOUT,(uint64_t)*out,d);
    for (uint32_t i=0;!info->flags && !info->pNext && i<info->bindingCount && t->n<TWIN_SLOTS;i++) {
        const VkDescriptorSetLayoutBinding *b=&info->pBindings[i];
        if (b->descriptorType==VK_DESCRIPTOR_TYPE_STORAGE_BUFFER && b->descriptorCount==1 && b->stageFlags==VK_SHADER_STAGE_COMPUTE_BIT)
            t->slots[t->n++].binding=b->binding;
    }
    pthread_mutex_unlock(&twin_lock);
    return rc;
}
static void twin_destroy_layout(VkDevice d,VkDescriptorSetLayout l,const VkAllocationCallbacks *cb) {
    if (l) twin_forget(T_LAYOUT,(uint64_t)l);
    vkDestroyDescriptorSetLayout(d,l,cb);
}
static VkResult twin_allocate_sets(VkDevice d,const VkDescriptorSetAllocateInfo *info,VkDescriptorSet *sets) {
    VkResult rc=vkAllocateDescriptorSets(d,info,sets);
    if (rc!=VK_SUCCESS || !twin_memory(d)) return rc;
    pthread_mutex_lock(&twin_lock);
    for (uint32_t i=0;i<info->descriptorSetCount;i++) {
        Twin *l=twin_find(T_LAYOUT,(uint64_t)info->pSetLayouts[i]), **old=twin_at(T_SET,(uint64_t)sets[i]);
        if (l && l->n) {
            Twin *s=twin_new(T_SET,(uint64_t)sets[i],d);
            s->parent=(uint64_t)info->descriptorPool;
            s->n=l->n;
            memcpy(s->slots,l->slots,sizeof(s->slots));
        } else if (*old) (*old)->n=0;
    }
    pthread_mutex_unlock(&twin_lock);
    return rc;
}
static VkResult twin_free_sets(VkDevice d,VkDescriptorPool pool,uint32_t n,const VkDescriptorSet *sets) {
    for (uint32_t i=0;i<n;i++) if (sets[i]) twin_forget(T_SET,(uint64_t)sets[i]);
    return vkFreeDescriptorSets(d,pool,n,sets);
}
static void twin_destroy_pool(VkDevice d,VkDescriptorPool pool,const VkAllocationCallbacks *cb) {
    if (pool && twin_memory(d)) twin_sweep(d,T_SET,(uint64_t)pool);
    vkDestroyDescriptorPool(d,pool,cb);
}
static VkResult twin_reset_pool(VkDevice d,VkDescriptorPool pool,VkDescriptorPoolResetFlags flags) {
    if (twin_memory(d)) twin_sweep(d,T_SET,(uint64_t)pool);
    return vkResetDescriptorPool(d,pool,flags);
}
static TwinSlot *twin_slot(Twin *set,uint32_t binding) {
    for (unsigned i=0;set && i<set->n;i++) if (set->slots[i].binding==binding) return &set->slots[i];
    return NULL;
}
static void twin_update_sets(VkDevice d,uint32_t n,const VkWriteDescriptorSet *writes,uint32_t copies,const VkCopyDescriptorSet *copy) {
    if (twin_memory(d)) {
        pthread_mutex_lock(&twin_lock);
        for (uint32_t i=0;i<n;i++) {
            const VkWriteDescriptorSet *w=&writes[i];
            if (w->descriptorType!=VK_DESCRIPTOR_TYPE_STORAGE_BUFFER) continue;
            Twin *set=twin_find(T_SET,(uint64_t)w->dstSet);
            // More than one goes on in the bindings after this one.
            for (uint32_t k=0;set && k<w->descriptorCount;k++) {
                TwinSlot *s=twin_slot(set,w->dstBinding+k);
                if (!s) continue;
                s->buffer=VK_NULL_HANDLE;
                VkDescriptorBufferInfo *bi=(VkDescriptorBufferInfo*)&w->pBufferInfo[k]; // in our copy of the request
                Twin *b=twin_find(T_BUFFER,(uint64_t)bi->buffer);
                if (w->descriptorCount!=1 || !b || !b->slow || bi->offset>=b->size) continue;
                VkDeviceSize size=bi->range==VK_WHOLE_SIZE?b->size-bi->offset:bi->range;
                VkBuffer twin;
                if (!size || size>TWIN_RANGE || size>b->size-bi->offset || !(twin=twin_of(b))) continue;
                *s=(TwinSlot){.buffer=bi->buffer,.offset=bi->offset,.size=size,.binding=s->binding};
                bi->buffer=twin;
            }
        }
        for (uint32_t i=0;i<copies;i++) for (uint32_t k=0;k<copy[i].descriptorCount;k++) {
            // The descriptor itself, twin or not, is copied by the driver.
            TwinSlot *to=twin_slot(twin_find(T_SET,(uint64_t)copy[i].dstSet),copy[i].dstBinding+k);
            TwinSlot *from=twin_slot(twin_find(T_SET,(uint64_t)copy[i].srcSet),copy[i].srcBinding+k);
            if (!to) continue;
            uint32_t binding=to->binding;
            *to=from?*from:(TwinSlot){0};
            to->binding=binding;
        }
        pthread_mutex_unlock(&twin_lock);
    }
    vkUpdateDescriptorSets(d,n,writes,copies,copy);
}

// Which storage buffers a shader has, and which of them it may write.
static void twin_read_shader(Twin *t,const uint32_t *code,size_t words) {
    t->unread=1;
    if (words<5 || code[0]!=0x07230203) return;
    uint32_t ids=code[3];
    if (!ids || ids>1u<<20) return;
    struct Id { uint32_t set,binding,type,members,readonly; uint8_t has,ro,storage; } *id=calloc(ids,sizeof(*id));
    if (!id) return;
    #define ID(x) id[(x)<ids?(x):0]
    for (size_t at=5;at<words;) {
        uint32_t len=code[at]>>16, op=code[at]&0xFFFF;
        const uint32_t *w=code+at;
        if (!len || len>words-at) { free(id); return; }
        if (op==71 && len>=3) { // OpDecorate
            if (w[2]==34 && len>3) { ID(w[1]).set=w[3]; ID(w[1]).has|=1; }
            if (w[2]==33 && len>3) { ID(w[1]).binding=w[3]; ID(w[1]).has|=2; }
            if (w[2]==24) ID(w[1]).ro=1;
            if (w[2]==3) ID(w[1]).storage=1; // BufferBlock
        } else if (op==72 && len>=4 && w[3]==24) ID(w[1]).readonly++; // OpMemberDecorate NonWritable
        else if (op==25 && len>=8 && w[3]==5 && w[7]!=1) t->texels=1; // OpTypeImage: Buffer, not only sampled
        else if (op==30 && len>=2) ID(w[1]).members=len-2; // OpTypeStruct
        else if (op==32 && len>=4) ID(w[1]).type=w[3]; // OpTypePointer
        else if (op==59 && len>=4 && ID(w[2]).has==3 && (w[3]==12 || w[3]==2)) { // OpVariable
            struct Id *v=&ID(w[2]), *s=&ID(ID(w[1]).type);
            if (w[3]==12 || s->storage) {
                if (t->n==TWIN_SLOTS) { free(id); return; }
                t->uses[t->n].set=v->set;
                t->uses[t->n].binding=v->binding;
                t->uses[t->n++].writes=!v->ro && (!s->members || s->readonly<s->members);
            }
        }
        at+=len;
    }
    #undef ID
    free(id);
    t->unread=0;
}
static VkResult twin_create_module(VkDevice d,const VkShaderModuleCreateInfo *info,const VkAllocationCallbacks *cb,VkShaderModule *out) {
    VkResult rc=vkCreateShaderModule(d,info,cb,out);
    if (rc!=VK_SUCCESS || !twin_memory(d)) return rc;
    pthread_mutex_lock(&twin_lock);
    twin_read_shader(twin_new(T_MODULE,(uint64_t)*out,d),info->pCode,info->codeSize/4);
    pthread_mutex_unlock(&twin_lock);
    return rc;
}
static void twin_destroy_module(VkDevice d,VkShaderModule m,const VkAllocationCallbacks *cb) {
    if (m) twin_forget(T_MODULE,(uint64_t)m);
    vkDestroyShaderModule(d,m,cb);
}
static VkResult twin_create_pipelines(VkDevice d,VkPipelineCache cache,uint32_t n,const VkComputePipelineCreateInfo *infos,
                                      const VkAllocationCallbacks *cb,VkPipeline *out) {
    VkResult rc=vkCreateComputePipelines(d,cache,n,infos,cb,out);
    if (!twin_memory(d)) return rc;
    pthread_mutex_lock(&twin_lock);
    for (uint32_t i=0;i<n;i++) if (out[i]) {
        Twin *p=twin_new(T_PIPELINE,(uint64_t)out[i],d), *m=twin_find(T_MODULE,(uint64_t)infos[i].stage.module);
        p->unread=!m || m->unread;
        if (!m) continue;
        p->n=m->n;
        p->texels=m->texels;
        memcpy(p->uses,m->uses,sizeof(p->uses));
    }
    pthread_mutex_unlock(&twin_lock);
    return rc;
}
static void twin_destroy_pipeline(VkDevice d,VkPipeline p,const VkAllocationCallbacks *cb) {
    if (p) twin_forget(T_PIPELINE,(uint64_t)p);
    vkDestroyPipeline(d,p,cb);
}

// The command buffers' state. Nothing is known of one until it binds something for compute.
static Twin *twin_commands(VkCommandBuffer c,int make) {
    Twin *t=twin_find(T_COMMANDS,(uint64_t)c);
    if (t || !make) return t;
    t=twin_new(T_COMMANDS,(uint64_t)c,VK_NULL_HANDLE);
    if (!(t->fresh=malloc(TWIN_FRESH*sizeof(*t->fresh)))) fail();
    return t;
}
static VkResult twin_begin(VkCommandBuffer c,const VkCommandBufferBeginInfo *info) {
    twin_forget(T_COMMANDS,(uint64_t)c);
    return vkBeginCommandBuffer(c,info);
}
static void twin_bind_pipeline(VkCommandBuffer c,VkPipelineBindPoint point,VkPipeline p) {
    if (point==VK_PIPELINE_BIND_POINT_COMPUTE && twins_wanted()) {
        pthread_mutex_lock(&twin_lock);
        twin_commands(c,1)->pipeline=(uint64_t)p;
        pthread_mutex_unlock(&twin_lock);
    }
    vkCmdBindPipeline(c,point,p);
}
static void twin_bind_sets(VkCommandBuffer c,VkPipelineBindPoint point,VkPipelineLayout l,uint32_t first,uint32_t n,
                           const VkDescriptorSet *sets,uint32_t dynamics,const uint32_t *offsets) {
    if (point==VK_PIPELINE_BIND_POINT_COMPUTE && twins_wanted()) {
        pthread_mutex_lock(&twin_lock);
        Twin *t=twin_commands(c,1);
        for (uint32_t i=0;i<n && first+i<TWIN_SETS;i++) t->bound[first+i]=(uint64_t)sets[i];
        pthread_mutex_unlock(&twin_lock);
    }
    vkCmdBindDescriptorSets(c,point,l,first,n,sets,dynamics,offsets);
}
typedef struct { VkBuffer buffer,twin; VkBufferCopy part; int back,fresh; uint64_t memory; VkDeviceSize at; } TwinCopy;
// A command that may change a buffer other than through a twin.
static void twins_stale(VkCommandBuffer c) {
    if (!twins_wanted()) return;
    pthread_mutex_lock(&twin_lock);
    Twin *t=twin_commands(c,0);
    if (t) t->nfresh=0;
    pthread_mutex_unlock(&twin_lock);
}
static void twin_barrier(VkCommandBuffer c,VkPipelineStageFlags from,VkAccessFlags wrote,VkPipelineStageFlags to,VkAccessFlags then) {
    VkMemoryBarrier b={.sType=VK_STRUCTURE_TYPE_MEMORY_BARRIER,.srcAccessMask=wrote,.dstAccessMask=then};
    vkCmdPipelineBarrier(c,from,to,0,1,&b,0,NULL,0,NULL);
}
#define TWIN_ANY (VK_PIPELINE_STAGE_ALL_COMMANDS_BIT|VK_PIPELINE_STAGE_HOST_BIT)
static unsigned twin_add(TwinCopy *list,unsigned n,const TwinSlot *s,int back) {
    Twin *b=s && s->buffer?twin_find(T_BUFFER,(uint64_t)s->buffer):NULL;
    if (b && b->twin) list[n++]=(TwinCopy){.buffer=s->buffer,.twin=b->twin,.part={s->offset,s->offset,s->size},
        .back=back,.memory=b->parent,.at=b->at+s->offset};
    return n;
}
// Copies in what the dispatch uses. `*list` is for twins_out.
static unsigned twins_in(VkCommandBuffer c,TwinCopy *list) {
    unsigned n=0,stale=0;
    pthread_mutex_lock(&twin_lock);
    Twin *t=twin_commands(c,0), *p=t?twin_find(T_PIPELINE,t->pipeline):NULL;
    int others=!p || p->unread || p->texels; // may it write a buffer that is no twin?
    if (p && !p->unread) {
        for (unsigned i=0;i<p->n;i++) {
            unsigned before=n;
            if (p->uses[i].set<TWIN_SETS)
                n=twin_add(list,n,twin_slot(twin_find(T_SET,t->bound[p->uses[i].set]),p->uses[i].binding),p->uses[i].writes);
            if (n==before && p->uses[i].writes) others=1;
        }
    } else for (unsigned i=0;t && i<TWIN_SETS;i++) {
        Twin *set=twin_find(T_SET,t->bound[i]);
        for (unsigned k=0;set && k<set->n;k++) n=twin_add(list,n,&set->slots[k],1);
    }
    for (unsigned i=0;i<n;i++) {
        TwinCopy *l=&list[i];
        for (unsigned k=0;k<t->nfresh && !l->fresh;k++) {
            TwinFresh *f=&t->fresh[k];
            l->fresh=f->twin==l->twin && l->at>=f->at && l->at+l->part.size<=f->at+f->size;
        }
        stale+=!l->fresh;
    }
    // What the twins have from now on. A buffer that shares memory with one that is written is no longer fresh.
    for (unsigned i=0;i<n;i++) for (unsigned k=0;list[i].back && k<t->nfresh;) {
        if (t->fresh[k].memory==list[i].memory && t->fresh[k].twin!=list[i].twin &&
            t->fresh[k].at<list[i].at+list[i].part.size && list[i].at<t->fresh[k].at+t->fresh[k].size) t->fresh[k]=t->fresh[--t->nfresh];
        else k++;
    }
    for (unsigned i=0;i<n;i++) if (!list[i].fresh) {
        int shared=0;
        for (unsigned k=0;k<n;k++) shared|=list[k].back && list[k].memory==list[i].memory && list[k].twin!=list[i].twin &&
            list[k].at<list[i].at+list[i].part.size && list[i].at<list[k].at+list[k].part.size;
        if (shared) continue;
        if (t->nfresh==TWIN_FRESH) t->nfresh=0;
        t->fresh[t->nfresh++]=(TwinFresh){list[i].memory,list[i].at,list[i].part.size,list[i].twin};
    }
    if (t && others) t->nfresh=0;
    pthread_mutex_unlock(&twin_lock);
    if (!stale) return n;
    twin_barrier(c,TWIN_ANY,VK_ACCESS_MEMORY_WRITE_BIT,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_READ_BIT|VK_ACCESS_TRANSFER_WRITE_BIT);
    for (unsigned i=0;i<n;i++) if (!list[i].fresh) vkCmdCopyBuffer(c,list[i].buffer,list[i].twin,1,&list[i].part);
    twin_barrier(c,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,VK_ACCESS_MEMORY_READ_BIT|VK_ACCESS_MEMORY_WRITE_BIT);
    return n;
}
static void twins_out(VkCommandBuffer c,const TwinCopy *list,unsigned n) {
    int any=0;
    for (unsigned i=0;i<n;i++) any|=list[i].back;
    if (!any) return;
    twin_barrier(c,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_ACCESS_SHADER_WRITE_BIT,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_READ_BIT);
    for (unsigned i=0;i<n;i++) if (list[i].back) vkCmdCopyBuffer(c,list[i].twin,list[i].buffer,1,&list[i].part);
    // The app's own barrier waits for the shader, not for this copy, and may name the buffer, not its twin.
    twin_barrier(c,VK_PIPELINE_STAGE_TRANSFER_BIT|VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_ACCESS_TRANSFER_WRITE_BIT|VK_ACCESS_SHADER_WRITE_BIT,TWIN_ANY,
        VK_ACCESS_MEMORY_READ_BIT|VK_ACCESS_MEMORY_WRITE_BIT|VK_ACCESS_HOST_READ_BIT);
}
static void twin_dispatch(VkCommandBuffer c,uint32_t x,uint32_t y,uint32_t z) {
    TwinCopy list[TWIN_SLOTS*TWIN_SETS];
    unsigned n=twins_in(c,list);
    vkCmdDispatch(c,x,y,z);
    twins_out(c,list,n);
}
static void twin_dispatch_base(VkCommandBuffer c,uint32_t bx,uint32_t by,uint32_t bz,uint32_t x,uint32_t y,uint32_t z) {
    TwinCopy list[TWIN_SLOTS*TWIN_SETS];
    unsigned n=twins_in(c,list);
    vkCmdDispatchBase(c,bx,by,bz,x,y,z);
    twins_out(c,list,n);
}
static void twin_dispatch_indirect(VkCommandBuffer c,VkBuffer b,VkDeviceSize o) {
    TwinCopy list[TWIN_SLOTS*TWIN_SETS];
    unsigned n=twins_in(c,list);
    vkCmdDispatchIndirect(c,b,o);
    twins_out(c,list,n);
}
