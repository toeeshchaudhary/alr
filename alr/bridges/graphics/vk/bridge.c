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
typedef unsigned long uintptr_t;
extern int socket(int,int,int),connect(int,const void*,unsigned),close(int);
extern long send(int,const void*,size_t,int),recv(int,void*,size_t,int),sendmsg(int,const void*,int);
extern int pthread_mutex_lock(void*),pthread_mutex_unlock(void*),pthread_mutex_trylock(void*);
extern void *calloc(size_t,size_t),*malloc(size_t),*memcpy(void*,const void*,size_t);
extern void free(void*),abort(void);
extern int strcmp(const char*,const char*);
extern size_t strlen(const char*);
extern int clock_gettime(int,void*);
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
#include <errno.h>
#include <pthread.h>
#endif
#include <vulkan/vulkan_core.h>

#ifndef ALR_VK_SOCKET
#define ALR_VK_SOCKET "/dev/socket/alr-vulkan"
#endif
// Largest packet. A big game's pipeline cache is one blob of hundreds of MiB. This only reserves
// address space; `trim` returns what an unusually large packet touched.
#define CAP (1u<<30)
#define KEEP (32u<<20)
#define LIMIT 262144
#define MAX_RANGES 65536
#define MAGIC 0x01cdc0de
_Static_assert(sizeof(void*)==8,"LP64 required");
// Compiling a pipeline can take the driver 100 ms or more, and apps do it on worker threads while
// another thread keeps drawing. Those calls therefore travel on their own connections ("lanes"),
// each served by its own host thread, so that they run in parallel and never hold up a frame.
// What a host thread needs to decode one packet is thread-local; the handle table is shared and
// guarded by `table`, which is released during driver calls that may block.
#ifdef GUEST
#define PER_LANE
#else
#define PER_LANE __thread
#endif
#define LANES 4
static PER_LANE struct Header {
    uint32_t command, length;
    int64_t result;
    uint64_t internal_submit,copy_back,map_offset;
} header;
// The high bit in the reply advertises support. Older helpers echo 0/1.
// Requests use copy_back=2 only after negotiation for ordered void releases.
#define CAP_RELEASE_BATCH (1ULL << 63)
#define NO_REPLY 2
// map_offset of a vkAllocateMemory request: one byte with a file follows, to be the memory. Its reply says
// SHARED_FILE again if it is; otherwise the memory is the driver's own.
#define SHARED_FILE 1
static PER_LANE int fd=-1;
static PER_LANE int batch_io;
// Calls that report nothing are sent without waiting for an answer. ALR_VK_COALESCE=0 on both ends: wait.
static int coalesce;
static int wants_coalescing(const char *v){ return !v || strcmp(v,"0"); }
static PER_LANE size_t used,depth,limit;
static PER_LANE uint8_t *arena;
typedef struct {uint64_t *p; size_t count; unsigned kind,dispatch;} Objects;
#ifdef GUEST
static Objects outputs[MAX_RANGES];
#else
// Behind a pointer: driver threads with small stacks have to fit the thread-local block too.
static Objects main_outputs[MAX_RANGES];
static __thread Objects *outputs=main_outputs;
static __thread int lane; // this thread serves a lane, not the main connection
static pthread_mutex_t table=PTHREAD_MUTEX_INITIALIZER;
#endif
static PER_LANE size_t nobj;
static void fail(void) {
#ifdef GUEST
    __android_log_print(6,"ALR-VK","bridge failure op=%u offset=%lu",header.command,used);
    abort();
#else
    fprintf(stderr,"alr-vk: invalid packet op=%u offset=%zu size=%u\n",header.command,used,header.length);
    exit(2);
#endif
}
#ifdef GUEST
extern int madvise(void*,size_t,int);
#else
#include <sys/mman.h>
#endif
static void trim(uint8_t *packet,size_t bytes) {
    if(bytes<=KEEP)return;
    uintptr_t from=((uintptr_t)packet+KEEP+4095)&~4095UL, to=((uintptr_t)packet+bytes)&~4095UL;
    if(to>from)madvise((void*)from,to-from,4); // MADV_DONTNEED: private memory, contents are done with
}
#ifdef GUEST
/* Opt-in reply spin: after writing a request the helper is usually fast
 * (a few microseconds). A few nonblocking recv attempts can pick the reply up
 * without blocking and waking the vCPU thread again. ALR_VK_SPIN=N sets the
 * number of attempts (0 = off, the default). */
