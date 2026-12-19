#define _GNU_SOURCE
// ALR experimental Vulkan bridge. LP64 little-endian on both ends.
// Trusted applications only: the packet validator is not a Vulkan sandbox.
#ifdef GUEST
#define VK_NO_STDINT_H
#define VK_NO_STDDEF_H
typedef unsigned long size_t, uint64_t;
typedef signed long int64_t;
typedef unsigned int uint32_t;
typedef int int32_t;
typedef unsigned short uint16_t;
typedef short int16_t;
typedef signed char int8_t;
typedef unsigned char uint8_t;
extern int socket(int,int,int),connect(int,const void*,unsigned),close(int);
extern long send(int,const void*,size_t,int),recv(int,void*,size_t,int);
extern int pthread_mutex_lock(void*),pthread_mutex_unlock(void*);
extern void *calloc(size_t,size_t),*malloc(size_t),*memcpy(void*,const void*,size_t);
extern void free(void*),abort(void);
extern int strcmp(const char*,const char*);
extern size_t strlen(const char*);
extern int __android_log_print(int,const char*,const char*,...);

#else
#include <stdio.h>
#include <time.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <sys/prctl.h>
#include <signal.h>
#endif
#include <vulkan/vulkan_core.h>

#ifndef ALR_VK_SOCKET
#define ALR_VK_SOCKET "/dev/socket/alr-vulkan"
#endif
#define CAP (32u<<20)
#define LIMIT 262144
#define MAX_RANGES 65536
#define MAGIC 0x01cdc0de
_Static_assert(sizeof(void*)==8,"LP64 required");
static struct Header {
    uint32_t command, length;
    int64_t result;
    uint64_t internal_submit,copy_back,map_offset;
} header;
static int fd=-1;
static size_t used,depth,limit;
static uint8_t *arena;
typedef struct {uint64_t *p; size_t count; unsigned kind,dispatch;} Objects;
static Objects outputs[MAX_RANGES];
static size_t nobj;
static void fail(void) {
#ifdef GUEST
    __android_log_print(6,"ALR-VK","bridge failure op=%u offset=%lu",header.command,used);
    abort();
#else
    fprintf(stderr,"alr-vk: invalid packet op=%u offset=%zu size=%u\n",header.command,used,header.length);
    exit(2);
#endif
}
static void transfer(void *p,size_t n,int write_op) {
    while(n){
        long r=write_op?send(fd,p,n,0x4000):recv(fd,p,n,0);
        if(r<=0) {
#ifndef GUEST
            if(!r && p==&header) exit(0);
#endif
            fail();
        }
        p=(uint8_t*)p+r; n-=r;
    }
}
static void *take(size_t count,size_t size){
    used=(used+7)&~7UL;
    if(used>limit || !size || count>(limit-used)/size)fail();
    void *p=arena+used; used+=count*size;
    return p;
}
#ifdef GUEST
typedef struct {uint64_t magic,token;} Box;
static Box boxes[LIMIT];
static struct {void *to,*from;size_t count,size,skip;} copies[MAX_RANGES];
static unsigned ncopy;
static unsigned long mutex[5];
static void *begin(unsigned op,size_t size){
    pthread_mutex_lock(mutex);
    if(fd<0){
        struct {uint16_t family;char path[108];} addr={1,ALR_VK_SOCKET};
        fd=socket(1,1|0x80000,0);
        if(fd<0||connect(fd,&addr,sizeof(addr)))fail();
        arena=malloc(CAP);
        if(!arena) fail();
    }
    header=(struct Header){.command=op};
    ncopy=nobj=used=depth=0;limit=CAP;
    return take(1,size);
}
static unsigned fresh_dispatch;
static int64_t finish(void){
    fresh_dispatch=0;
    int64_t result=header.result;
    pthread_mutex_unlock(mutex);
    return result;
}
// vkCmd* records commands without outputs. Preserve order across guest
// threads under the same lock and drain before every synchronous operation.
static uint8_t pending[256*1024];
static size_t pending_size;
static void drain(void){
    if(pending_size)transfer(pending,pending_size,1);
    pending_size=0;
}
static void enqueue_packet(void){
    header.length=used;
    size_t bytes=sizeof(header)+used;
    if(bytes+pending_size>sizeof(pending))drain();
    if(bytes>sizeof(pending)){
        transfer(&header,sizeof(header),1);
        transfer(arena,used,1);
    } else {
        memcpy(pending+pending_size,&header,sizeof(header));
        memcpy(pending+pending_size+sizeof(header),arena,used);
        pending_size+=bytes;
    }
}
static void record(void){
    if(ncopy || nobj)fail();
    enqueue_packet();
}
static void transact(void){
    // Piggyback the synchronous request on any queued command records.
    // Status-only operations never need the argument arena returned.
    header.copy_back=ncopy!=0;
    enqueue_packet();
    drain();
    transfer(&header,sizeof(header),0);
    if(header.length!=used || header.copy_back!=(ncopy!=0))fail();
    if(ncopy)transfer(arena,used,0);
    if(header.result<0)return;
    for(size_t i=0;i<nobj;i++){
        Objects o=outputs[i];
        if(!o.dispatch)continue;
        for(size_t k=0;k<o.count;k++){
            uint64_t id=o.p[k];
            if(!id)continue;
            if(id>=LIMIT)fail();
            if(fresh_dispatch || !boxes[id].token) boxes[id]=(Box){MAGIC,id};
            o.p[k]=(uint64_t)&boxes[id];
        }
    }
    for(size_t i=0;i<ncopy;i++){
        __typeof__(copies[0]) c=copies[i];
        if(!c.skip)memcpy(c.to,c.from,c.size*c.count);
        else for(size_t j=0;j<c.count;j++){
            size_t offset=j*c.size+c.skip;
            memcpy((uint8_t*)c.to+offset,(uint8_t*)c.from+offset,c.size-c.skip);
        }
    }
}
static uint32_t next_type(void **p){return *(uint32_t*)*p;}
static void chain(void**,int);
static void drop_next(void **p,int out){ *p=(void*)((VkBaseInStructure*)*p)->pNext; chain(p,out); }
#else
// Pool-owned handles form intrusive lists. Vulkan implicitly frees descriptor
// sets on a pool reset and both types of children on pool destruction.
typedef struct Token {
    uint64_t value;
    unsigned kind,first,parent,next,prev;
} Token;
static Token tokens[LIMIT];
static unsigned last,free_head,pool_id;
static unsigned retiring[MAX_RANGES],retire_count,retire_kind;
static const char *current;
static int tracing;
static void checked(void){
    if(used!=limit)fail();
}
static void recycle(unsigned id){
    Token *t=tokens+id;
    if(!id || !t->kind)return;
    while(t->first)recycle(t->first);
    if(t->prev)tokens[t->prev].next=t->next;
    else if(t->parent)tokens[t->parent].first=t->next;
    if(t->next)tokens[t->next].prev=t->prev;
    *t=(Token){.next=free_head};
    free_head=id;
}
static unsigned allocate_token(void){
    if(free_head){
        unsigned id=free_head;
        free_head=tokens[id].next;
        return id;
    }
    if(last+1>=LIMIT){
        fprintf(stderr,"alr-vk: handle limit reached in %s\n",current);
        fail();
    }
    return ++last;
}
static void encode_outputs(void){
    if(header.result<0)return;
    for(unsigned k=0;k<retire_count;k++)recycle(retiring[k]);
    for(size_t i=0;i<nobj;i++){
        Objects o=outputs[i];
        for(size_t j=0;j<o.count;j++){
            uint64_t value=o.p[j];
            if(!value)continue;
            unsigned id=0;
            // Only repeated device/queue queries can return existing objects.
            if(o.dispatch && !pool_id && strncmp(current,"vkCreate",8)){
                for(unsigned n=1;n<=last;n++)
                    if(tokens[n].kind==o.kind && tokens[n].value==value){id=n;break;}
            }
            if(!id){
                id=allocate_token();
                tokens[id]=(Token){.value=value,.kind=o.kind,.parent=pool_id};
                if(pool_id){
                    unsigned first=tokens[pool_id].first;
                    tokens[id].next=first;
                    if(first)tokens[first].prev=id;
                    tokens[pool_id].first=id;
                }
            }
            o.p[j]=id;
        }
    }
}
static uint32_t next_type(void **p){
    size_t off=(used+7)&~7UL;
    if(off+4>limit)fail();
    return *(uint32_t*)(arena+off);
}
static void drop_next(void **p,int out){fail();}
#endif
static int block(void **p,size_t count,size_t size,int out,size_t skip){
    if(!*p||!count){*p=0;return 0;}
    void *v=take(count,size);
#ifdef GUEST
    if(out){
        if(ncopy>=MAX_RANGES || skip>size)fail();
        copies[ncopy++]=(__typeof__(copies[0])){*p,v,count,size,skip};
    }
    memcpy(v,*p,count*size);
#endif
    *p=v;
    return 1;
}
static void string(void **p){
    if(!*p)return;
#ifdef GUEST
    size_t n=strlen(*p)+1;
#else
    size_t start=(used+7)&~7UL;
    if(start>=limit)fail();
    size_t n=strnlen((char*)arena+start,limit-start)+1;
#endif
    block(p,n,1,0,0);
}
static void objects(uint64_t *p,size_t count,unsigned kind,unsigned dispatch,int out){
    if(out){
        if(nobj==MAX_RANGES)fail();
        outputs[nobj++]=(Objects){p,count,kind,dispatch};
        for(size_t i=0;i<count;i++)p[i]=0;
        return;
    }
    for(size_t i=0;i<count;i++)if(p[i]){
#ifdef GUEST
        if(dispatch)p[i]=((Box*)p[i])->token;
#else
        if(p[i]>last||tokens[p[i]].kind!=kind){
            fprintf(stderr,"alr-vk: %s invalid object %lu type %u\n",current,p[i],kind);fail();
        }
        p[i]=tokens[p[i]].value;
#endif
    }
}
#ifdef GUEST
typedef struct Mirror {
    uint64_t id,offset,size;
    uint8_t *data,*shadow;
    struct Mirror *next;
} Mirror;
static Mirror *maps,*sending;
static void move_memory(unsigned op,uint64_t id,size_t offset,void *p,size_t n){
    drain();
    struct Header h={.command=op,.length=n,.id=id,.offset=offset};
    transfer(&h,sizeof(h),1);
    transfer(p,n,op==WRITE_MAP);
}
static int upload(size_t off,const void *p,size_t n){
    move_memory(WRITE_MAP,sending->id,off,(void*)p,n);
    return 0;
}
static void flush(Mirror*m){
    sending=m;
    if(send_dirty(m->data,m->shadow,m->size,upload))fail();
}
static void flush_all(void){
    for(Mirror*m=maps;m;m=m->next)flush(m);
}
static void forget(uint64_t id){
    for(Mirror **link=&maps;*link;link=&(*link)->next){
        Mirror*m=*link;
        if(m->id!=id)continue;
        flush(m); *link=m->next;
        free(m->data);free(m->shadow);free(m);
        return;
    }
}
static void download(const VkMappedMemoryRange*r){
    for(Mirror*m=maps;m;m=m->next)if(m->id==(uint64_t)r->memory){
        size_t off=r->offset-m->offset;
        if(off>m->size)fail();
        size_t n=r->size==VK_WHOLE_SIZE?m->size-off:r->size;
        if(n>m->size-off)fail();
        while(n){
            size_t chunk=n>DIRTY_MAX_RUN?DIRTY_MAX_RUN:n;
            move_memory(READ_MAP,m->id,off,m->data+off,chunk);
            memcpy(m->shadow+off,m->data+off,chunk);
            n-=chunk;off+=chunk;
        }
        return;
    }
}
static void *mirror(uint64_t id,size_t offset,size_t size){
    if(!size||size>(1UL<<31))fail();
    Mirror*m=calloc(1,sizeof(*m));
    if(!m)fail();
    *m=(Mirror){id,offset,size,malloc(size),malloc(size),maps};
    if(!m->data||!m->shadow)fail();
    maps=m;
    VkMappedMemoryRange r={.memory=(VkDeviceMemory)id,.offset=offset,.size=size};
    download(&r);
    return m->data;
}
#else
typedef struct {uint8_t *ptr;uint64_t len;} Map;
static Map mapping[LIMIT];
static size_t sizes[LIMIT];
static void save_map(size_t id,size_t off,size_t size,void**ptr){
    if(off>sizes[id])fail();
    if(size==VK_WHOLE_SIZE)size=sizes[id]-off;
    if(size>sizes[id]-off)fail();
    mapping[id]=(Map){*ptr,size};
    *ptr=(void*)size;
}
static void gpu(VkPhysicalDeviceProperties *p){
    static int logged;
    if(!logged++)fprintf(stderr,"alr-vk: %s (Vulkan %u.%u)\n",p->deviceName,VK_VERSION_MAJOR(p->apiVersion),VK_VERSION_MINOR(p->apiVersion));
    if(p->apiVersion>VK_API_VERSION_1_3)p->apiVersion=VK_API_VERSION_1_3;
}
static void filter(uint32_t *count,VkExtensionProperties *ext){
    static const char *names[]={
        "VK_KHR_get_physical_device_properties2","VK_KHR_external_memory_capabilities",
        "VK_KHR_external_semaphore_capabilities","VK_KHR_external_fence_capabilities",
        "VK_KHR_maintenance1","VK_KHR_maintenance2","VK_KHR_maintenance3","VK_KHR_maintenance4",
        "VK_KHR_bind_memory2","VK_KHR_get_memory_requirements2","VK_KHR_dedicated_allocation",
        "VK_KHR_storage_buffer_storage_class","VK_KHR_shader_float16_int8","VK_EXT_descriptor_indexing",
        "VK_KHR_shader_draw_parameters","VK_KHR_image_format_list","VK_KHR_timeline_semaphore",
        "VK_KHR_sampler_ycbcr_conversion","VK_KHR_synchronization2","VK_KHR_dynamic_rendering",
        "VK_KHR_create_renderpass2","VK_KHR_multiview","VK_KHR_spirv_1_4","VK_KHR_shader_float_controls",
        "VK_KHR_depth_stencil_resolve","VK_EXT_memory_budget","VK_EXT_robustness2",
        "VK_EXT_sampler_filter_minmax","VK_EXT_subgroup_size_control","VK_KHR_copy_commands2",
        "VK_EXT_depth_clip_enable","VK_EXT_image_robustness","VK_KHR_draw_indirect_count",
        "VK_KHR_driver_properties","VK_KHR_16bit_storage","VK_KHR_8bit_storage",
    };
    unsigned n=0;
    for(unsigned i=0;i<*count;i++)for(unsigned j=0;j<sizeof(names)/sizeof(names[0]);j++)
        if(!strcmp(ext[i].extensionName,names[j])){ext[n++]=ext[i];break;}
    *count=n;
}
#endif
#include "generated.h"
#ifdef GUEST
int vk_icdNegotiateLoaderICDInterfaceVersion(unsigned *v){*v=5;return 0;}
void *vk_icdGetInstanceProcAddr(void *instance,const char *name){
    if(!strcmp(name,"vkGetDeviceProcAddr")||!strcmp(name,"vkGetInstanceProcAddr"))
        return vk_icdGetInstanceProcAddr;
    for(unsigned i=0;i<sizeof(entries)/sizeof(entries[0]);i++)
        if(!strcmp(name,entries[i].name))return entries[i].fn;
    return 0;
}
#else
int main(int argc,char **argv){
    if(argc!=2)return 2;
    prctl(PR_SET_PDEATHSIG,SIGTERM);
    tracing=getenv("ALR_VK_TRACE")!=NULL;
    struct sockaddr_un addr={.sun_family=AF_UNIX};
    if(strlen(argv[1])>=sizeof(addr.sun_path))return 2;
    strcpy(addr.sun_path,argv[1]);
    umask(0077);
    int server=socket(AF_UNIX,SOCK_STREAM|SOCK_CLOEXEC,0);
    if(bind(server,(void*)&addr,sizeof(addr))||listen(server,1)){perror("alr-vk");return 1;}
    fd=accept(server,NULL,NULL);
    if(fd<0)return 1;
    close(server);
    arena=malloc(CAP);
    if(!arena)fail();
    unsigned submits=0;
    for(;;){
        transfer(&header,sizeof(header),0);
        if(header.command==WRITE_MAP||header.command==READ_MAP){
            if(header.id>=LIMIT)fail();
            Map m=mapping[header.id];
            if(!m.ptr||header.offset>m.len||header.length>m.len-header.offset)fail();
            transfer(m.ptr+header.offset,header.length,header.command==READ_MAP);
            continue;
        }
        if(!header.command||header.command>=sizeof(entries)/sizeof(entries[0])||header.length>CAP)fail();
        nobj=depth=used=0;limit=header.length;header.result=0;
        transfer(arena,limit,0);
        current=entries[header.command].name;
        if(tracing)fprintf(stderr,"alr-vk: %s (%zu)\n",current,limit);
        entries[header.command].run();
        if(!strncmp(current,"vkCmd",5))continue;
        if(header.result<0)fprintf(stderr,"alr-vk: %s returned %ld\n",current,header.result);
        if(!strcmp(current,"vkQueueSubmit")&&!header.result&&++submits%100==1)
            fprintf(stderr,"alr-vk: %u queue submissions\n",submits);
        transfer(&header,sizeof(header),1);
        transfer(arena,limit,1);
    }
}
#endif
