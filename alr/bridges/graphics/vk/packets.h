// Guest only. The bridge mutex covers begin through finish. Reserve a full
// CAP-sized tail for the last command, including its reply header. The wire
// format is packed, but the Vulkan structures in the arena need alignment.
#define QUEUE_BYTES (256u*1024)
static uint8_t *pending;
static size_t pending_size;
static int direct_pack;
static uint8_t *packet_arena(void){
    size_t offset=direct_pack && !(pending_size&7) ? pending_size : QUEUE_BYTES;
    return pending+offset+sizeof(header);
}
static void drain(void){
    if(pending_size)transfer(pending,pending_size,1);
    pending_size=0;
}
static void enqueue_packet(void){
    header.length=used;
    size_t bytes=sizeof(header)+used;
    if(arena==pending+pending_size+sizeof(header)){
        // The argument walker has already populated the packet in place.
        memcpy(pending+pending_size,&header,sizeof(header));
        pending_size+=bytes;
        if(pending_size>=QUEUE_BYTES)drain();
        return;
    }
    // The previous packet ended unaligned, or direct packing is disabled.
    // Keep arena pointers valid for synchronous output copy-back.
    if(bytes+pending_size>QUEUE_BYTES)drain();
    if(bytes>QUEUE_BYTES){
        transfer(&header,sizeof(header),1);
        transfer(arena,used,1);
    } else {
        memcpy(pending+pending_size,&header,sizeof(header));
        memcpy(pending+pending_size+sizeof(header),arena,used);
        pending_size+=bytes;
    }
}