static int spin_tries;
static int spin_parse(void) {
    extern char *getenv(const char*);
    const char *v = getenv("ALR_VK_SPIN");
    int n = 0;
    if (v) for (; *v; v++) {
        if (*v<'0' || *v>'9') return 0;
        n=n*10+(*v-'0');
        if (n>256) return 0;
    }
    return n;
}
#endif
#ifndef GUEST
// A file the guest sent along with its last bytes (SHARED_FILE), -1 for none.
static __thread int given_file=-1;
static long receive(int from,void *p,size_t n){
    char control[CMSG_SPACE(sizeof(int))];
    struct iovec v={p,n};
    struct msghdr m={.msg_iov=&v,.msg_iovlen=1,.msg_control=control,.msg_controllen=sizeof(control)};
    long r=recvmsg(from,&m,MSG_CMSG_CLOEXEC);
    struct cmsghdr *c=r>0?CMSG_FIRSTHDR(&m):NULL;
    if(c && c->cmsg_level==SOL_SOCKET && c->cmsg_type==SCM_RIGHTS){
        if(given_file>=0)close(given_file);
        memcpy(&given_file,CMSG_DATA(c),sizeof(int));
    }
    return r;
}
#endif
static void transfer_on(int fd,void *p,size_t n,int write_op) {
    while(n){
        long r=0;
#ifdef GUEST
        if(!write_op && spin_tries){
            for(int i=0;i<spin_tries;i++){
                r=recv(fd,p,n,0x40);
                if(r>0)break;
                if(r==0)fail();
            }
        }
        if(r<=0)
#endif
#ifdef GUEST
            r=write_op?send(fd,p,n,0x4000):recv(fd,p,n,0);
#else
            r=write_op?send(fd,p,n,0x4000):receive(fd,p,n);
#endif
        if(r<=0) {
#ifndef GUEST
            if(!r && p==&header) {
                if(lane) { close(fd); pthread_exit(NULL); }
                // The app is gone. Lanes may still be compiling, so leave without running the
                // driver's exit handlers under them.
                fflush(NULL);
                _exit(0);
            }
#endif
            fail();
        }
        p=(uint8_t*)p+r; n-=r;
    }
}
static void transfer(void *p,size_t n,int write_op) { transfer_on(fd,p,n,write_op); }
#ifndef GUEST
// Guest command batches are a byte stream. Read ahead on the host only:
// in the other direction vkMapMemory carries ancillary data after its reply.
// Match the guest queue size so one full queued drain is normally one recv.
#define BATCH_SIZE (256u*1024)
static uint8_t batch[BATCH_SIZE];
static size_t cursor,available;
static uint64_t reads,replies,received;
static void receive_request(void *dst,size_t len) {
    if(!batch_io) {
        ++reads;
        received+=len;
        transfer(dst,len,0);
        return;
    }
    while(len) {
        if(cursor==available) {
            // For a large remaining request, read straight into its final
            // destination instead of refilling and copying through the batch.
            // This still handles partial reads via transfer() and never reads
            // past len, so the next header remains ordered on the stream.
            if(len>=sizeof(batch)) {
                ++reads;
                received+=len;
                transfer(dst,len,0);
                return;
            }
            long r=receive(fd,batch,sizeof(batch));
            if(!r && dst==&header)exit(0);
            if(r<=0)fail();
            cursor=0;
            available=r;
            ++reads;
            received+=available;
        }
        size_t n=available-cursor;
        if(n>len)n=len;
        memcpy(dst,batch+cursor,n);
        cursor+=n;
        dst=(uint8_t*)dst+n;
        len-=n;
    }
}
static void reply(void) {
    ++replies;
    if(!batch_io || !header.copy_back) {
        transfer(&header,sizeof(header),1);
        if(header.copy_back)transfer(arena,limit,1);
        return;
    }
    // One wakeup for both header and output data. Handle partial writes.
    struct iovec vec[2]={{&header,sizeof(header)},{arena,limit}};
    struct msghdr msg={.msg_iov=vec,.msg_iovlen=2};
    long sent=sendmsg(fd,&msg,MSG_NOSIGNAL);
    if(sent<=0)fail();
    size_t n=(size_t)sent;
    if(n<sizeof(header)) {
        transfer((uint8_t*)&header+n,sizeof(header)-n,1);
        n=sizeof(header);
    }
    n-=sizeof(header);
    if(n<limit)transfer(arena+n,limit-n,1);
}
#endif
static void *take(size_t count,size_t size){
    used=(used+7)&~7UL;
    if(used>limit || !size || count>(limit-used)/size)fail();
    void *p=arena+used; used+=count*size;
    return p;
}
#ifdef GUEST
// The loader overwrites magic with its own data for the handle's instance or device (owner). That data
// is freed with the owner, and the host can hand out the same token again afterwards.
typedef struct {uint64_t magic,token,owner;} Box;
static Box boxes[LIMIT];
static struct {void *to,*from;size_t count,size,skip;} copies[MAX_RANGES];
static unsigned ncopy;
static unsigned long mutex[5];
static _Atomic int guest_profile;
static uint64_t guest_now(void){
    struct { long tv_sec,tv_nsec; } t;
    if(clock_gettime(1,&t))return 0;
    return (uint64_t)t.tv_sec*1000000000UL+(uint64_t)t.tv_nsec;
}
static void guest_profile_init(void);
static void guest_lock_wait(unsigned op,uint64_t start);
static void guest_note_reply(unsigned op,uint64_t start);
#define GUEST_OP_MAX 512
static uint64_t guest_marshal_ns[GUEST_OP_MAX],guest_call_start;
#include "packets.h"
static struct {unsigned long mutex[5];int fd;} lanes[LANES+1]; // the last one is for waits; fd 0: not connected yet
static int lane_count;
static unsigned lane_next;
static void *begin(unsigned op,size_t size){
    uint64_t lock_start=guest_profile?guest_now():0;
    pthread_mutex_lock(mutex);
    if(guest_profile && lock_start)guest_lock_wait(op,lock_start);
    guest_call_start=guest_profile?guest_now():0;
    if(fd<0){
        struct {uint16_t family;char path[108];} addr={1,ALR_VK_SOCKET};
        fd=socket(1,1|0x80000,0);
        if(fd<0||connect(fd,&addr,sizeof(addr)))fail();
        // Reserve an aligned prefix for the reply header. Receive output calls
        // in one operation without consuming the fd tag following vkMapMemory.
        extern char *getenv(const char*);
        coalesce=wants_coalescing(getenv("ALR_VK_COALESCE"));
        batch_io=coalesce || getenv("ALR_VK_BATCH_IO") || getenv("ALR_VK_BATCH_RELEASES");
        guest_profile=getenv("ALR_VK_GUEST_PROFILE")!=0;
        spin_tries=spin_parse();
        if(guest_profile)guest_profile_init();
        const char *l=getenv("ALR_VK_LANES");
        lane_count=l && *l>='0' && *l<='0'+LANES ? *l-'0' : LANES;
        const char *pack=getenv("ALR_VK_DIRECT_PACK");
        direct_pack=pack && !strcmp(pack,"1");
        pending=malloc(QUEUE_BYTES+sizeof(header)+CAP);
        if(!pending) fail();
    }
    arena=packet_arena();
    header=(struct Header){.command=op};
    ncopy=nobj=used=depth=0;limit=CAP;
    return take(1,size);
}
static unsigned fresh_dispatch;
static uint64_t box_owner; // token of the instance or device whose existing child is being queried
static void forget_boxes(uint64_t owner){
    for(size_t i=0;owner && i<LIMIT;i++)if(boxes[i].owner==owner)boxes[i]=(Box){0};
}
static int64_t finish(void){
    fresh_dispatch=0;box_owner=0;
    int64_t result=header.result;
    trim(arena,used);
    pthread_mutex_unlock(mutex);
    return result;
}
static void transact(void);
// Send the packet in the arena on a lane and wait for its answer without holding the bridge mutex.
// Everything it refers to was created by calls that have already returned, so it needs no ordering
// with the main connection. Called with the mutex held, in place of transact() and finish().
static int64_t lane_call(int waits){
    struct {void *to;size_t from,size,count,skip;} out[8];
    size_t n=ncopy,bytes=sizeof(header)+used;
    int direct=lane_count>0 && n<=sizeof(out)/sizeof(out[0]);
    for(size_t i=0;i<nobj;i++)if(outputs[i].dispatch)direct=0;
    uint8_t *packet=direct?malloc(bytes):0;
    if(!packet){ transact(); return finish(); }
    header.length=used;
    header.copy_back=n!=0;
    memcpy(packet,&header,sizeof(header));
    memcpy(packet+sizeof(header),arena,used);
    for(size_t i=0;i<n;i++){
        out[i].to=copies[i].to; out[i].from=(size_t)((uint8_t*)copies[i].from-arena);
        out[i].size=copies[i].size; out[i].count=copies[i].count; out[i].skip=copies[i].skip;
    }
    finish();
    int count=lane_count,k;
    if(waits)pthread_mutex_lock(lanes[k=LANES].mutex);
    else for(k=0;k<count;k++)if(!pthread_mutex_trylock(lanes[k].mutex))break;
    if(!waits && k>=count){ // all busy: queue up behind one of them
        k=(int)(__atomic_fetch_add(&lane_next,1,__ATOMIC_RELAXED)%LANES);
        pthread_mutex_lock(lanes[k].mutex);
    }
    if(!lanes[k].fd){
        struct {uint16_t family;char path[108];} addr={1,ALR_VK_SOCKET};
        int s=socket(1,1|0x80000,0);
        if(s>=0 && connect(s,&addr,sizeof(addr))){ close(s); s=-1; }
        lanes[k].fd=s>0?s:-1;
    }
    int s=lanes[k].fd;
    if(s<0){ // a helper without lanes: use the main connection after all
        pthread_mutex_unlock(lanes[k].mutex);
        pthread_mutex_lock(mutex);
        lane_count=0;
        drain();
        s=fd;
        k=-1;
    }
    struct Header sent=*(struct Header*)packet,answer;
    transfer_on(s,packet,bytes,1);
    transfer_on(s,&answer,sizeof(answer),0);
    if(answer.command!=sent.command || answer.length!=sent.length || answer.copy_back!=sent.copy_back)fail();
    if(n)transfer_on(s,packet+sizeof(header),sent.length,0);
    pthread_mutex_unlock(k<0?mutex:lanes[k].mutex);
    for(size_t i=0;answer.result>=0 && i<n;i++)for(size_t j=0;j<out[i].count;j++){
        size_t at=j*out[i].size+out[i].skip;
        memcpy((uint8_t*)out[i].to+at,packet+sizeof(header)+out[i].from+at,out[i].size-out[i].skip);
    }
    free(packet);
    return answer.result;
}
static int64_t compile_call(void){ return lane_call(0); }
// For a fence whose submission has been answered already: other threads go on drawing meanwhile.
static int64_t wait_call(void){ return lane_call(1); }
static void record(void){
    if(ncopy || nobj)fail();
    if(guest_profile && guest_call_start){
        uint64_t now=guest_now();
        if(now>=guest_call_start && header.command<GUEST_OP_MAX)guest_marshal_ns[header.command]+=now-guest_call_start;
    }
    enqueue_packet();
}
static int batch_releases;
static int shared_file=-1; // to go with the next request
static void send_file(int file){
    char tag='F';
    struct { void *base; size_t len; } vec={&tag,1};
    struct { size_t len; int level,type,file,pad; } control={20,1,1,file,0};
    struct { void *name; unsigned name_len,pad; void *iov; size_t iov_len; void *control; size_t control_len; int flags; }
        msg={0,0,0,&vec,1,&control,sizeof(control),0};
    if(sendmsg(fd,&msg,0x4000)!=1)fail();
}
static void transact(void){
    uint64_t rpc_start=guest_profile?guest_now():0;
    if(guest_profile && rpc_start && guest_call_start && header.command<GUEST_OP_MAX)
        guest_marshal_ns[header.command]+=rpc_start-guest_call_start;
    // Piggyback the synchronous request on any queued command records.
    // Status-only operations never need the argument arena returned.
    header.copy_back=ncopy!=0;
    enqueue_packet();
    drain();
    if(shared_file>=0){ send_file(shared_file); shared_file=-1; }
    if(batch_io && ncopy) {
        uint8_t *response=arena-sizeof(header);
        transfer(response,sizeof(header)+used,0);
        memcpy(&header,response,sizeof(header));
    } else transfer(&header,sizeof(header),0);
    if(header.length!=used || header.copy_back!=(ncopy!=0))fail();
    if(!batch_io && ncopy)transfer(arena,used,0);
    batch_releases=(header.internal_submit & CAP_RELEASE_BATCH)!=0;
    if(guest_profile)guest_note_reply(header.command,rpc_start);
    if(header.result<0)return;
    for(size_t i=0;i<nobj;i++){
        Objects o=outputs[i];
        if(!o.dispatch)continue;
        for(size_t k=0;k<o.count;k++){
            uint64_t id=o.p[k];
            if(!id)continue;
            if(id>=LIMIT)fail();
            if(fresh_dispatch || !boxes[id].token || boxes[id].owner!=box_owner) boxes[id]=(Box){MAGIC,id,box_owner};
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
static void release_packet(void) {
    if(!batch_releases) { transact(); return; }
    header.copy_back=NO_REPLY;
    record();
}
// The driver takes work while the app goes on. Sent at once, so that the GPU can start; a lost device shows in
// the next call that answers. The HAL's own submissions wait: a wait on another connection may follow them.
static void submit_packet(void) {
    release_packet();
    if(header.copy_back==NO_REPLY) { drain(); header.result=0; }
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
static unsigned last,free_head;
static __thread unsigned pool_id,retire_count,retire_kind;
static unsigned retiring[MAX_RANGES]; // main connection only: nothing sent on a lane frees handles
static __thread const char *current;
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
        if(kind==retire_kind){
            if(retire_count>=MAX_RANGES)fail();
            retiring[retire_count++]=p[i];
        }
        p[i]=tokens[p[i]].value;
#endif
    }
}
#include "mapped.h"
#ifndef GUEST
static uint64_t current_buffer,current_image;
#include "astc_emul.h"
#include "compute.h"
#endif
#ifndef GUEST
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
#define NOPS (sizeof(opcode_names)/sizeof(opcode_names[0]))
#else
#define NOPS (sizeof(entries)/sizeof(entries[0]))
#endif
#ifdef GUEST
// Optional, aggregated guest timings. Reply counts cover synchronous
// operations only; lock wait is the time blocked acquiring the guest mutex.
#define GUEST_REPORT_NS 2000000000UL
static uint64_t guest_report_start;
static uint64_t guest_rpc_ns[NOPS],guest_lock_ns[NOPS],guest_replies[NOPS];
static void guest_report(uint64_t now){
    uint64_t wait=0,lock=0,replies=0,marshal=0;
    for(size_t i=1;i<NOPS;i++){
        wait+=guest_rpc_ns[i];
        lock+=guest_lock_ns[i];
        marshal+=guest_marshal_ns[i];
        replies+=guest_replies[i];
    }
    __android_log_print(4,"ALR-VK",
        "guest %.1f ms, %lu sync replies, %.2f ms rpc wait, %.2f ms lock wait, %.2f ms marshal",
        (double)(now-guest_report_start)/1e6,(unsigned long)replies,
        (double)wait/1e6,(double)lock/1e6,(double)marshal/1e6);
    for(unsigned k=0;k<8;k++){
        size_t top=0;
        uint64_t best=0;
        for(size_t i=1;i<NOPS;i++){
            uint64_t cost=guest_rpc_ns[i]+guest_lock_ns[i]+guest_marshal_ns[i];
            if(cost>best){best=cost;top=i;}
        }
        if(!top)break;
        __android_log_print(4,"ALR-VK",
            "  %s replies=%lu rpc=%.2fms lock=%.2fms marshal=%.2fms",opcode_names[top],
            (unsigned long)guest_replies[top],
            (double)guest_rpc_ns[top]/1e6,(double)guest_lock_ns[top]/1e6,
            (double)guest_marshal_ns[top]/1e6);
        guest_rpc_ns[top]=guest_lock_ns[top]=guest_marshal_ns[top]=guest_replies[top]=0;
    }
    for(size_t i=1;i<NOPS;i++)
        guest_rpc_ns[i]=guest_lock_ns[i]=guest_marshal_ns[i]=guest_replies[i]=0;
    guest_report_start=now;
}
static void guest_profile_init(void){guest_report_start=guest_now();}
static void guest_lock_wait(unsigned op,uint64_t start){
    if(op>=NOPS)return;
    uint64_t end=guest_now();
    if(end>=start)guest_lock_ns[op]+=end-start;
}
static void guest_note_reply(unsigned op,uint64_t start){
    if(op>=NOPS)return;
    uint64_t end=guest_now();
    if(start && end>=start)guest_rpc_ns[op]+=end-start;
    ++guest_replies[op];
    if(end>=guest_report_start && end-guest_report_start>=GUEST_REPORT_NS)
        guest_report(end);
}
int vk_icdNegotiateLoaderICDInterfaceVersion(unsigned *v){*v=5;return 0;}
void *vk_icdGetInstanceProcAddr(void *instance,const char *name);
// Descriptor update templates never reach the host: a template is a list of where the application keeps
// its descriptors, so an update through one becomes the ordinary writes it stands for.
typedef struct { uint32_t count; VkDescriptorUpdateTemplateEntry entries[]; } Template;
static VkResult create_template(VkDevice device,const VkDescriptorUpdateTemplateCreateInfo *ci,
        const VkAllocationCallbacks *allocator,VkDescriptorUpdateTemplate *out){
    (void)device; (void)allocator;
    if(ci->templateType!=VK_DESCRIPTOR_UPDATE_TEMPLATE_TYPE_DESCRIPTOR_SET)return VK_ERROR_FEATURE_NOT_PRESENT;
    size_t size=ci->descriptorUpdateEntryCount*sizeof(ci->pDescriptorUpdateEntries[0]);
    Template *t=malloc(sizeof(Template)+size);
    if(!t)return VK_ERROR_OUT_OF_HOST_MEMORY;
    t->count=ci->descriptorUpdateEntryCount;
    memcpy(t->entries,ci->pDescriptorUpdateEntries,size);
    *out=(VkDescriptorUpdateTemplate)(uintptr_t)t;
    return VK_SUCCESS;
}
static void destroy_template(VkDevice device,VkDescriptorUpdateTemplate t,const VkAllocationCallbacks *allocator){
    (void)device; (void)allocator;
    free((void*)(uintptr_t)t);
}
static void update_with_template(VkDevice device,VkDescriptorSet set,VkDescriptorUpdateTemplate handle,const void *data){
    const Template *t=(void*)(uintptr_t)handle;
    size_t bytes=t->count*(sizeof(VkWriteDescriptorSet)+sizeof(VkWriteDescriptorSetInlineUniformBlock));
    for(uint32_t i=0;i<t->count;i++)
        if(t->entries[i].descriptorType!=VK_DESCRIPTOR_TYPE_INLINE_UNIFORM_BLOCK)
            bytes+=t->entries[i].descriptorCount*sizeof(VkDescriptorImageInfo); // the largest of the three
    char small[2048],*room=bytes<=sizeof(small)?small:malloc(bytes);
    if(!room)fail();
    VkWriteDescriptorSet *writes=(void*)room;
    VkWriteDescriptorSetInlineUniformBlock *blocks=(void*)(writes+t->count);
    char *next=(void*)(blocks+t->count);
    uint32_t n=0;
    for(uint32_t i=0;i<t->count;i++){
        const VkDescriptorUpdateTemplateEntry *e=&t->entries[i];
        const char *from=(const char*)data+e->offset;
        if(!e->descriptorCount)continue;
        VkWriteDescriptorSet *w=&writes[n];
        *w=(VkWriteDescriptorSet){.sType=VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,.dstSet=set,.dstBinding=e->dstBinding,
            .dstArrayElement=e->dstArrayElement,.descriptorCount=e->descriptorCount,.descriptorType=e->descriptorType};
        size_t size=sizeof(VkDescriptorImageInfo);
        switch(e->descriptorType){
        case VK_DESCRIPTOR_TYPE_INLINE_UNIFORM_BLOCK: // the count is in bytes, in one piece
            blocks[n]=(VkWriteDescriptorSetInlineUniformBlock){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET_INLINE_UNIFORM_BLOCK,0,e->descriptorCount,from};
            w->pNext=&blocks[n++];
            continue;
        case VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER: case VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER:
            size=sizeof(VkBufferView); w->pTexelBufferView=(void*)next; break;
        case VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER: case VK_DESCRIPTOR_TYPE_STORAGE_BUFFER:
        case VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC: case VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC:
            size=sizeof(VkDescriptorBufferInfo); w->pBufferInfo=(void*)next; break;
        default: w->pImageInfo=(void*)next;
        }
        for(uint32_t k=0;k<e->descriptorCount;k++,next+=size)memcpy(next,from+k*e->stride,size);
        n++;
    }
    if(n)((PFN_vkUpdateDescriptorSets)vk_icdGetInstanceProcAddr(0,"vkUpdateDescriptorSets"))(device,n,writes,0,0);
    if(room!=small)free(room);
}
void *vk_icdGetInstanceProcAddr(void *instance,const char *name){
    if(!strcmp(name,"vkGetDeviceProcAddr")||!strcmp(name,"vkGetInstanceProcAddr"))
        return vk_icdGetInstanceProcAddr;
    for(unsigned i=0;i<sizeof(entries)/sizeof(entries[0]);i++)
        if(!strcmp(name,entries[i].name))return entries[i].fn;
    static const struct {const char *name;void *fn;} local[]={
        {"vkCreateDescriptorUpdateTemplate",create_template},{"vkDestroyDescriptorUpdateTemplate",destroy_template},
        {"vkUpdateDescriptorSetWithTemplate",update_with_template},
        {"vkCreateDescriptorUpdateTemplateKHR",create_template},{"vkDestroyDescriptorUpdateTemplateKHR",destroy_template},
        {"vkUpdateDescriptorSetWithTemplateKHR",update_with_template}};
    for(unsigned i=0;i<sizeof(local)/sizeof(local[0]);i++)
        if(!strcmp(name,local[i].name))return local[i].fn;
    return 0;
}
#else
// Optional, aggregated host timings. The gap between requests includes
// guest computation and transport time, not just idle CPU time.
static uint64_t costs[NOPS], calls[NOPS], blocking[NOPS];
// Separate host wall and thread CPU time. A blocking driver call can also
// spend time off CPU for reasons unrelated to GPU execution.
static struct { uint64_t count, wall, cpu, peak; } waits[2];
static uint64_t thread_ns(void) {
    struct timespec t;
    if(clock_gettime(CLOCK_THREAD_CPUTIME_ID,&t))return 0;
    return (uint64_t)t.tv_sec*1000000000+t.tv_nsec;
}
static uint64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC,&t);
    return (uint64_t)t.tv_sec*1000000000+t.tv_nsec;
}
static void report(uint64_t elapsed) {
    uint64_t total=0,count=0;
    for(size_t i=1;i<NOPS;i++) { total+=costs[i]; count+=calls[i]; }
    fprintf(stderr,"alr-vk: %.1f ms, %lu calls, %.1f ms in handlers, %u token slots",elapsed/1e6,count,total/1e6,last);
    for(unsigned k=0;k<6;k++) {
        size_t top=0;
        for(size_t i=1;i<NOPS;i++) if(costs[i]>costs[top])top=i;
        if(!top)break;
        fprintf(stderr," %s=%lu/%.2fms",entries[top].name,calls[top],costs[top]/1e6);
        costs[top]=0;
    }
    fprintf(stderr," reads=%lu replies=%lu bytes=%lu\n",reads,replies,received);
    // Which calls make the guest wait for an answer? (top 10 by blocking-reply count)
    fprintf(stderr,"alr-vk-blocking:");
    for(unsigned k=0;k<10;k++) {
        size_t top=0;
        for(size_t i=1;i<NOPS;i++) if(blocking[i]>blocking[top])top=i;
        if(!top||!blocking[top])break;
        fprintf(stderr," %s=%lu",entries[top].name,blocking[top]);
        blocking[top]=0;
    }
    fprintf(stderr,"\n");
    for(int i=0;i<2;i++)if(waits[i].count)
        fprintf(stderr,"alr-fence: end_ns=%lu source=%s count=%lu wall_ms=%.3f cpu_ms=%.3f peak_ms=%.3f\n",
            now_ns(),i?"present":"other",waits[i].count,waits[i].wall/1e6,
            waits[i].cpu/1e6,waits[i].peak/1e6);
    memset(waits,0,sizeof(waits));
    reads=replies=received=0;
    memset(costs,0,sizeof(costs));
    memset(calls,0,sizeof(calls));
    memset(blocking,0,sizeof(blocking));
}
#include "dump.h"
static void *serve_lane(void *arg){
    lane=1;
    fd=(int)(long)arg;
    arena=malloc(CAP);
    outputs=malloc(sizeof(main_outputs));
    if(!arena || !outputs)fail();
    for(;;){
        receive_request(&header,sizeof(header));
        if(!header.command||header.command>=NOPS||header.length>CAP)fail();
        current=entries[header.command].name;
        if(strcmp(current,"vkCreateGraphicsPipelines") && strcmp(current,"vkCreateComputePipelines") && strcmp(current,"vkWaitForFences")){
            fprintf(stderr,"alr-vk: %s on a compile connection, closing it\n",current);
            close(fd); free(arena); free(outputs);
            return NULL;
        }
        nobj=depth=used=0;limit=header.length;header.result=0;
        receive_request(arena,limit);
        pthread_mutex_lock(&table);
        entries[header.command].run();
        pthread_mutex_unlock(&table);
        if(header.result<0)fprintf(stderr,"alr-vk: %s returned %ld\n",current,header.result);
        reply();
        trim(arena,limit);
    }
}
/* One helper process per app process, each with the Vulkan of that process alone: an app may draw from
 * several (WebView's, microG's DroidGuard). The parent never touches Vulkan; it hands each connection to
 * the helper of the process that made it. The first is that helper's main connection, the others lanes. */
