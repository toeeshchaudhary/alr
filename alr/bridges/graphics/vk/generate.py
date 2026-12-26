"""Generate matching AArch64 and x86_64 LP64 packet walkers from Khronos vk.xml."""
import sys, re, xml.etree.ElementTree as ET
r = ET.parse(sys.argv[1])
def vk(x):
    return 'vulkan' in x.get('api','vulkan').split(',')
def name(x):
    return x.get('name') or x.findtext('name')
types = {name(t):t for t in r.findall('types/type') if vk(t)}
cmds = {c.get('name') or c.findtext('proto/name'):c for c in r.findall('commands/command') if vk(c)}
handles = sorted(t for t,v in types.items() if v.get('category')=='handle' and not v.get('alias'))
core = set()
structs = set()
for f in r.findall('feature'):
    if vk(f) and float(f.get('number'))<=1.3:
        core.update(c.get('name') for c in f.findall('require/command'))
        structs.update(c.get('name') for c in f.findall('require/type'))
core -= {'vkGetInstanceProcAddr','vkGetDeviceProcAddr','vkGetBufferDeviceAddress',
         'vkGetDeviceMemoryOpaqueCaptureAddress','vkGetBufferOpaqueCaptureAddress',
         'vkCreateDescriptorUpdateTemplate','vkDestroyDescriptorUpdateTemplate',
         'vkUpdateDescriptorSetWithTemplate'}
for ext in r.findall('extensions/extension'):
    if ext.get('name') in ('VK_KHR_robustness2','VK_EXT_robustness2','VK_EXT_subgroup_size_control','VK_EXT_depth_clip_enable',
        'VK_EXT_memory_budget','VK_EXT_descriptor_indexing','VK_EXT_shader_viewport_index_layer',
        'VK_EXT_image_robustness','VK_EXT_pipeline_creation_cache_control','VK_EXT_scalar_block_layout',
        'VK_KHR_shader_float16_int8','VK_EXT_sampler_filter_minmax','VK_EXT_astc_decode_mode',
        'VK_EXT_texture_compression_astc_hdr','VK_EXT_shader_demote_to_helper_invocation',
        'VK_EXT_custom_border_color','VK_EXT_conservative_rasterization'):
        structs.update(t.get('name') for t in ext.findall('require/type'))
def resolve(t):
    while t in types and types[t].get('alias'): t=types[t].get('alias')
    return t
def isstruct(t):
    return t in types and types[t].get('category')=='struct'
def text(x):
    for m in x.findall("comment"): x.remove(m)
    return ''.join(x.itertext()).split('//')[0].strip()
def decl(x):
    v=text(x)
    return re.sub(r'\[.*\]','*',v).replace(x.findtext('name')+'*','*'+x.findtext('name')) if '[' in v else v
