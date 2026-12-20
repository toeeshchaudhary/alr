#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include "native_bridge.h"
static long sc3(long n,long a,long b,long c){ long r; __asm__ volatile("syscall":"=a"(r):"a"(n),"D"(a),"S"(b),"d"(c):"rcx","r11","memory"); return r;}
static size_t len(const char*s){size_t n=0; while(s&&s[n])n++; return n;}
static int fdlog=-1;
static void say2(const char* a,const char* b){ if(fdlog<0) fdlog=sc3(2,(long)"/data/tachyon.log",0x441,0644); int F=fdlog; sc3(1,F,(long)"[tachyon-stub] ",15); sc3(1,F,(long)a,len(a)); if(b){sc3(1,F,(long)" ",1); sc3(1,F,(long)b,len(b));} sc3(1,F,(long)"\n",1);}
static bool init(const struct NativeBridgeRuntimeCallbacks* cb,const char* dir,const char* isa){ say2("initialize isa=",isa); return true;}
static void* load(const char* p,int f){ say2("loadLibrary",p); return 0;}
static void* tramp(void* h,const char* n,const char* s,uint32_t l){ say2("getTrampoline",n); return 0;}
static bool supp(const char* p){ say2("isSupported",p); return true;}
static const struct NativeBridgeRuntimeValues* env(const char* i){ say2("getAppEnv",i); return 0;}
static bool compat(uint32_t v){ return v<=3; }
static NativeBridgeSignalHandlerFn sig(int s){ return 0; }
static int unl(void*h){ say2("unloadLibrary",0); return 0;}
static const char* err(){ return "tachyon-stub"; }
static bool pathsup(const char* p){ say2("isPathSupported",p); return true; }
static struct native_bridge_namespace_t* cns(const char* n,const char* a,const char* b,uint64_t t,const char* c,struct native_bridge_namespace_t* p){ say2("createNamespace",n); return (struct native_bridge_namespace_t*)0x2000; }
static bool lns(struct native_bridge_namespace_t* f,struct native_bridge_namespace_t* t,const char* s){ say2("linkNamespaces",s); return true; }
static void* loadext(const char* p,int f,struct native_bridge_namespace_t* ns){ say2("loadLibraryExt",p); return (void*)0x1000; }
static bool anon(const char*a,const char*b){ return true; }
__attribute__((visibility("default"))) struct NativeBridgeCallbacks NativeBridgeItf = {
 .version=3, .initialize=init,.loadLibrary=load,.getTrampoline=tramp,.isSupported=supp,.getAppEnv=env,
 .isCompatibleWith=compat,.getSignalHandler=sig,.unloadLibrary=unl,.getError=err,.isPathSupported=pathsup,
 .unused_initAnonymousNamespace=anon,.createNamespace=cns,.linkNamespaces=lns,.loadLibraryExt=loadext };
