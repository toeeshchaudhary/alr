// cc -O3 -Wall texture_gpu_test.c -lvulkan -lpthread -o t && ./t
// Decodes random ASTC, ETC2 and EAC blocks with the GPU (texture_decode.comp) through ../astc_emul.h,
// the way the bridge does, and compares every texel with ../astc.h and ../etc.h. Prints the speed.
// With another driver, such as Mesa's software one: VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json ./t
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <time.h>
// What astc_emul.h uses of bridge.c.
#define LIMIT 16
typedef struct { void *base; } Imported;
typedef struct { uint8_t *shared; size_t offset,size; } Map;
static Imported imports[LIMIT];
static Map mapping[LIMIT];
static size_t sizes[LIMIT];
static void fail(void) { puts("FAILED: fail()"); exit(1); }
#include "../astc_emul.h"
#define OK(x) do { VkResult r_=(x); if (r_!=VK_SUCCESS) { printf("FAILED: %s: %d\n",#x,r_); exit(1); } } while (0)

static VkDevice dev;
static VkPhysicalDevice phys;
static VkQueue queue;
static VkCommandPool pool;
static uint32_t family;
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t); return t.tv_sec+t.tv_nsec/1e9; }

static VkBuffer host_buffer(size_t size,VkDeviceMemory *m,void **map) {
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=size,.usage=VK_BUFFER_USAGE_TRANSFER_SRC_BIT|VK_BUFFER_USAGE_TRANSFER_DST_BIT};
    VkBuffer b;
    OK(vkCreateBuffer(dev,&bi,NULL,&b));
    if (!gpu_memory(dev,b,VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT|VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,VK_MEMORY_PROPERTY_HOST_CACHED_BIT,m)) fail();
    OK(vkMapMemory(dev,*m,0,VK_WHOLE_SIZE,0,map));
    return b;
}
static VkCommandBuffer begin(int secondary) {
    VkCommandBufferAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=pool,.commandBufferCount=1,.level=secondary};
    VkCommandBufferInheritanceInfo inherit={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_INHERITANCE_INFO};
    VkCommandBufferBeginInfo bi={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,.pInheritanceInfo=&inherit};
    VkCommandBuffer cb;
    OK(vkAllocateCommandBuffers(dev,&ai,&cb));
    OK(vkBeginCommandBuffer(cb,&bi));
    return cb;
}
static void image_barrier(VkCommandBuffer cb,VkImage i,VkImageLayout from,VkImageLayout to,uint32_t layers) {
    VkImageMemoryBarrier b={.sType=VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,.srcAccessMask=VK_ACCESS_MEMORY_WRITE_BIT,
        .dstAccessMask=VK_ACCESS_MEMORY_READ_BIT|VK_ACCESS_MEMORY_WRITE_BIT,.oldLayout=from,.newLayout=to,.image=i,
        .subresourceRange={VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,layers}};
    vkCmdPipelineBarrier(cb,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,0,0,NULL,0,NULL,1,&b);
}