def walk(x, parent):
    n=x.findtext('name')
    t=resolve(x.findtext('type'))
    a='s->'+n
    src=text(x)
    count=x.get('len','1').split(',')[0]
    if parent=='VkShaderModuleCreateInfo' and n=='pCode': count='s->codeSize/4'
    elif n=='pSampleMask': count='((unsigned)s->rasterizationSamples+31)/32'
    elif re.match('p[A-Z]',count) and '->' not in count: count='*s->'+count
    elif count not in ('1','null-terminated'): count='s->'+count
    if '[' in src and not parent.startswith('Vk'): count=src.split('[')[1].split(']')[0]
    def hcall(ptr,num,out):
        disp=types[t].findtext('type')=='VK_DEFINE_HANDLE'
        return f'objects((uint64_t*)({ptr}),{num},{handles.index(t)+1},{int(disp)},{out});'
    if n=='pNext': return 'chain((void**)&s->pNext,out);'
    if t=='VkAllocationCallbacks' or t.startswith('PFN_'):return a+'=0;'
    if t=='VkImageLayout':return f'if({a}==VK_IMAGE_LAYOUT_PRESENT_SRC_KHR) {a}=VK_IMAGE_LAYOUT_GENERAL;'
    if t=='VkDescriptorUpdateTemplate':return ''
    if parent=='vkMapMemory' and n=='ppData':return 'block((void**)&s->ppData,1,8,1,0);'
    if '*' not in src and not ('[' in src and parent.startswith('vk')):
        if t in handles:
            if '[' in src: return hcall(a,'VK_MAX_DEVICE_GROUP_SIZE','out')
            return hcall('&'+a,'1','out')
        if isstruct(t) and '[' not in src: return f'walk_{t}(&{a},out);'
        return ''
    out='out' if parent.startswith('Vk') else str(int('const' not in src))
    if t=='char' and count=='null-terminated':return f'string((void**)&{a});'
    if src.count('*')==2 and t=='char':
        return f'if(block((void**)&{a},{count},8,0,0)) for(size_t i=0;i<{count};i++) string((void**)&{a}[i]);'
    if src.count('*')>1:raise ValueError(src)
    size='1' if t=='void' else 'sizeof('+t+')'
    skip=16 if isstruct(t) and types[t].findtext('member/name')=='sType' else 0
    start=''
    if parent=='VkWriteDescriptorSet':
        allowed={'pImageInfo':'s->descriptorType<=3 || s->descriptorType==10','pBufferInfo':'s->descriptorType>=6 && s->descriptorType<=9','pTexelBufferView':'s->descriptorType==4 || s->descriptorType==5'}
        if n in allowed:start=f'if(!({allowed[n]})) {a}=0;'
    if n=='pImmutableSamplers':start=f'if(s->descriptorType>1) {a}=0;'
    if n=='pQueueFamilyIndices':start=f'if(s->sharingMode==VK_SHARING_MODE_EXCLUSIVE) {a}=0;'
    call=f'block((void**)&{a},{count},{size},{out},{skip})'
    if t in handles:return start+f'if({call}) '+hcall(a,count,out)
    if isstruct(t):
        return start+f'if({call}) for(size_t i=0;i<{count};i++) walk_{t}(({t}*)&{a}[i],{out});'
    return start+call+';'
needed=set()
def need(t):
    t=resolve(t)
    if not isstruct(t) or t in needed or t=='VkAllocationCallbacks':return
    needed.add(t)
    for m in types[t].findall('member'):
        if vk(m):need(m.findtext('type'))
for c in core:
    for x in cmds[c].findall('param'):need(x.findtext('type'))
for t in structs:
    if isstruct(t) and types[t].get('structextends'):need(t)
print('#ifndef GUEST\nstatic uint64_t range_ids[MAX_RANGES];\nstatic unsigned range_count;\n#endif\nstatic void chain(void**,int);')
for t in sorted(needed): print(f'static void walk_{t}({t}*,int);')
for t in sorted(needed):
    print(f'static void walk_{t}({t}*s,int out)'+'{')
    if t=='VkBufferMemoryRequirementsInfo2': print('#ifndef GUEST\ncurrent_buffer=(uint64_t)s->buffer;\n#endif')
    if t=='VkImageMemoryRequirementsInfo2': print('#ifndef GUEST\ncurrent_image=(uint64_t)s->image;\n#endif')
    if t=='VkBindBufferMemoryInfo': print('#ifndef GUEST\nastc_bind((uint64_t)s->buffer,(uint64_t)s->memory,s->memoryOffset);\n#endif')
    if t=='VkCopyBufferToImageInfo2': print('#ifndef GUEST\ncopy_source=(uint64_t)s->srcBuffer;copy_image=(uint64_t)s->dstImage;\n#endif')
    if t=='VkMappedMemoryRange': print('#ifndef GUEST\nif(range_count>=MAX_RANGES)fail();\nrange_ids[range_count++]=(uint64_t)s->memory;\n#endif')
    if t in ('VkCommandBufferAllocateInfo','VkDescriptorSetAllocateInfo'):
        field='commandPool' if t=='VkCommandBufferAllocateInfo' else 'descriptorPool'
        print(f'#ifndef GUEST\npool_id=(uint64_t)s->{field}; if(pool_id>=LIMIT)fail();\n#endif')
    for x in types[t].findall('member'):
        if vk(x): print(walk(x,t))
    print('}')
