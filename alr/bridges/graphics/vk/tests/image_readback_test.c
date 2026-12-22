// cc -O2 -Wall image_readback_test.c -lvulkan -o t && ./t      (needs a GPU)
// The GPU writes a linear image; the app's mapping must show it without an invalidate, because the
// memory type is coherent.
#define _GNU_SOURCE
#include <assert.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <vulkan/vulkan.h>
#define LIMIT 16
#include "../import.h"
#define OK(x) assert((x)==VK_SUCCESS)

int main(void) {
    VkApplicationInfo app={.sType=VK_STRUCTURE_TYPE_APPLICATION_INFO,.apiVersion=VK_API_VERSION_1_3};
    VkInstanceCreateInfo ici={.sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&app};
    VkInstance inst; OK(vkCreateInstance(&ici,NULL,&inst));
    uint32_t n=1; VkPhysicalDevice phys; vkEnumeratePhysicalDevices(inst,&n,&phys); assert(n);
    float prio=1;
    VkDeviceQueueCreateInfo qi={.sType=VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,.queueCount=1,.pQueuePriorities=&prio};
    VkDeviceCreateInfo di={.sType=VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,.queueCreateInfoCount=1,.pQueueCreateInfos=&qi};
    VkDevice dev; OK(create_device(phys,&di,NULL,&dev));
    if (!direct.query) { puts("SKIP: driver cannot import host memory"); return 0; }
    VkQueue q; vkGetDeviceQueue(dev,0,0,&q);

    VkImageCreateInfo ii={.sType=VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,.imageType=VK_IMAGE_TYPE_2D,
        .format=VK_FORMAT_R8_UNORM,.extent={176,1,1},.mipLevels=1,.arrayLayers=1,.samples=1,
        .tiling=VK_IMAGE_TILING_LINEAR,.usage=VK_IMAGE_USAGE_TRANSFER_DST_BIT};
    int eligible; VkImage img;
    VkImageCreateInfo other=ii;
    other.initialLayout=VK_IMAGE_LAYOUT_PREINITIALIZED;
    OK(create_image(dev,&other,NULL,&img,&eligible)); assert(!eligible); vkDestroyImage(dev,img,NULL);
    other=ii; other.tiling=VK_IMAGE_TILING_OPTIMAL;
    OK(create_image(dev,&other,NULL,&img,&eligible)); assert(!eligible); vkDestroyImage(dev,img,NULL);
    OK(create_image(dev,&ii,NULL,&img,&eligible));
    if (!eligible) { puts("SKIP: driver cannot import linear images"); return 0; }

    can_import[1]=1;
    VkMemoryRequirements req; vkGetImageMemoryRequirements(dev,img,&req); buffer_types(&req,1);
    assert(req.memoryTypeBits & (1u<<direct.extra));
    VkMemoryAllocateInfo mi={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=req.size,.memoryTypeIndex=direct.extra};
    VkDeviceMemory mem; OK(allocate_memory(dev,&mi,NULL,&mem));
    assert(pending_import.base);
    // What the guest maps: the same file, in another process.
    unsigned char *guest=mmap(NULL,pending_import.len,PROT_READ|PROT_WRITE,MAP_SHARED,pending_import.file,0);
    assert(guest!=MAP_FAILED && !guest[0]);
    OK(vkBindImageMemory(dev,img,mem,0));

    VkCommandPoolCreateInfo pi={.sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
    VkCommandPool pool; OK(vkCreateCommandPool(dev,&pi,NULL,&pool));
    VkCommandBufferAllocateInfo ci={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=pool,.commandBufferCount=1};
    VkCommandBuffer cb; OK(vkAllocateCommandBuffers(dev,&ci,&cb));
    VkCommandBufferBeginInfo bi={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; OK(vkBeginCommandBuffer(cb,&bi));
    VkImageSubresourceRange all={VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1};
    VkImageMemoryBarrier b={.sType=VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,.dstAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT,
        .newLayout=VK_IMAGE_LAYOUT_GENERAL,.image=img,.subresourceRange=all};
    vkCmdPipelineBarrier(cb,VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,VK_PIPELINE_STAGE_TRANSFER_BIT,0,0,0,0,0,1,&b);
    VkClearColorValue one={.float32={1,1,1,1}};
    vkCmdClearColorImage(cb,img,VK_IMAGE_LAYOUT_GENERAL,&one,1,&all);
    b.srcAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT; b.dstAccessMask=VK_ACCESS_HOST_READ_BIT; b.oldLayout=VK_IMAGE_LAYOUT_GENERAL;
    vkCmdPipelineBarrier(cb,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_PIPELINE_STAGE_HOST_BIT,0,0,0,0,0,1,&b);
    OK(vkEndCommandBuffer(cb));
    VkSubmitInfo si={.sType=VK_STRUCTURE_TYPE_SUBMIT_INFO,.commandBufferCount=1,.pCommandBuffers=&cb};
    OK(vkQueueSubmit(q,1,&si,VK_NULL_HANDLE)); OK(vkQueueWaitIdle(q));

    VkImageSubresource sub={VK_IMAGE_ASPECT_COLOR_BIT,0,0};
    VkSubresourceLayout l; vkGetImageSubresourceLayout(dev,img,&sub,&l);
    for (int i=0;i<176;i++) assert(guest[l.offset+i]==255);
    puts("linear image readback is coherent");
}
