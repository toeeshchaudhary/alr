#pragma once

// Compare cached host RAM. Never read GPU write-combined memory to detect
// guest changes. Avoid overwriting adjacent bytes written by the GPU.
static void upload_changes(uint8_t *gpu, const uint8_t *shared,
                           uint8_t *shadow, size_t size) {
    while (size) {
        size_t n=size>4096?4096:size;
        if (memcmp(shared,shadow,n)) {
            size_t i=0;
            while (i<n) {
                while (i<n && shared[i]==shadow[i]) i++;
                size_t start=i;
                while (i<n && shared[i]!=shadow[i]) i++;
                if (i>start) {
                    memcpy(shadow+start,shared+start,i-start);
                    memcpy(gpu+start,shadow+start,i-start);
                }
            }
        }
        gpu+=n;
        shared+=n;
        shadow+=n;
        size-=n;
    }
}