print('static void chain(void**p,int out){ if(!*p)return; if(++depth>48)fail(); switch(next_type(p)){')
for t in sorted(needed):
    if types[t].get('structextends'):
        st=types[t].find('member').get('values')
        if st: print(f'case {st}:block(p,1,sizeof({t}),out,16);walk_{t}(*p,out);break;')
print('default: drop_next(p,out); break;} --depth;}')
for i,c in enumerate(sorted(core),1):
    params=[p for p in cmds[c].findall('param') if vk(p)]
    tp='args_'+c
    ret=cmds[c].findtext('proto/type')
    print('typedef struct {'+';'.join(decl(p) for p in params)+';} '+tp+';')
    print(f'static void visit_{c}({tp}*s)'+'{int out=0;')
    for x in params:print(walk(x,c))
    print('}')
    print('#ifdef GUEST')
    print(f'{ret} rpc_{c}('+','.join(text(p) for p in params)+'){')
    print(f'{tp} *a=begin({i},sizeof({tp})); *a=({tp})'+'{'+','.join(name(p) for p in params)+'};')
    if c in ('vkUnmapMemory','vkFreeMemory'):print('forget((uint64_t)memory);')
    if c.startswith('vkCreate') or c=='vkAllocateCommandBuffers': print('fresh_dispatch=1;')
    if c in ('vkEnumeratePhysicalDevices','vkEnumeratePhysicalDeviceGroups'): print('box_owner=((Box*)instance)->token;')
    if c in ('vkGetDeviceQueue','vkGetDeviceQueue2'): print('box_owner=((Box*)device)->token;')
    if c in ('vkDestroyInstance','vkDestroyDevice'):
        owner=c[9:].lower()
        print(f'uint64_t gone={owner}?((Box*){owner})->token:0;')
    deferred = c.startswith('vkCmd') and ret == 'void'
    # No result or guest output, and no asynchronous update-after-bind
    # semantics. Keep memory, device and instance teardown synchronous.
    release = c in {'vkDestroyBuffer', 'vkDestroyBufferView', 'vkDestroyImageView',
                    'vkDestroyFramebuffer', 'vkDestroySampler', 'vkFreeCommandBuffers'}
    # Unless ALR_VK_COALESCE=0: elide replies for additional void, output-free
    # commands whose return value is not consumed. Ordered by the pending
    # stream; host still logs/logs-failure and checks packet shape.
    # Descriptor updates can affect pending work under update-after-bind.
    coalesce = (ret == 'void' and not deferred and not release and
                c.startswith('vkDestroy') and c not in ('vkDestroyDevice', 'vkDestroyInstance'))
    # VkResult calls with no outputs that fail only on device loss / OOM: answer VK_SUCCESS
    # immediately and stream the packet without a reply (the host logs a failure, and the next
    # synchronous call or fence wait observes any lost device). Removes ~100 blocking round-trips
    # per frame in a typical game.
    assume_ok = ret == 'VkResult' and c in {
        'vkBeginCommandBuffer', 'vkEndCommandBuffer', 'vkResetCommandBuffer', 'vkResetCommandPool',
        'vkBindBufferMemory', 'vkBindImageMemory', 'vkBindBufferMemory2', 'vkBindImageMemory2',
        'vkResetFences'}
    submits = c in ('vkQueueSubmit', 'vkQueueSubmit2')
    if release: assert ret == 'void'
    if coalesce: assert ret == 'void'
    compiles = c in ('vkCreateGraphicsPipelines', 'vkCreateComputePipelines')
    if compiles: action = 'return compile_call()'
    elif deferred: action = 'record()'
    elif release: action = 'release_packet()'
    elif submits: action = 'if(coalesce)submit_packet();else transact()'
    elif coalesce: action = 'if(coalesce)release_packet();else transact()'
    elif assume_ok: action = 'if(coalesce){release_packet();if(header.copy_back==NO_REPLY)header.result=0;}else transact()'
    else: action = 'transact()'
    print(f'visit_{c}(a); {action};')
    if c in ('vkDestroyInstance','vkDestroyDevice'): print('forget_boxes(gone);')
    if c=='vkMapMemory':print('if(!header.result) *ppData=mirror((uint64_t)memory,(uint64_t)*ppData);')
    print('return finish();}' if ret!='void' else 'finish();}')
    if c=='vkWaitForFences':
        # Tag only the HAL's blocking presentation wait. The packet layout
        # and driver call are identical to a one-fence application wait.
        print('int alr_present_wait(void *device,uint64_t fence){')
        print(f'args_vkWaitForFences *a=begin({i},sizeof(*a));')
        print('VkFence f=(VkFence)fence; *a=(args_vkWaitForFences){device,1,&f,1,~0UL};')
        print('header.internal_submit=2; visit_vkWaitForFences(a); return (int)wait_call();}')
    if c=='vkAllocateMemory':
        # For the HAL: memory that is `file`. Returns 1 when it is, 0 when it is ordinary memory.
        print('int alr_allocate_shared(void *device,const void *info,int file,uint64_t *memory,int *shared){')
        print(f'args_vkAllocateMemory *a=begin({i},sizeof(*a));')
        print('*a=(args_vkAllocateMemory){device,info,0,(VkDeviceMemory*)memory};')
        print('header.map_offset=SHARED_FILE; shared_file=file; visit_vkAllocateMemory(a); transact();')
        print('*shared=header.map_offset==SHARED_FILE; return (int)finish();}')
    if c=='vkQueueSubmit':
        # Only the HAL's private acquire and readback commands can bypass
        # host-write visibility checks. Keep application submissions unchanged.
        print('int alr_internal_submit(void *q,uint32_t n,const void *infos,uint64_t fence){')
        print(f'args_vkQueueSubmit *a=begin({i},sizeof(*a));')
        print('*a=(args_vkQueueSubmit){q,n,infos,(VkFence)fence}; header.internal_submit=1;')
        print('visit_vkQueueSubmit(a); transact();return finish();}')
    print('#else')
    print(f'static void run_{c}(void)'+'{'+f'{tp} *a=take(1,sizeof({tp}));')
    if c in ('vkMapMemory','vkUnmapMemory','vkFreeMemory'):print('uint64_t id=(uint64_t)a->memory;')
    if c in ('vkInvalidateMappedMemoryRanges','vkFlushMappedMemoryRanges'): print('range_count=0;')
    if c.startswith('vkDestroy') or c in ('vkFreeDescriptorSets','vkFreeCommandBuffers','vkFreeMemory'):
        freed = [resolve(x.findtext('type')) for x in params if resolve(x.findtext('type')) in handles][-1]
        print(f'retire_kind={handles.index(freed)+1};')
    if c=='vkResetDescriptorPool': print('uint64_t reset_pool=(uint64_t)a->descriptorPool;')
    if c=='vkGetBufferMemoryRequirements':print('uint64_t buf_id=(uint64_t)a->buffer;')
    if c=='vkGetBufferMemoryRequirements2':print('current_buffer=0;')
    if c=='vkGetImageMemoryRequirements':print('uint64_t img_id=(uint64_t)a->image;')
    if c=='vkGetImageMemoryRequirements2':print('current_image=0;')
    if c in ('vkCreateBuffer','vkCreateImage'):print('int eligible=0;')
    # ASTC emulation (astc_emul.h): these need the packet's tokens, before visit translates them.
    if c=='vkBindBufferMemory':print('astc_bind((uint64_t)a->buffer,(uint64_t)a->memory,a->memoryOffset);')
    if c=='vkCmdCopyBufferToImage':print('copy_source=(uint64_t)a->srcBuffer;copy_image=(uint64_t)a->dstImage;')
    if c in ('vkCmdCopyBufferToImage','vkCmdCopyBufferToImage2','vkCmdExecuteCommands'):print('uint64_t cb_id=(uint64_t)a->commandBuffer;')
    if c in ('vkResetCommandPool','vkDestroyCommandPool'):print('uint64_t cb_pool=(uint64_t)a->commandPool;')
    print(f'visit_{c}(a);checked();')
    if c in ('vkInvalidateMappedMemoryRanges','vkFlushMappedMemoryRanges'): print('if(range_count!=a->memoryRangeCount)fail();')
    if c in ('vkQueueSubmit','vkQueueSubmit2'): print('if(!header.internal_submit)flush_all();')
    if c in ('vkResetCommandPool','vkDestroyCommandPool'):print('if(cb_pool)astc_forget(NULL,cb_pool);')
    if c in ('vkBeginCommandBuffer','vkResetCommandBuffer'):print('astc_forget(a->commandBuffer,0);')
    if c=='vkFreeCommandBuffers':print('for(uint32_t i=0;i<a->commandBufferCount;i++)if(a->pCommandBuffers[i]){astc_forget(a->pCommandBuffers[i],0);twin_forget(T_COMMANDS,(uint64_t)a->pCommandBuffers[i]);}')
    if c=='vkCmdExecuteCommands':print('astc_execute(a->commandBuffer,tokens[cb_id].parent,a->commandBufferCount,a->pCommandBuffers);')
    if c=='vkQueueSubmit':print('astc_submits(a->submitCount,a->pSubmits);')
    if c=='vkQueueSubmit2':print('astc_submits2(a->submitCount,a->pSubmits);')
    if c=='vkDestroyDevice':print('if(a->device){astc_reset(a->device);twin_device_gone(a->device);}')
    if c=='vkCreateDevice':print('if(astc_emulated(a->physicalDevice))astc_enable(a->pCreateInfo);')
    if c=='vkCreateImage':print('AstcFormat astc=astc_image_info(a->device,a->pCreateInfo);')
    if c=='vkGetDeviceImageMemoryRequirements':print('astc_image_info(a->device,a->pInfo->pCreateInfo);')
    if c=='vkCreateImageView':print('astc_swap((VkFormat*)&a->pCreateInfo->format);')
    if c=='vkGetPhysicalDeviceFormatProperties' or c=='vkGetPhysicalDeviceFormatProperties2':
        print('int astc=astc_emulated(a->physicalDevice) && astc_swap(&a->format);')
    if c=='vkGetPhysicalDeviceImageFormatProperties':
        print('if(astc_emulated(a->physicalDevice) && astc_swap(&a->format) && astc_unsupported(a->tiling,a->usage,a->flags)){header.result=VK_ERROR_FORMAT_NOT_SUPPORTED;return;}')
    if c=='vkGetPhysicalDeviceImageFormatProperties2':
        print('VkPhysicalDeviceImageFormatInfo2 *fi=(void*)a->pImageFormatInfo;')
        print('if(astc_emulated(a->physicalDevice) && astc_swap(&fi->format)){if(astc_unsupported(fi->tiling,fi->usage,fi->flags)){header.result=VK_ERROR_FORMAT_NOT_SUPPORTED;return;}fi->flags&=~VK_IMAGE_CREATE_BLOCK_TEXEL_VIEW_COMPATIBLE_BIT;}')
    if c in ('vkFreeMemory','vkUnmapMemory'):print(f'release_map(id,{int(c=="vkUnmapMemory")});')
    if c=='vkFlushMappedMemoryRanges': print('for(unsigned i=0;i<a->memoryRangeCount;i++) sync_range(range_ids[i],&a->pMemoryRanges[i],0);')
    # Everything recorded but these may write a buffer (compute.h).
    if c.startswith('vkCmd') and not c.startswith(('vkCmdSet','vkCmdBind','vkCmdDispatch','vkCmdPushConstants','vkCmdPipelineBarrier','vkCmdWriteTimestamp','vkCmdResetQueryPool')):
        print('twins_stale(a->commandBuffer);')
    target={'vkAllocateMemory':'allocate_memory','vkCreateBuffer':'create_buffer','vkCreateImage':'create_image','vkCreateDevice':'create_device',
            # Buffers of compute shaders (compute.h).
            'vkBindBufferMemory':'twin_bind_buffer','vkBindBufferMemory2':'twin_bind_buffer2','vkDestroyBuffer':'twin_destroy_buffer',
            'vkFreeMemory':'twin_free_memory','vkCreateDescriptorSetLayout':'twin_create_layout',
            'vkDestroyDescriptorSetLayout':'twin_destroy_layout','vkAllocateDescriptorSets':'twin_allocate_sets',
            'vkFreeDescriptorSets':'twin_free_sets','vkDestroyDescriptorPool':'twin_destroy_pool','vkResetDescriptorPool':'twin_reset_pool',
            'vkUpdateDescriptorSets':'twin_update_sets','vkCreateShaderModule':'twin_create_module','vkDestroyShaderModule':'twin_destroy_module',
            'vkCreateComputePipelines':'twin_create_pipelines','vkDestroyPipeline':'twin_destroy_pipeline','vkBeginCommandBuffer':'twin_begin',
            'vkCmdBindPipeline':'twin_bind_pipeline','vkCmdBindDescriptorSets':'twin_bind_sets','vkCmdDispatch':'twin_dispatch',
            'vkCmdDispatchBase':'twin_dispatch_base','vkCmdDispatchIndirect':'twin_dispatch_indirect',
            'vkCmdCopyBufferToImage':'astc_buffer_to_image','vkCmdCopyBufferToImage2':'astc_buffer_to_image2'}.get(c,c)
    args=','.join('a->'+name(p) for p in params)
    if c in ('vkCreateBuffer','vkCreateImage'):args+=',&eligible'
    if c=='vkCreateBuffer':print('((VkBufferCreateInfo*)a->pCreateInfo)->usage=twin_usage(a->device,a->pCreateInfo->usage);')
    if c in ('vkCmdCopyBufferToImage','vkCmdCopyBufferToImage2'):args='tokens[cb_id].parent,'+args
    # These can take long; other lanes may use the handle table meanwhile.
    blocks=compiles or c in ('vkWaitForFences','vkWaitSemaphores','vkDeviceWaitIdle','vkQueueWaitIdle')
    if blocks: print('pthread_mutex_unlock(&table);')
    print(('header.result=' if ret!='void' else '')+target+'('+args+');')
    if blocks: print('pthread_mutex_lock(&table);')
    if c=='vkFreeMemory':print('drop_import(&imports[id]);')
    if c=='vkCreateBuffer':print('if(!header.result)twin_buffer(a->device,a->pCreateInfo,*a->pBuffer);')
    if c=='vkAllocateMemory':print('if(!header.result)twin_allocated(a->device,a->pAllocateInfo->memoryTypeIndex,*a->pMemory);')
    if c=='vkCreateDevice':print('if(!header.result)twin_device(a->physicalDevice,*a->pDevice);')
    if c=='vkGetPhysicalDeviceFeatures':print('astc_features(a->physicalDevice,a->pFeatures);')
    if c=='vkGetPhysicalDeviceFeatures2':print('astc_features(a->physicalDevice,&a->pFeatures->features);')
    if c=='vkGetPhysicalDeviceFormatProperties':print('if(astc)astc_properties(a->pFormatProperties);')
    if c=='vkGetPhysicalDeviceFormatProperties2':print('if(astc)astc_properties(&a->pFormatProperties->formatProperties);')
    if c=='vkDestroyDevice': print('forget_importer(a->device);')
    if c=='vkGetPhysicalDeviceMemoryProperties':print('memory_types(a->physicalDevice,a->pMemoryProperties);')
    if c=='vkGetPhysicalDeviceMemoryProperties2':print('memory_types(a->physicalDevice,&a->pMemoryProperties->memoryProperties);')
    if c=='vkGetBufferMemoryRequirements':print('buffer_types(a->pMemoryRequirements,buf_id);')
    if c=='vkGetBufferMemoryRequirements2':print('buffer_types(&a->pMemoryRequirements->memoryRequirements,current_buffer);')
    if c=='vkGetImageMemoryRequirements':print('buffer_types(a->pMemoryRequirements,img_id);')
    if c=='vkGetImageMemoryRequirements2':print('buffer_types(&a->pMemoryRequirements->memoryRequirements,current_image);')
    if c=='vkInvalidateMappedMemoryRanges':print('if(!header.result)for(unsigned i=0;i<a->memoryRangeCount;i++) sync_range(range_ids[i],&a->pMemoryRanges[i],1);')
    if c=='vkResetDescriptorPool':print('if(!header.result)while(tokens[reset_pool].first)recycle(tokens[reset_pool].first);')
    print('encode_outputs();')
    if c=='vkCreateBuffer':print('if(!header.result) can_import[(uint64_t)*a->pBuffer]=eligible;')
    if c=='vkCreateCommandPool':print('if(!header.result)gpu_pool((uint64_t)*a->pCommandPool,a->pCreateInfo->queueFamilyIndex);')
    if c=='vkCreateImage':print('if(!header.result){can_import[(uint64_t)*a->pImage]=eligible;astc_images[(uint64_t)*a->pImage]=astc;}')
    if c=='vkAllocateMemory':print('if(!header.result){imports[(uint64_t)*a->pMemory]=pending_import;pending_import=(Imported){0};}')
    if c=='vkAllocateMemory':print('if(!header.result && getenv("ALR_VK_PROFILE") && a->pAllocateInfo->allocationSize>=1048576)fprintf(stderr,"alr-vk: alloc id=%lu type=%u size=%lu\\n",(uint64_t)*a->pMemory,a->pAllocateInfo->memoryTypeIndex,a->pAllocateInfo->allocationSize);')
    if c=='vkAllocateMemory':print('if(!header.result) sizes[(uint64_t)*a->pMemory]=a->pAllocateInfo->allocationSize;')
    if c=='vkMapMemory':print('if(!header.result) save_map(id,a->offset,a->size,a->ppData);')
    if c=='vkGetPhysicalDeviceProperties':print('gpu(a->pProperties);')
    if c=='vkGetPhysicalDeviceProperties2':print('gpu(&a->pProperties->properties);')
    if c in ('vkEnumerateDeviceExtensionProperties','vkEnumerateInstanceExtensionProperties'):
        print('if(a->pProperties && header.result>=0) filter(a->pPropertyCount,a->pProperties);')
    print('}\n#endif')
print('#ifdef GUEST')
print('static const char *const opcode_names[]={0,')
for c in sorted(core): print(f'"{c}",')
print('};')
print('#endif')
print('#ifdef GUEST\nstatic const struct {const char *name;void*fn;} entries[]={')
for c in sorted(cmds):
    target=cmds[c].get('alias',c)
    if target in core:print(f' {{"{c}",rpc_{target}}},')
print('};\n#else\nstatic const struct {const char *name;void(*run)(void);} entries[]={{0,0},')
for c in sorted(core):print(f' {{"{c}",run_{c}}},')
print('};\n#endif')
