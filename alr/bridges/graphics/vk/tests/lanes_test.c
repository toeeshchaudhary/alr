/*
 * Compile connections of ../bridge.c, end to end against the real driver: worker threads create
 * pipelines while another thread makes the small synchronous calls a frame is made of.
 *
 * Build from alr/bridges/graphics/vk, with generated.h from generate.py in $G and lanes_test.comp
 * compiled to $G/lanes.spv (glslc or glslangValidator -V):
 *   gcc -O2 -I$G bridge.c -lvulkan -lpthread -o $G/alr-vk-host
 *   gcc -O2 -DGUEST -DALR_VK_SOCKET='"/tmp/x.sock"' -I$G tests/lanes_test.c -lpthread -o $G/lanes
 * Run: alr-vk-host /tmp/x.sock &  then  [ALR_VK_LANES=0] lanes $G/lanes.spv
 */
#include "../bridge.c"
extern int printf(const char*,...),pthread_create(void*,void*,void*(*)(void*),void*),pthread_join(unsigned long,void*);
extern void *fopen(const char*,const char*); extern size_t fread(void*,size_t,size_t,void*);
extern void exit(int); extern int nanosleep(const void*,void*); extern int getpid(void);
int __android_log_print(int p,const char*t,const char*f,...){ printf("%s: %s\n",t,f); return 0; }
#define FN(n) ((PFN_##n)vk_icdGetInstanceProcAddr(0,#n))
#define CHECK(x) do{ if(!(x)){ printf("FAILED line %d: %s\n",__LINE__,#x); exit(1);} }while(0)
static VkDevice dev; static VkShaderModule mod; static VkPipelineLayout layout;
static _Atomic int running=3, made; static uint64_t salt;
static double ms(void){ return guest_now()/1e6; }
static VkResult make(uint32_t seed,uint32_t n,VkPipeline *out){
    VkSpecializationMapEntry e={0,0,4}; uint32_t seeds[4]; VkSpecializationInfo sp[4]; VkComputePipelineCreateInfo ci[4];
    for(uint32_t i=0;i<n;i++){
        seeds[i]=seed+i; sp[i]=(VkSpecializationInfo){1,&e,4,&seeds[i]};
        ci[i]=(VkComputePipelineCreateInfo){VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,0,0,
            {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,0,0,VK_SHADER_STAGE_COMPUTE_BIT,mod,"main",&sp[i]},layout,0,0};
    }
    return FN(vkCreateComputePipelines)(dev,0,n,ci,0,out);
}
static void *worker(void *arg){
    long w=(long)arg;
    for(int i=0;i<12;i++){
        VkPipeline p[4]={0}; uint32_t n=1+(i&1);
        CHECK(make((uint32_t)salt+w*1000+i*4,n,p)==VK_SUCCESS);
        for(uint32_t k=0;k<n;k++){ CHECK(p[k]); for(uint32_t j=0;j<k;j++)CHECK(p[j]!=p[k]); FN(vkDestroyPipeline)(dev,p[k],0); }
        made+=n;
    }
    running--; return 0;
}
int main(int c,char **v){
    CHECK(c==2); salt=guest_now()/1000;
    static uint32_t code[65536]; void *f=fopen(v[1],"rb"); CHECK(f); size_t n=fread(code,1,sizeof(code),f);
    VkApplicationInfo app={VK_STRUCTURE_TYPE_APPLICATION_INFO,0,"t",1,"t",1,VK_API_VERSION_1_1};
    VkInstanceCreateInfo ic={VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,0,0,&app}; VkInstance inst;
    CHECK(!FN(vkCreateInstance)(&ic,0,&inst));
    uint32_t one=1; VkPhysicalDevice ph; CHECK(FN(vkEnumeratePhysicalDevices)(inst,&one,&ph)>=0);
    float q=1; VkDeviceQueueCreateInfo qc={VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,0,0,0,1,&q};
    VkDeviceCreateInfo dc={VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,0,0,1,&qc}; CHECK(!FN(vkCreateDevice)(ph,&dc,0,&dev));
    VkShaderModuleCreateInfo mc={VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,0,0,n,code}; CHECK(!FN(vkCreateShaderModule)(dev,&mc,0,&mod));
    VkPushConstantRange pc={VK_SHADER_STAGE_COMPUTE_BIT,0,16};
    VkPipelineLayoutCreateInfo lc={VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,0,0,0,0,1,&pc}; CHECK(!FN(vkCreatePipelineLayout)(dev,&lc,0,&layout));
    { // a pipeline cache larger than any other packet, in both directions
        size_t big=100<<20; uint8_t *blob=malloc(big); for(size_t i=0;i<big;i++)blob[i]=(uint8_t)(i*31>>7);
        VkPipelineCacheCreateInfo pi={VK_STRUCTURE_TYPE_PIPELINE_CACHE_CREATE_INFO,0,0,big,blob}; VkPipelineCache pcache;
        CHECK(!FN(vkCreatePipelineCache)(dev,&pi,0,&pcache));
        size_t got=big; double a=ms(); CHECK(!FN(vkGetPipelineCacheData)(dev,pcache,&got,blob));
        CHECK(got>=32 && got<big && *(uint32_t*)blob==32);
        for(size_t i=big-4096;i<big;i++)CHECK(blob[i]==(uint8_t)(i*31>>7)); // past the data: left alone
        printf("100 MiB cache query: %.0f ms, %lu bytes of data\n",ms()-a,got);
        FN(vkDestroyPipelineCache)(dev,pcache,0); free(blob);
    }
    unsigned long t[3]; double t0=ms(),worst=0,sum=0; int calls=0;
    for(long i=0;i<3;i++)pthread_create(&t[i],0,worker,(void*)i);
    while(running){ // handle churn alongside the compiles, on the main connection
        double a=ms(); VkFence fe; VkFenceCreateInfo fi={VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,0,VK_FENCE_CREATE_SIGNALED_BIT};
        CHECK(!FN(vkCreateFence)(dev,&fi,0,&fe)); CHECK(!FN(vkWaitForFences)(dev,1,&fe,1,~0UL)); FN(vkDestroyFence)(dev,fe,0);
        double d=ms()-a; if(d>worst)worst=d; sum+=d; calls++;
        long ts[2]={0,1000000}; nanosleep(ts,0);
    }
    for(int i=0;i<3;i++)pthread_join(t[i],0);
    printf("lanes=%d: %d pipelines in %.0f ms; small calls: %d, average %.2f ms, worst %.1f ms\n",lane_count,(int)made,ms()-t0,calls,sum/calls,worst);
    FN(vkDestroyDevice)(dev,0); FN(vkDestroyInstance)(inst,0); return 0;
}