// One format: w x h texels, 2 layers, padded rows, an odd place in the source. Returns wrong bytes.
static long check(VkFormat format,uint32_t w,uint32_t h,int secondary,int submit2,int report) {
    AstcFormat a;
    if (!(astc_format(format,&a)&astc_gpu.emulate)) return 0;
    enum { LAYERS=2 };
    uint32_t columns=(w+a.bw-1)/a.bw,rows=(h+a.bh-1)/a.bh,stride=columns+3,tall=rows+1;
    size_t start=5*a.block,row=(size_t)stride*a.block,slice=row*tall,bytes=start+slice*LAYERS,out_bytes=(size_t)w*h*a.texel*LAYERS;
    VkDeviceMemory sm,rm,im;
    uint8_t *in,*got;
    VkBuffer src=host_buffer(bytes,&sm,(void**)&in),back=host_buffer(out_bytes,&rm,(void**)&got);
    for (size_t i=0;i<bytes;i++) in[i]=rand()>>8;
    if (!a.etc) for (size_t i=0;i+16<=bytes-start;i+=32) { // as astc_test.c: half of them valid more often
        uint8_t *b=in+start+i;
        static const uint8_t ldr[]={0,1,4,5,6,8,9,10,12,13};
        int mode=ldr[rand()%10],parts=rand()%4;
        uint32_t v; memcpy(&v,b,4);
        if (!parts) v=(v&~(15u<<13|3u<<11))|(uint32_t)mode<<13;
        else v=(v&~(63u<<23|3u<<11))|(uint32_t)mode<<25|(uint32_t)parts<<11;
        memcpy(b,&v,4);
        if (i%2048==0) { memset(b,0xff,8); b[0]=0xfc; b[1]=0xfd; }
        else if (b[0]&3) b[1]&=~(i/16&4);
    }
    VkImageCreateInfo ii={.sType=VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,.imageType=VK_IMAGE_TYPE_2D,.format=format,.extent={w,h,1},
        .mipLevels=1,.arrayLayers=LAYERS,.samples=1,.usage=VK_IMAGE_USAGE_SAMPLED_BIT|VK_IMAGE_USAGE_TRANSFER_SRC_BIT|VK_IMAGE_USAGE_TRANSFER_DST_BIT};
    copy_image=2; copy_source=3;
    astc_images[2]=astc_image_info(dev,&ii);
    sizes[4]=bytes; imports[4].base=in; astc_bind(3,4,0); // for the cores
    VkImage image;
    OK(vkCreateImage(dev,&ii,NULL,&image));
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(dev,image,&req);
    VkMemoryAllocateInfo mi={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=req.size,.memoryTypeIndex=__builtin_ctz(req.memoryTypeBits)};
    OK(vkAllocateMemory(dev,&mi,NULL,&im));
    OK(vkBindImageMemory(dev,image,im,0));

    VkCommandBuffer cb=begin(0),second=secondary?begin(1):cb;
    VkImageSubresourceLayers sub={VK_IMAGE_ASPECT_COLOR_BIT,0,0,LAYERS};
    image_barrier(second,image,VK_IMAGE_LAYOUT_UNDEFINED,VK_IMAGE_LAYOUT_GENERAL,LAYERS);
    VkBufferImageCopy r={.bufferOffset=start,.bufferRowLength=stride*a.bw,.bufferImageHeight=tall*a.bh,.imageSubresource=sub,.imageExtent={w,h,1}};
    astc_buffer_to_image(1,second,src,image,VK_IMAGE_LAYOUT_GENERAL,1,&r);
    image_barrier(second,image,VK_IMAGE_LAYOUT_GENERAL,VK_IMAGE_LAYOUT_GENERAL,LAYERS);
    if (secondary) {
        OK(vkEndCommandBuffer(second));
        astc_execute(cb,1,1,&second);
        vkCmdExecuteCommands(cb,1,&second);
    }
    VkBufferImageCopy out={.imageSubresource=sub,.imageExtent={w,h,1}};
    vkCmdCopyImageToBuffer(cb,image,VK_IMAGE_LAYOUT_GENERAL,back,1,&out);
    OK(vkEndCommandBuffer(cb));
    double t=0;
    for (int again=0;again<2;again++) { // the same command buffer can be submitted again
        t=now();
        if (submit2) {
            VkCommandBufferSubmitInfo ci={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_SUBMIT_INFO,.commandBuffer=cb};
            VkSubmitInfo2 si={.sType=VK_STRUCTURE_TYPE_SUBMIT_INFO_2,.commandBufferInfoCount=1,.pCommandBufferInfos=&ci};
            astc_submits2(1,&si);
            OK(vkQueueSubmit2(queue,1,&si,VK_NULL_HANDLE));
        } else {
            VkSubmitInfo si={.sType=VK_STRUCTURE_TYPE_SUBMIT_INFO,.commandBufferCount=1,.pCommandBuffers=&cb};
            astc_submits(1,&si);
            OK(vkQueueSubmit(queue,1,&si,VK_NULL_HANDLE));
        }
        OK(vkQueueWaitIdle(queue));
        t=now()-t;
    }
    if (report) printf("  %ux%u: %.0f Mtexel/s with both copies\n",a.bw,a.bh,w*(double)h*LAYERS/t/1e6);
    size_t pitch=(size_t)w*a.texel;
    uint8_t *want=malloc(out_bytes);
    for (uint32_t l=0;l<LAYERS;l++) for (uint32_t y=0;y<rows;y++) {
        const uint8_t *from=in+start+l*slice+y*row;
        uint8_t *to=want+(l*(size_t)h+y*a.bh)*pitch;
        uint32_t n=h-y*a.bh<a.bh?h-y*a.bh:a.bh;
        if (a.etc) etc_row(from,a.etc,w,n,to,pitch); else astc_row(from,a.bw,a.bh,a.srgb,w,n,to,pitch);
    }
    long wrong=0;
    for (size_t i=0;i<out_bytes;i++) if (want[i]!=got[i] && !wrong++)
        printf("  format %d: byte %zu is %d, not %d (texel %zu,%zu)\n",format,i,got[i],want[i],i%pitch/a.texel,i/pitch);
    free(want);
    if (secondary) astc_forget(second,0);
    astc_forget(cb,0);
    vkFreeCommandBuffers(dev,pool,1,&cb);
    if (secondary) vkFreeCommandBuffers(dev,pool,1,&second);
    vkDestroyImage(dev,image,NULL); vkFreeMemory(dev,im,NULL);
    vkDestroyBuffer(dev,src,NULL); vkFreeMemory(dev,sm,NULL);
    vkDestroyBuffer(dev,back,NULL); vkFreeMemory(dev,rm,NULL);
    return wrong;
}

