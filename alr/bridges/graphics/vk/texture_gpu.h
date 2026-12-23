// Host only: decoding ASTC and ETC2 blocks on the GPU, for astc_emul.h.
//
// Source blocks and decoded texels lie next to each other in a chunk of GPU memory. A command buffer
// of our own copies the blocks there and runs texture_decode.comp on them. It goes in front of the
// app's command buffer in the same submission, so the app's state and order of work are untouched.
#pragma once
#include "texture_decode.h"

#define FAMILIES 16
typedef struct { uint32_t from,to,row,slice,columns,rows,slices,bw,bh,kind; } GpuPush;
static struct {
    VkDevice device; // the one the rest belongs to
    int broken;      // do not try again
    VkDescriptorSetLayout layout;
    VkPipelineLayout pipelines;
    VkPipeline astc,etc;
    VkDescriptorPool sets;
    VkBuffer tables;
    VkDeviceMemory tables_memory;
    VkCommandPool pools[FAMILIES];
} shader;
#define GPU_CHUNKS 64
static uint8_t families[LIMIT]; // by command pool token: queue family + 1, if it can compute

static int gpu_memory(VkDevice dev,VkBuffer b,VkMemoryPropertyFlags want,VkMemoryPropertyFlags like,VkDeviceMemory *out) {
    VkMemoryRequirements req;
    VkPhysicalDeviceMemoryProperties mem;
    vkGetBufferMemoryRequirements(dev,b,&req);
    vkGetPhysicalDeviceMemoryProperties(astc_gpu.phys,&mem);
    int pick=-1;
    for (unsigned i=0;i<mem.memoryTypeCount;i++) {
        VkMemoryPropertyFlags f=mem.memoryTypes[i].propertyFlags;
        if (!(req.memoryTypeBits>>i&1) || (f&want)!=want) continue;
        if (pick<0 || ((f&like)==like && (mem.memoryTypes[pick].propertyFlags&like)!=like)) pick=i;
    }
    VkMemoryAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=req.size,.memoryTypeIndex=pick};
    if (pick<0 || vkAllocateMemory(dev,&ai,NULL,out)!=VK_SUCCESS) { *out=VK_NULL_HANDLE; return 0; }
    return vkBindBufferMemory(dev,b,*out,0)==VK_SUCCESS;
}
static VkPipeline gpu_pipeline(const uint32_t *code,size_t size) {
    VkShaderModuleCreateInfo mi={.sType=VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,.codeSize=size,.pCode=code};
    VkShaderModule module;
    VkPipeline p=VK_NULL_HANDLE;
    if (vkCreateShaderModule(shader.device,&mi,NULL,&module)!=VK_SUCCESS) return p;
    VkComputePipelineCreateInfo pi={.sType=VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,.stage={
        .sType=VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,.stage=VK_SHADER_STAGE_COMPUTE_BIT,.module=module,.pName="main"},
        .layout=shader.pipelines};
    if (vkCreateComputePipelines(shader.device,VK_NULL_HANDLE,1,&pi,NULL,&p)!=VK_SUCCESS) p=VK_NULL_HANDLE;
    vkDestroyShaderModule(shader.device,module,NULL);
    return p;
}
static void gpu_reset(void) { // the chunks are gone, and the GPU is done
    VkDevice d=shader.device;
    if (!d) return;
    for (int i=0;i<FAMILIES;i++) vkDestroyCommandPool(d,shader.pools[i],NULL);
    vkDestroyPipeline(d,shader.astc,NULL);
    vkDestroyPipeline(d,shader.etc,NULL);
    vkDestroyPipelineLayout(d,shader.pipelines,NULL);
    vkDestroyDescriptorPool(d,shader.sets,NULL);
    vkDestroyDescriptorSetLayout(d,shader.layout,NULL);
    vkDestroyBuffer(d,shader.tables,NULL);
    vkFreeMemory(d,shader.tables_memory,NULL);
    memset(&shader,0,sizeof(shader));
}
static int gpu_setup(void) {
    VkDescriptorSetLayoutBinding b[2]={{0,VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,1,VK_SHADER_STAGE_COMPUTE_BIT,NULL},
                                       {1,VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,1,VK_SHADER_STAGE_COMPUTE_BIT,NULL}};
    VkDescriptorSetLayoutCreateInfo li={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,.bindingCount=2,.pBindings=b};
    if (vkCreateDescriptorSetLayout(shader.device,&li,NULL,&shader.layout)!=VK_SUCCESS) return 0;
    VkPushConstantRange range={VK_SHADER_STAGE_COMPUTE_BIT,0,sizeof(GpuPush)};
    VkPipelineLayoutCreateInfo pi={.sType=VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,.setLayoutCount=1,.pSetLayouts=&shader.layout,
        .pushConstantRangeCount=1,.pPushConstantRanges=&range};
    if (vkCreatePipelineLayout(shader.device,&pi,NULL,&shader.pipelines)!=VK_SUCCESS) return 0;
    VkDescriptorPoolSize size={VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,2*GPU_CHUNKS};
    VkDescriptorPoolCreateInfo si={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,.flags=VK_DESCRIPTOR_POOL_CREATE_FREE_DESCRIPTOR_SET_BIT,
        .maxSets=GPU_CHUNKS,.poolSizeCount=1,.pPoolSizes=&size};
    if (vkCreateDescriptorPool(shader.device,&si,NULL,&shader.sets)!=VK_SUCCESS) return 0;
    // The decoder's tables, in the order texture_decode.comp declares them.
    static struct { uint32_t trits[256],quints[128]; uint8_t color[21][256],weight[12][32]; } t;
    void *to;
    astc_init();
    for (int i=0;i<256;i++) for (int k=t.trits[i]=0;k<5;k++) t.trits[i]|=(uint32_t)astc_trits[i][k]<<2*k;
    for (int i=0;i<128;i++) for (int k=t.quints[i]=0;k<3;k++) t.quints[i]|=(uint32_t)astc_quints[i][k]<<3*k;
    memcpy(t.color,astc_color,sizeof(t.color));
    memcpy(t.weight,astc_weight,sizeof(t.weight));
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=sizeof(t),.usage=VK_BUFFER_USAGE_STORAGE_BUFFER_BIT};
    if (vkCreateBuffer(shader.device,&bi,NULL,&shader.tables)!=VK_SUCCESS ||
        !gpu_memory(shader.device,shader.tables,VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT|VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
                    VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT,&shader.tables_memory) ||
        vkMapMemory(shader.device,shader.tables_memory,0,VK_WHOLE_SIZE,0,&to)!=VK_SUCCESS) return 0;
    memcpy(to,&t,sizeof(t));
    vkUnmapMemory(shader.device,shader.tables_memory);
    if (astc_gpu.emulate&EMULATE_ASTC && !(shader.astc=gpu_pipeline(astc_shader,sizeof(astc_shader)))) return 0;
    if (astc_gpu.emulate&EMULATE_ETC2 && !(shader.etc=gpu_pipeline(etc_shader,sizeof(etc_shader)))) return 0;
    return 1;
}
static int gpu_ready(VkDevice dev) {
    if (shader.device) return shader.device==dev && !shader.broken;
    shader.device=dev;
    if (getenv("ALR_VK_CPU_TEXTURES") || !gpu_setup()) shader.broken=1;
    if (shader.broken) fprintf(stderr,"alr-vk: textures are decoded by the processor\n");
    return !shader.broken;
}
static void gpu_pool(uint64_t pool,uint32_t family) { // the app made a command pool
    VkQueueFamilyProperties p[FAMILIES];
    uint32_t n=FAMILIES;
    if (pool>=LIMIT) fail();
    families[pool]=0;
    if (!astc_gpu.emulate || family>=FAMILIES) return;
    vkGetPhysicalDeviceQueueFamilyProperties(astc_gpu.phys,&n,p);
    if (family<n && p[family].queueFlags&VK_QUEUE_COMPUTE_BIT) families[pool]=family+1;
}
static size_t gpu_limit(void) { // of one buffer the shader can use
    static VkPhysicalDevice of;
    static size_t limit;
    if (of!=astc_gpu.phys) {
        VkPhysicalDeviceProperties p;
        vkGetPhysicalDeviceProperties(of=astc_gpu.phys,&p);
        limit=p.limits.maxStorageBufferRange;
    }
    return limit;
}
