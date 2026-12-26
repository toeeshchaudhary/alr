// glslangValidator -V compute_test.comp --vn compute_test_spv -o compute_test_spv.h
// cc -O2 -I. compute_test.c -lvulkan -lpthread -o t && ./t
// Runs chains of dispatches over parts of buffers in this computer's memory, once as they are and once through
// ../compute.h, the way the bridge does. Every byte of every buffer must be the same. Prints the speed.
// With VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation nothing may be reported.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static struct { unsigned real, extra, visible; size_t align; } direct={.extra=99};
static void fail(void) { puts("FAILED: fail()"); exit(1); }
#include "../compute.h"
#include "compute_test_spv.h"
#define OK(x) do { VkResult r_=(x); if (r_!=VK_SUCCESS) { printf("FAILED: %s: %d\n",#x,r_); exit(1); } } while (0)
enum { VERTICES=8192, BUFFERS=4, STEPS=12 };
static VkDevice dev; static VkQueue queue; static VkCommandPool pool; static unsigned host_type;
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t); return t.tv_sec+t.tv_nsec/1e9; }
typedef struct { VkBuffer b; VkDeviceMemory m; uint32_t *p; size_t size; } Buf;
static Buf buffer(size_t size,VkBufferUsageFlags usage) {
    Buf o={.size=size};
    VkBufferCreateInfo bi={.sType=VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=size,.usage=twin_usage(dev,usage)|VK_BUFFER_USAGE_TRANSFER_DST_BIT};
    OK(vkCreateBuffer(dev,&bi,NULL,&o.b));
    twin_buffer(dev,&bi,o.b);
    VkMemoryRequirements q; vkGetBufferMemoryRequirements(dev,o.b,&q);
    VkMemoryAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=q.size,.memoryTypeIndex=host_type};
    OK(vkAllocateMemory(dev,&ai,NULL,&o.m));
    twin_allocated(dev,host_type,o.m);
    OK(twin_bind_buffer(dev,o.b,o.m,0));
    OK(vkMapMemory(dev,o.m,0,VK_WHOLE_SIZE,0,(void**)&o.p));
    return o;
}
static void drop(Buf *b) { twin_destroy_buffer(dev,b->b,NULL); twin_free_memory(dev,b->m,NULL); }
static VkDescriptorSetLayout layout(VkDescriptorType type,unsigned n) {
    VkDescriptorSetLayoutBinding b[4];
    for (unsigned i=0;i<n;i++) b[i]=(VkDescriptorSetLayoutBinding){i,type,1,VK_SHADER_STAGE_COMPUTE_BIT,NULL};
    VkDescriptorSetLayoutCreateInfo li={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,.bindingCount=n,.pBindings=b};
    VkDescriptorSetLayout l; OK(twin_create_layout(dev,&li,NULL,&l)); return l;
}
// One round: returns the GPU's milliseconds for all steps, and a copy of all buffers in `all`.
static double round_(unsigned seed,int strip,uint32_t *all,size_t *bytes,int *twins) {
    srand(seed);
    VkDescriptorSetLayout l[2]={layout(VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,4),layout(VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER,1)};
    VkPipelineLayoutCreateInfo pi={.sType=VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,.setLayoutCount=2,.pSetLayouts=l};
    VkPipelineLayout pl; OK(vkCreatePipelineLayout(dev,&pi,NULL,&pl));
    VkShaderModuleCreateInfo mi={.sType=VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,.codeSize=sizeof(compute_test_spv),.pCode=compute_test_spv};
    VkShaderModule mod; OK(twin_create_module(dev,&mi,NULL,&mod));
    Twin *m=twin_find(T_MODULE,(uint64_t)mod);
    if (m) {
        unsigned writes=0;
        for (unsigned i=0;i<m->n;i++) writes|=(unsigned)m->uses[i].writes<<m->uses[i].binding;
        if (m->unread || m->n!=4 || writes!=8) { printf("FAILED: read the shader wrongly: %u uses, writes %x\n",m->n,writes); exit(1); }
        if (strip) m->unread=1; // as one it cannot make out
    }
    VkComputePipelineCreateInfo ci={.sType=VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,.layout=pl,.stage={
        .sType=VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,.stage=VK_SHADER_STAGE_COMPUTE_BIT,.module=mod,.pName="main"}};
    VkPipeline pipe; OK(twin_create_pipelines(dev,VK_NULL_HANDLE,1,&ci,NULL,&pipe));
    twin_destroy_module(dev,mod,NULL);
    VkDescriptorPoolSize ps[2]={{VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,8*STEPS},{VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER,STEPS}};
    VkDescriptorPoolCreateInfo di={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,.maxSets=3*STEPS,.poolSizeCount=2,.pPoolSizes=ps};
    VkDescriptorPool dp; OK(vkCreateDescriptorPool(dev,&di,NULL,&dp));
    Buf b[BUFFERS], count=buffer(256*STEPS,VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT);
    for (int i=0;i<BUFFERS;i++) {
        b[i]=buffer(VERTICES*40*2+4096*(rand()%8),VK_BUFFER_USAGE_STORAGE_BUFFER_BIT|VK_BUFFER_USAGE_VERTEX_BUFFER_BIT);
        for (size_t k=0;k<b[i].size/4;k++) b[i].p[k]=rand();
    }
    VkCommandBufferAllocateInfo ca={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=pool,.commandBufferCount=1};
    VkCommandBuffer c; OK(vkAllocateCommandBuffers(dev,&ca,&c));
    VkQueryPoolCreateInfo qi={.sType=VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO,.queryType=VK_QUERY_TYPE_TIMESTAMP,.queryCount=2};
    VkQueryPool q; OK(vkCreateQueryPool(dev,&qi,NULL,&q));
    VkCommandBufferBeginInfo bi={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    OK(twin_begin(c,&bi));
    vkCmdResetQueryPool(c,q,0,2);
    vkCmdWriteTimestamp(c,VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,q,0);
    twin_bind_pipeline(c,VK_PIPELINE_BIND_POINT_COMPUTE,pipe);
    *twins=0;
    for (int s=0;s<STEPS;s++) {
        VkDescriptorSet set[3]; VkDescriptorSetLayout sl[3]={l[0],l[1],l[0]};
        VkDescriptorSetAllocateInfo sa={.sType=VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,.descriptorPool=dp,.descriptorSetCount=3,.pSetLayouts=sl};
        OK(twin_allocate_sets(dev,&sa,set));
        int in=s%BUFFERS, out=(s+1)%BUFFERS; // the last step's result is this one's mesh
        VkDescriptorBufferInfo info[5]={{b[in].b,0,VERTICES*40},{b[(s+2)%BUFFERS].b,256*(rand()%64),VERTICES*8},
            {b[(s+3)%BUFFERS].b,256*(rand()%64),1024},{b[out].b,VERTICES*40,s%3?VERTICES*20:VK_WHOLE_SIZE},{count.b,256*s,4}};
        count.p[64*s]=VERTICES-rand()%200;
        VkWriteDescriptorSet w[5];
        for (int i=0;i<5;i++) w[i]=(VkWriteDescriptorSet){.sType=VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,.dstSet=set[i==4?1:s%2?2:0],.dstBinding=i%4,
            .descriptorCount=1,.descriptorType=i==4?VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER:VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,.pBufferInfo=&info[i]};
        twin_update_sets(dev,5,w,0,NULL);
        if (s%2) { // by way of another set
            VkCopyDescriptorSet cp[4];
            for (int i=0;i<4;i++) cp[i]=(VkCopyDescriptorSet){VK_STRUCTURE_TYPE_COPY_DESCRIPTOR_SET,NULL,set[2],i,0,set[0],i,0,1};
            twin_update_sets(dev,0,NULL,4,cp);
        }
        for (int i=0;i<4;i++) *twins+=info[i].buffer!=b[i==0?in:i==1?(s+2)%BUFFERS:i==2?(s+3)%BUFFERS:out].b;
        if (s%5==2) { // the mesh changes on its way
            VkMemoryBarrier any={.sType=VK_STRUCTURE_TYPE_MEMORY_BARRIER,.srcAccessMask=VK_ACCESS_MEMORY_WRITE_BIT,.dstAccessMask=VK_ACCESS_MEMORY_READ_BIT|VK_ACCESS_MEMORY_WRITE_BIT};
            twins_stale(c);
            vkCmdFillBuffer(c,b[in].b,4*(rand()%4096),8192,rand());
            vkCmdPipelineBarrier(c,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,0,1,&any,0,NULL,0,NULL);
        }
        for (int again=0;again<=s%3;again++) { // reading the same more than once
        twin_bind_sets(c,VK_PIPELINE_BIND_POINT_COMPUTE,pl,0,2,set,0,NULL);
        twin_dispatch(c,VERTICES/64,1,1);
        VkMemoryBarrier mb={.sType=VK_STRUCTURE_TYPE_MEMORY_BARRIER,.srcAccessMask=VK_ACCESS_SHADER_WRITE_BIT,.dstAccessMask=VK_ACCESS_SHADER_READ_BIT|VK_ACCESS_SHADER_WRITE_BIT|VK_ACCESS_HOST_READ_BIT};
        vkCmdPipelineBarrier(c,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT|VK_PIPELINE_STAGE_HOST_BIT,0,1,&mb,0,NULL,0,NULL);
        }
    }
    vkCmdWriteTimestamp(c,VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,q,1);
    OK(vkEndCommandBuffer(c));
    VkSubmitInfo si={.sType=VK_STRUCTURE_TYPE_SUBMIT_INFO,.commandBufferCount=1,.pCommandBuffers=&c};
    OK(vkQueueSubmit(queue,1,&si,VK_NULL_HANDLE)); OK(vkQueueWaitIdle(queue));
    uint64_t t[2]; OK(vkGetQueryPoolResults(dev,q,0,2,sizeof(t),t,8,VK_QUERY_RESULT_64_BIT));
    *bytes=0;
    for (int i=0;i<BUFFERS;i++) { memcpy((char*)all+*bytes,b[i].p,b[i].size); *bytes+=b[i].size; drop(&b[i]); }
    drop(&count);
    vkFreeCommandBuffers(dev,pool,1,&c); twin_forget(T_COMMANDS,(uint64_t)c); vkDestroyQueryPool(dev,q,NULL);
    twin_destroy_pool(dev,dp,NULL); twin_destroy_pipeline(dev,pipe,NULL); vkDestroyPipelineLayout(dev,pl,NULL);
    twin_destroy_layout(dev,l[0],NULL); twin_destroy_layout(dev,l[1],NULL);
    return (t[1]-t[0])/1e6;
}
int main(void) {
    VkApplicationInfo app={.sType=VK_STRUCTURE_TYPE_APPLICATION_INFO,.apiVersion=VK_API_VERSION_1_1};
    VkInstanceCreateInfo ii={.sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&app};
    VkInstance inst; OK(vkCreateInstance(&ii,NULL,&inst));
    uint32_t n=1; VkPhysicalDevice phys; vkEnumeratePhysicalDevices(inst,&n,&phys);
    float one=1; VkDeviceQueueCreateInfo qi={.sType=VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,.queueCount=1,.pQueuePriorities=&one};
    VkDeviceCreateInfo di={.sType=VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,.queueCreateInfoCount=1,.pQueueCreateInfos=&qi};
    OK(vkCreateDevice(phys,&di,NULL,&dev)); vkGetDeviceQueue(dev,0,0,&queue);
    VkCommandPoolCreateInfo pi={.sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; OK(vkCreateCommandPool(dev,&pi,NULL,&pool));
    VkPhysicalDeviceMemoryProperties mem; vkGetPhysicalDeviceMemoryProperties(phys,&mem);
    for (host_type=0;(mem.memoryTypes[host_type].propertyFlags&15)!=14;host_type++);
    static uint32_t plain[1<<20],twin[1<<20];
    double t[2]={0};
    for (unsigned seed=1;seed<=60;seed++) {
        size_t a,b; int k0,k1;
        t[0]+=round_(seed,0,plain,&a,&k0);
        twin_device(phys,dev);
        if (!twin_memory(dev)) { puts("not a graphics card of its own: nothing to do"); return 0; }
        t[1]+=round_(seed,seed%4==0,twin,&b,&k1);
        if (twin_chunks || twin_total) { puts("FAILED: memory left over"); return 1; }
        twin_device_gone(dev);
        if (k0 || k1!=4*STEPS) { printf("FAILED: %d and %d twins\n",k0,k1); return 1; }
        if (a!=b || memcmp(plain,twin,a)) { printf("FAILED: seed %u differs\n",seed); return 1; }
    }
    for (unsigned i=0;i<65536;i++) if (twin_table[i]) { puts("FAILED: something left over"); return 1; }
    printf("all the same; %.3f ms a dispatch of %d groups as it was, %.3f ms with twins\n",t[0]/60/STEPS/2,VERTICES/64,t[1]/60/STEPS/2);
    vkDestroyCommandPool(dev,pool,NULL); vkDestroyDevice(dev,NULL); vkDestroyInstance(inst,NULL);
    return 0;
}
