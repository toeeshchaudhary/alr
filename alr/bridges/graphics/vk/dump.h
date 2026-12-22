// ALR_VK_DUMP=<file>: opt-in log of what the app draws. Resource creation is always logged;
// while <file>.on exists every recorded command and submission is logged as well.
// Handles are the driver's, so they match between lines.
static FILE *dump_out;
static char dump_flag[512];
static int dump_on;
static void dump_init(void) {
    const char *path=getenv("ALR_VK_DUMP");
    if(!path || strlen(path)>sizeof(dump_flag)-4)return;
    dump_out=fopen(path,"w");
    if(!dump_out){perror("alr-vk: dump");return;}
    setvbuf(dump_out,NULL,_IOFBF,1<<20);
    sprintf(dump_flag,"%s.on",path);
}
#define H(x) ((unsigned long)(x))
#define NEW(x) (header.result<0?0:(unsigned long)tokens[(uint64_t)(x)].value)
#define A(c) args_##c *a=(void*)arena
#define IS(c) (!strcmp(name,#c))
static void dump_creation(const char *name) {
    FILE *o=dump_out;
    if(IS(vkCreateImage)) {
        A(vkCreateImage); const VkImageCreateInfo *i=a->pCreateInfo;
        fprintf(o,"image %lx fmt=%d %ux%ux%u mips=%u layers=%u samples=%d usage=%x flags=%x tiling=%d layout=%d r=%ld\n",NEW(*a->pImage),i->format,
            i->extent.width,i->extent.height,i->extent.depth,i->mipLevels,i->arrayLayers,i->samples,i->usage,i->flags,i->tiling,i->initialLayout,header.result);
    } else if(IS(vkCreateImageView)) {
        A(vkCreateImageView);
        fprintf(o,"view %lx image=%lx fmt=%d r=%ld\n",NEW(*a->pView),H(a->pCreateInfo->image),a->pCreateInfo->format,header.result);
    } else if(IS(vkCreateFramebuffer)) {
        A(vkCreateFramebuffer); const VkFramebufferCreateInfo *i=a->pCreateInfo;
        fprintf(o,"framebuffer %lx %ux%u views",NEW(*a->pFramebuffer),i->width,i->height);
        if(i->pAttachments)for(unsigned k=0;k<i->attachmentCount;k++)fprintf(o," %lx",H(i->pAttachments[k]));
        fprintf(o," r=%ld\n",header.result);
    } else if(IS(vkCreateGraphicsPipelines)) {
        A(vkCreateGraphicsPipelines);
        for(unsigned k=0;k<a->createInfoCount;k++) {
            const VkGraphicsPipelineCreateInfo *i=&a->pCreateInfos[k];
            fprintf(o,"pipeline %lx stages=%u pass=%lx subpass=%u r=%ld\n",NEW(a->pPipelines[k]),i->stageCount,H(i->renderPass),i->subpass,header.result);
        }
    } else if(IS(vkCreateDevice)) {
        A(vkCreateDevice); const VkDeviceCreateInfo *i=a->pCreateInfo;
        for(unsigned k=0;k<i->enabledExtensionCount;k++)fprintf(o,"device ext %s\n",i->ppEnabledExtensionNames[k]);
        if(i->pEnabledFeatures) {
            fprintf(o,"device features");
            for(unsigned k=0;k<sizeof(VkPhysicalDeviceFeatures)/4;k++)if(((const VkBool32*)i->pEnabledFeatures)[k])fprintf(o," %u",k);
            fprintf(o,"\n");
        }
    } else if(header.result<0) fprintf(o,"FAILED %s %ld\n",name,header.result);
}
static void dump_command(const char *name) {
    FILE *o=dump_out;
    if(IS(vkCmdBeginRenderPass)) {
        A(vkCmdBeginRenderPass); const VkRenderPassBeginInfo *i=a->pRenderPassBegin;
        fprintf(o,"[%lx] beginpass %lx fb=%lx area=%ux%u",H(a->commandBuffer),H(i->renderPass),H(i->framebuffer),i->renderArea.extent.width,i->renderArea.extent.height);
        for(unsigned k=0;k<i->clearValueCount && i->pClearValues;k++)
            fprintf(o," (%.2g %.2g %.2g %.2g)",i->pClearValues[k].color.float32[0],i->pClearValues[k].color.float32[1],i->pClearValues[k].color.float32[2],i->pClearValues[k].color.float32[3]);
        fprintf(o,"\n");
    } else if(IS(vkCmdDrawIndexed)) {
        A(vkCmdDrawIndexed); fprintf(o,"[%lx] drawindexed %u x%u\n",H(a->commandBuffer),a->indexCount,a->instanceCount);
    } else if(IS(vkCmdDraw)) {
        A(vkCmdDraw); fprintf(o,"[%lx] draw %u x%u\n",H(a->commandBuffer),a->vertexCount,a->instanceCount);
    } else if(IS(vkCmdBindPipeline)) {
        A(vkCmdBindPipeline); fprintf(o,"[%lx] pipeline %lx\n",H(a->commandBuffer),H(a->pipeline));
    } else if(IS(vkCmdCopyBufferToImage)) {
        A(vkCmdCopyBufferToImage); fprintf(o,"[%lx] upload -> %lx regions=%u %ux%u mip=%u\n",H(a->commandBuffer),H(a->dstImage),a->regionCount,
            a->pRegions->imageExtent.width,a->pRegions->imageExtent.height,a->pRegions->imageSubresource.mipLevel);
    } else if(IS(vkCmdExecuteCommands)) {
        A(vkCmdExecuteCommands); fprintf(o,"[%lx] execute",H(a->commandBuffer));
        for(unsigned k=0;k<a->commandBufferCount;k++)fprintf(o," %lx",H(a->pCommandBuffers[k]));
        fprintf(o,"\n");
    } else if(IS(vkCmdDispatch)) {
        A(vkCmdDispatch); fprintf(o,"[%lx] dispatch %u %u %u\n",H(a->commandBuffer),a->groupCountX,a->groupCountY,a->groupCountZ);
    } else if(IS(vkQueueSubmit)) fprintf(o,"submit internal=%d r=%ld\n",header.internal_submit,header.result);
    else if(!strncmp(name,"vkCmd",5)) fprintf(o,"%s\n",name);
}
#undef H
#undef NEW
#undef A
#undef IS
static void dump(const char *name) {
    static unsigned n;
    if(!strncmp(name,"vkCreate",8) || header.result<0)dump_creation(name);
    if(!strcmp(name,"vkQueueSubmit") || !(++n&1023)) {
        int on=!access(dump_flag,F_OK);
        if(on!=dump_on){dump_on=on;fprintf(dump_out,"--- commands %s\n",on?"on":"off");}
        fflush(dump_out);
    }
    if(dump_on)dump_command(name);
}
