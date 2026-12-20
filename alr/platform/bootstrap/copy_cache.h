/* Opt-in cache of the recorded present-copy command buffer (guest RPCs). */
struct copy_cb_key {
    void* device;
    VkImage image;
    u64 memory;
    void* ahb;
    VkBuffer stage;
    u64 stage_mem;
    u32 width;
    u32 height;
    u32 format;
    u32 old_layout;
    u32 mid_layout;
    u32 new_layout;
};
static int copy_key_eq(const struct copy_cb_key* a, const struct copy_cb_key* b) {
    return a->device == b->device && a->image == b->image && a->memory == b->memory &&
           a->ahb == b->ahb && a->stage == b->stage && a->stage_mem == b->stage_mem &&
           a->width == b->width && a->height == b->height && a->format == b->format &&
           a->old_layout == b->old_layout && a->mid_layout == b->mid_layout &&
           a->new_layout == b->new_layout;
}


// The HAL lock protects all slots. submit_present waits for the fence before
// returning, so no command buffer in a valid slot is still in flight.
#define COPY_SLOTS 4
struct copy_slot { VkCommandBuffer cb; struct copy_cb_key key; int valid; };
static struct copy_slot g_copies[COPY_SLOTS];
static unsigned next_copy;
static void copy_cache_invalidate(void) {
    for (unsigned i=0; i<COPY_SLOTS; i++) g_copies[i].valid = 0;
    next_copy = 0;
}
static void copy_cache_forget(VkImage image) {
    for (unsigned i=0; i<COPY_SLOTS; i++)
        if (g_copies[i].key.image == image) g_copies[i].valid = 0;
}
static struct copy_slot* copy_cache_select(const struct copy_cb_key* key) {
    for (unsigned i=0; i<COPY_SLOTS; i++)
        if (g_copies[i].valid && copy_key_eq(&g_copies[i].key,key)) return &g_copies[i];
    struct copy_slot* slot = &g_copies[next_copy++ % COPY_SLOTS];
    slot->valid = 0;
    slot->key = *key;
    return slot;
}