static int pass_fd(int to,int passed){
    char byte=0,control[CMSG_SPACE(sizeof(int))]={0};
    struct iovec v={&byte,1};
    struct msghdr m={.msg_iov=&v,.msg_iovlen=1,.msg_control=control,.msg_controllen=sizeof(control)};
    struct cmsghdr *c=CMSG_FIRSTHDR(&m);
    c->cmsg_level=SOL_SOCKET;c->cmsg_type=SCM_RIGHTS;c->cmsg_len=CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(c),&passed,sizeof(int));
    return sendmsg(to,&m,MSG_NOSIGNAL)==1?0:-1;
}
static int take_fd(int from){
    char byte,control[CMSG_SPACE(sizeof(int))];
    struct iovec v={&byte,1};
    struct msghdr m={.msg_iov=&v,.msg_iovlen=1,.msg_control=control,.msg_controllen=sizeof(control)};
    ssize_t n;
    while((n=recvmsg(from,&m,MSG_CMSG_CLOEXEC))<0 && errno==EINTR);
    struct cmsghdr *c=n==1?CMSG_FIRSTHDR(&m):NULL;
    int got=-1;
    if(c && c->cmsg_type==SCM_RIGHTS)memcpy(&got,CMSG_DATA(c),sizeof(int));
    return got;
}
static void *accept_lanes(void *arg){
    int s;
    while((s=take_fd((int)(long)arg))>=0){
        pthread_t t;
        if(pthread_create(&t,NULL,serve_lane,(void*)(long)s))close(s);
        else pthread_detach(t);
    }
    return NULL;
}
/* Returns only in a new helper, with its main connection in `fd`: the socket its lanes arrive on. */
static int broker(int server){
    enum { CLIENTS=64 };
    static struct {pid_t pid;int control;} clients[CLIENTS];
    int count=0;
    signal(SIGCHLD,SIG_IGN);
    for(;;){
        int s=accept4(server,NULL,NULL,SOCK_CLOEXEC),known=-1,pair[2];
        if(s<0){ usleep(10000); continue; }
        struct ucred who={0};
        socklen_t size=sizeof(who);
        getsockopt(s,SOL_SOCKET,SO_PEERCRED,&who,&size);
        for(int i=0;i<count;i++)if(clients[i].pid==who.pid)known=i;
        if(known>=0 && !pass_fd(clients[known].control,s)){ close(s); continue; }
        if(known>=0){ // its helper is gone: the pid belongs to a new process
            close(clients[known].control);
            clients[known]=clients[--count];
        }
        for(int i=0;i<count;){ // forget processes that ended
            char byte;
            if(recv(clients[i].control,&byte,1,MSG_DONTWAIT|MSG_PEEK)==0){ close(clients[i].control); clients[i]=clients[--count]; }
            else i++;
        }
        pid_t parent=getpid(),child=-1;
        if(count<CLIENTS && !socketpair(AF_UNIX,SOCK_STREAM|SOCK_CLOEXEC,0,pair)){
            child=fork();
            if(!child){
                prctl(PR_SET_PDEATHSIG,SIGTERM);
                if(getppid()!=parent)_exit(0);
                signal(SIGCHLD,SIG_DFL);
                close(server);close(pair[0]);
                for(int i=0;i<count;i++)close(clients[i].control);
                fd=s;
                return pair[1];
            }
            close(pair[1]);
            if(child<0)close(pair[0]);
            else { clients[count].pid=who.pid; clients[count++].control=pair[0]; }
        }
        if(child<0)fprintf(stderr,"alr-vk: no helper for another process\n");
        close(s);
    }
}
int main(int argc,char **argv){
    if(argc!=2)return 2;
    prctl(PR_SET_PDEATHSIG,SIGTERM);
    tracing=getenv("ALR_VK_TRACE")!=NULL;
    dump_init();
    struct sockaddr_un addr={.sun_family=AF_UNIX};
    if(strlen(argv[1])>=sizeof(addr.sun_path))return 2;
    strcpy(addr.sun_path,argv[1]);
    umask(0077);
    int server=socket(AF_UNIX,SOCK_STREAM|SOCK_CLOEXEC,0);
    if(bind(server,(void*)&addr,sizeof(addr))||listen(server,8)){perror("alr-vk");return 1;}
    int more=broker(server);
    pthread_t acceptor;
    if(pthread_create(&acceptor,NULL,accept_lanes,(void*)(long)more))close(more);
    arena=malloc(CAP);
    if(!arena)fail();
    int submits=0;
    int profile=getenv("ALR_VK_PROFILE")!=NULL;
    const char *slow_ms=getenv("ALR_VK_SLOW"); // report calls that take this many milliseconds
    uint64_t slow=slow_ms?strtoull(slow_ms,NULL,10)*1000000:0;
    coalesce=wants_coalescing(getenv("ALR_VK_COALESCE"));
    int batch_releases=coalesce || getenv("ALR_VK_BATCH_RELEASES")!=NULL;
    batch_io=batch_releases || getenv("ALR_VK_BATCH_IO");
    uint64_t start=profile?now_ns():0;
    for(;;){
        receive_request(&header,sizeof(header));
        if(!header.command||header.command>=sizeof(entries)/sizeof(entries[0])||header.length>CAP)fail();
        retire_count=retire_kind=pool_id=0;
        nobj=depth=used=0;limit=header.length;header.result=0;
        receive_request(arena,limit);
        current=entries[header.command].name;
        int with_file=header.map_offset==SHARED_FILE;
        if(with_file){
            char tag;
            receive_request(&tag,1);
            header.map_offset=0;
            if(tag!='F' || given_file<0)fail();
        }
        if(tracing)fprintf(stderr,"alr-vk: %s (%zu)\n",current,limit);
        int waiting=profile && !strcmp(current,"vkWaitForFences");
        uint64_t cpu=waiting?thread_ns():0;
        uint64_t before=profile?now_ns():0;
        uint64_t began=slow?now_ns():0;
        pthread_mutex_lock(&table);
        entries[header.command].run();
        pthread_mutex_unlock(&table);
        // Only now: reading ahead can bring the file in while calls queued before this one still run.
        if(with_file && given_file>=0){ close(given_file); given_file=-1; }
        if(slow && now_ns()-began>=slow)fprintf(stderr,"alr-vk: %s took %lu ms\n",current,(now_ns()-began)/1000000);
        if(dump_out)dump(current);
        if(profile) {
            calls[header.command]++;
            uint64_t elapsed=now_ns()-before;
            costs[header.command]+=elapsed;
            if(waiting){
                unsigned i=header.internal_submit==2;
                uint64_t end_cpu=thread_ns();
                waits[i].count++;
                waits[i].wall+=elapsed;
                if(cpu && end_cpu>=cpu)waits[i].cpu+=end_cpu-cpu;
                if(elapsed>waits[i].peak)waits[i].peak=elapsed;
            }
            if(header.internal_submit==1 && now_ns()-start >= 2000000000UL) {
                uint64_t end=now_ns();
                report(end-start);
                start=end;
            }
        }
        if(!strncmp(current,"vkCmd",5))continue;
        if(header.copy_back==NO_REPLY) {
            if(header.result<0)fprintf(stderr,"alr-vk: %s returned %ld, unseen by the app\n",current,header.result);
            if(!batch_releases || map_fd>=0 || nobj)fail();
            continue;
        }
        if(batch_releases)header.internal_submit|=CAP_RELEASE_BATCH;
        if(header.result<0)fprintf(stderr,"alr-vk: %s returned %ld\n",current,header.result);
        // Once only: stderr may be a file, and a write to one can wait for the disk for seconds.
        if(!submits&&!strcmp(current,"vkQueueSubmit")&&!header.result){
            submits=1;
            fprintf(stderr,"alr-vk: first queue submission\n");
        }
        blocking[header.command]++;
        reply();
        if(map_fd>=0)send_map_fd();
        trim(arena,limit);
    }
}
#endif