int main(void) {
    VkApplicationInfo app={.sType=VK_STRUCTURE_TYPE_APPLICATION_INFO,.apiVersion=VK_API_VERSION_1_3};
    VkInstanceCreateInfo ci={.sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&app};
    VkInstance inst;
    uint32_t n=1;
    if (vkCreateInstance(&ci,NULL,&inst)!=VK_SUCCESS || vkEnumeratePhysicalDevices(inst,&n,&phys)<0 || !n) { puts("SKIP: no Vulkan"); return 0; }
    VkPhysicalDeviceProperties p;
    vkGetPhysicalDeviceProperties(phys,&p);
    astc_emulated(phys);
    astc_gpu.emulate=EMULATE_ASTC|EMULATE_ETC2; // also where the driver knows them
    float one=1;
    VkDeviceQueueCreateInfo qi={.sType=VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,.queueFamilyIndex=0,.queueCount=1,.pQueuePriorities=&one};
    VkPhysicalDeviceVulkan13Features f={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES,.synchronization2=1};
    VkDeviceCreateInfo di={.sType=VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,.pNext=&f,.queueCreateInfoCount=1,.pQueueCreateInfos=&qi};
    OK(vkCreateDevice(phys,&di,NULL,&dev));
    vkGetDeviceQueue(dev,family=0,0,&queue);
    VkCommandPoolCreateInfo pi={.sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,.queueFamilyIndex=0};
    OK(vkCreateCommandPool(dev,&pi,NULL,&pool));
    gpu_pool(1,0);
    int cores=getenv("ALR_VK_CPU_TEXTURES")!=NULL;
    if (!cores && !gpu_ready(dev)) { puts("FAILED: no shader"); return 1; }
    printf("%s, decoding on the %s\n",p.deviceName,cores?"cores":"GPU");
    astc_init();
    srand(3);
    long wrong=0;
    int k=0;
    for (int x=VK_FORMAT_ETC2_R8G8B8_UNORM_BLOCK;x<=VK_FORMAT_ASTC_12x12_SRGB_BLOCK;x++,k++) {
        AstcFormat a;
        if (!astc_format(x,&a)) continue;
        wrong+=check(x,1021,515,k&1,k>>1&1,0);
        wrong+=check(x,1,1,0,0,0);
        wrong+=check(x,a.bw+1,2*a.bh,0,1,0);
    }
    puts("speed:");
    static const VkFormat big[]={VK_FORMAT_ETC2_R8G8B8A8_UNORM_BLOCK,VK_FORMAT_EAC_R11_UNORM_BLOCK,VK_FORMAT_ASTC_4x4_UNORM_BLOCK,
        VK_FORMAT_ASTC_6x6_SRGB_BLOCK,VK_FORMAT_ASTC_8x8_UNORM_BLOCK,VK_FORMAT_ASTC_12x12_UNORM_BLOCK};
    for (int i=0;i<6;i++) wrong+=check(big[i],2048,2048,0,0,1);
    astc_reset(dev);
    if (astc_chunks || astc_commands || shader.device) { puts("FAILED: something is left"); return 1; }
    vkDestroyCommandPool(dev,pool,NULL);
    vkDestroyDevice(dev,NULL);
    vkDestroyInstance(inst,NULL);
    puts(wrong?"FAILED":"ok");
    return wrong!=0;
}
