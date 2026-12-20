// Each successful vkMapMemory returns one sealed-size memfd via SCM_RIGHTS.
// The guest maps only this allocation. The native helper owns the comparison
// snapshot and GPU pointer. No guest address is dereferenced by the helper.
#ifdef GUEST
extern void *mmap(void*,size_t,int,int,int,long);
extern int munmap(void*,size_t);
extern long recvmsg(int,void*,int);

// Linux/AArch64 LP64 layout (the HAL builds without libc headers).
static int receive_fd(void) {
    char tag;
    struct { void *base; size_t len; } vec = {&tag,1};
    struct { size_t len; int level,type,file,pad; } control = {0};
    struct {
        void *name;
        unsigned name_len,pad;
        void *iov;
        size_t iov_len;
        void *control;
        size_t control_len;
        int flags;
    } msg = {0,0,0,&vec,1,&control,sizeof(control),0};
    if (recvmsg(fd,&msg,0x40000000 /* MSG_CMSG_CLOEXEC */)!=1 ||
        tag!='M' || (msg.flags & 8) || control.len!=20 ||
        control.level!=1 || control.type!=1 || control.file<0) fail();
    return control.file;
}
static struct { void *addr; size_t size; } views[LIMIT];
static void *mirror(uint64_t id,size_t size) {
    if (!id || id>=LIMIT || views[id].addr || !size) fail();
    int file=receive_fd();
    size_t offset=header.map_offset;
    size_t lead=offset & 4095;
    void *ptr=mmap(0,size+lead,3 /* PROT_READ|PROT_WRITE */,1 /* MAP_SHARED */,file,offset-lead);
    close(file);
    if (ptr==(void*)-1) fail();
    views[id].addr=ptr;
    views[id].size=size+lead;
    return (uint8_t*)ptr+lead;
}
static void forget(uint64_t id) {
    if (id>=LIMIT) fail();
    if (views[id].addr) {
        munmap(views[id].addr,views[id].size);
        views[id].addr=0;
    }
}
#else
#include <sys/mman.h>
#include <fcntl.h>
#include "dirty.h"
#include "import.h"

typedef struct Map {
    uint8_t *gpu, *shared, *shadow;
    size_t offset,size;
    struct Map *prev,*next;
} Map;
static Map mapping[LIMIT], *active;
static size_t sizes[LIMIT];
static int map_fd=-1;

static void send_map_fd(void) {
    char tag='M';
    struct iovec iov={&tag,1};
    union { struct cmsghdr align; char bytes[CMSG_SPACE(sizeof(int))]; } control={0};
    struct msghdr msg={.msg_iov=&iov,.msg_iovlen=1,
                       .msg_control=control.bytes,.msg_controllen=sizeof(control)};
    struct cmsghdr *c=CMSG_FIRSTHDR(&msg);
    c->cmsg_level=SOL_SOCKET;
    c->cmsg_type=SCM_RIGHTS;
    c->cmsg_len=CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(c),&map_fd,sizeof(map_fd));
    if (sendmsg(fd,&msg,MSG_NOSIGNAL)!=1) fail();
    close(map_fd);
    map_fd=-1;
}
static void save_map(size_t id,size_t off,size_t size,void **ptr) {
    if (!id || id>=LIMIT || mapping[id].gpu || off>sizes[id]) fail();
    if (size==VK_WHOLE_SIZE) size=sizes[id]-off;
    if (!size || size>sizes[id]-off || size>(1UL<<31)) fail();
    if (imports[id].base) {
        map_fd=dup(imports[id].file);
        if(map_fd<0)fail();
        mapping[id]=(Map){.gpu=*ptr,.offset=off,.size=size};
        header.map_offset=off;
        *ptr=(void*)size;
        return;
    }
    map_fd=memfd_create("alr-vulkan-map",MFD_CLOEXEC|MFD_ALLOW_SEALING);
    if (map_fd<0 || ftruncate(map_fd,size) ||
        fcntl(map_fd,F_ADD_SEALS,F_SEAL_SHRINK|F_SEAL_GROW|F_SEAL_SEAL)<0) fail();
    Map *m=&mapping[id];
    *m=(Map){.gpu=*ptr,.offset=off,.size=size,.next=active};
    m->shared=mmap(NULL,size,PROT_READ|PROT_WRITE,MAP_SHARED,map_fd,0);
    m->shadow=malloc(size);
    if (m->shared==MAP_FAILED || !m->shadow) fail();
    memcpy(m->shared,m->gpu,size);
    memcpy(m->shadow,m->shared,size);
    if (active) active->prev=m;
    active=m;
    /* This memfd holds only the mapped slice starting at file offset 0. */
    header.map_offset=0;
    *ptr=(void*)size;
}
static void flush_bytes(Map *m,size_t off,size_t size) {
    upload_changes(m->gpu+off,m->shared+off,m->shadow+off,size);
}
static void flush_all(void) {
    for(Map *m=active;m;m=m->next) flush_bytes(m,0,m->size);
}
static void release_map(size_t id,int upload) {
    if (!id || id>=LIMIT) return;
    Map *m=&mapping[id];
    if (!m->gpu) return;
    if (imports[id].base) { *m=(Map){0}; return; }
    if (upload) flush_bytes(m,0,m->size);
    if (m->prev) m->prev->next=m->next;
    else active=m->next;
    if (m->next) m->next->prev=m->prev;
    munmap(m->shared,m->size);
    free(m->shadow);
    *m=(Map){0};
}
static void sync_range(uint64_t id,const VkMappedMemoryRange *r,int download) {
    if (!id || id>=LIMIT) fail();
    Map *m=&mapping[id];
    size_t off=r->offset-m->offset;
    if (!m->gpu || off>m->size) fail();
    size_t n=r->size==VK_WHOLE_SIZE?m->size-off:r->size;
    if (n>m->size-off) fail();
    if (imports[id].base) return;
    if (download) {
        memcpy(m->shared+off,m->gpu+off,n);
        memcpy(m->shadow+off,m->shared+off,n);
    } else flush_bytes(m,off,n);
}
#endif
