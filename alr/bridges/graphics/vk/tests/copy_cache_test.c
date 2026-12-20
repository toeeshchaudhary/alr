#include <assert.h>
#include <stdint.h>
typedef uint64_t u64, VkCommandBuffer, VkImage, VkBuffer;
typedef uint32_t u32;
#include "../../../../platform/bootstrap/copy_cache.h"
int main(void) {
    struct copy_cb_key k = {.device=&k, .width=1920, .height=1080, .stage=1};
    unsigned misses=0;
    for (unsigned i=0;i<300;i++) {
        k.image=1+i%3;
        struct copy_slot *slot=copy_cache_select(&k);
        if (!slot->valid) misses++;
        slot->valid=1;
    }
    assert(misses==3);
    copy_cache_forget(1);
    assert(copy_cache_select(&k)->valid);
    k.image=1;
    assert(!copy_cache_select(&k)->valid);
    k.image=3;
    k.width=1440;
    assert(!copy_cache_select(&k)->valid);
    for (unsigned i=0;i<10;i++) {
        k.image=50+i;
        struct copy_slot *slot=copy_cache_select(&k);
        assert(!slot->valid);
        slot->valid=1;
    }
    assert(copy_cache_select(&k)->valid);
    copy_cache_invalidate();
    assert(!copy_cache_select(&k)->valid);
}
