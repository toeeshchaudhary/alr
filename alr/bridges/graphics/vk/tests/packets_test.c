// cc -O2 -Wall -Wextra packets_test.c && ./a.out
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static struct { uint32_t command,length; uint64_t fields[4]; } header;
static uint8_t *arena, expected[2*1024*1024];
static size_t used, written, sent;
static void transfer(void *data,size_t n,int writing){
    assert(writing && sent+n<=written && !memcmp(data,expected+sent,n));
    sent+=n;
}
#include "../packets.h"

int main(void){
    const size_t cap=1024*1024;
    pending=malloc(QUEUE_BYTES+sizeof(header)+cap);
    assert(pending);
    for(direct_pack=0;direct_pack<=1;direct_pack++){
        for(unsigned i=0;i<10000;i++){
            arena=packet_arena();
            assert(!((uintptr_t)arena&7));
            used=i%401==0 ? cap : i%173==0 ? QUEUE_BYTES-sizeof(header) : i%985+1;
            memset(arena,i,used);
            header.command=i;
            header.length=used;
            assert(written+sizeof(header)+used<=sizeof(expected));
            memcpy(expected+written,&header,sizeof(header));
            written+=sizeof(header);
            memcpy(expected+written,arena,used);
            written+=used;
            enqueue_packet();
            if(i%97==0 || written>=QUEUE_BYTES){
                drain();
                assert(sent==written);
                // Simulate a combined synchronous reply into the reserved prefix.
                memset(arena-sizeof(header),0,sizeof(header)+used);
                sent=written=0;
            }
        }
        drain();
        assert(sent==written);
        sent=written=0;
    }
    free(pending);
    puts("20000 packet ordering and alignment cases passed");
}
