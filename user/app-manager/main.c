#define _GNU_SOURCE
#include "package.h"
#include <time.h>
#include "activitythread-contract.h"
#include <errno.h>
#include <inttypes.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/system_properties.h>
#include <unistd.h>

struct manager {
    struct platform_api api;
    struct package pkg;
    int64_t elapsed, uptime;
    AIBinder *application,*callback;
    AIBinder_Class *thread_type;
    AIBinder_DeathRecipient *death;
    uint64_t sequence; // immutable for this manager/endpoint lifetime
    bool exit_on_death,dead,failed;
};
static void *create(void *state){return state;}
static void destroy(void *state){(void)state;}
static binder_status_t unused(AIBinder *b,transaction_code_t c,const AParcel *in,AParcel *out){(void)b;(void)c;(void)in;(void)out;return STATUS_UNKNOWN_TRANSACTION;}
static bool peer(struct manager *m,uint32_t *pid,uint32_t *uid,uint32_t *profile) {
    const char *sid=m->api.calling_sid(),*prefix="u:r:bndroid_profile_";
    size_t length=strlen(prefix);
    if(!sid || strncmp(sid,prefix,length)!=0 || sid[length]<'0' || sid[length]>'7' || strcmp(sid+length+1,":s0")!=0)return false;
    *profile=(uint32_t)(sid[length]-'0');*pid=(uint32_t)AIBinder_getCallingPid();*uid=(uint32_t)AIBinder_getCallingUid();return true;
}
static int64_t millis(clockid_t clock) {
    struct timespec t;
    if (clock_gettime(clock, &t) != 0) return -1;
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static void died(void *cookie) {
    struct manager *m=cookie;uint64_t state[5];
    if(bndroid_app_snapshot(state)!=0 || bndroid_app_death(m->sequence,(uintptr_t)m->application)!=0){m->failed=true;return;}
    m->dead=true;
    if (state[0] != (m->pkg.name ? 6 : 3)) {
        fprintf(stderr, "APPLICATION_DIED_EARLY phase=%" PRIu64 "\n", state[0]);
        m->failed=true;
        return;
    }
    // A resident manager must not publish readiness for a dead application.
    if(__system_property_set(APPLICATION_READY,"")!=0){m->failed=true;return;}
    printf("ACTIVITY_THREAD_DEAD pid=%" PRIu64 " uid=%" PRIu64 " profile=%" PRIu64 " seq=%" PRIu64 "\n",state[1],state[2],state[3],state[4]);
}
static binder_status_t callback(AIBinder *binder,transaction_code_t code,const AParcel *in,AParcel *out) {
    (void)out;struct manager *m=AIBinder_getUserData(binder);uint32_t pid,uid,profile;int32_t present;
    if(code!=CALLBACK_RESULT)return STATUS_UNKNOWN_TRANSACTION;
    if(!peer(m,&pid,&uid,&profile) || AParcel_readInt32(in,&present)!=STATUS_OK || present!=0 || AParcel_getDataPosition(in)!=AParcel_getDataSize(in))return STATUS_BAD_VALUE;
    if(bndroid_app_ack(pid,uid,profile,m->sequence,(uintptr_t)binder)!=0)return STATUS_PERMISSION_DENIED;
    uint64_t state[5];if(bndroid_app_snapshot(state)!=0){m->failed=true;return STATUS_FAILED_TRANSACTION;}
    printf("ACTIVITY_THREAD_LOOPER_OK pid=%" PRIu64 " uid=%u profile=%u seq=%" PRIu64 " callback_pid=%u original_handler=1\n",state[1],uid,profile,state[4],pid);
    if (m->pkg.name) {
        if (bndroid_app_begin_bind(m->sequence,(uintptr_t)m->application)!=0 ||
                package_bind(&m->pkg,m->application,m->elapsed,m->uptime)!=STATUS_OK) {
            m->failed=true;
            return STATUS_FAILED_TRANSACTION;
        }
        printf("APK_BIND_SENT pid=%" PRIu64 " uid=%u seq=%" PRIu64 " package=%s\n",
               state[1],uid,state[4],m->pkg.name);
    } else if (__system_property_set(APPLICATION_READY,"true")!=0) {
        m->failed=true;
        return STATUS_FAILED_TRANSACTION;
    }
    return STATUS_OK;
}
static binder_status_t finish(struct manager *m,const AParcel *in,AParcel *out) {
    uint32_t pid,uid,profile;
    int64_t sequence,on_create_ns;
    uint64_t state[5];
    if (!peer(m,&pid,&uid,&profile) || bndroid_app_snapshot(state)!=0 ||
            !pid || uid!=state[2] || profile!=state[3])
        return platform_status(out,EX_SECURITY);
    if (AParcel_readInt64(in,&sequence)!=STATUS_OK || AParcel_readInt64(in,&on_create_ns)!=STATUS_OK ||
        sequence<=0 || AParcel_getDataPosition(in)!=AParcel_getDataSize(in))
        return platform_status(out,EX_ILLEGAL_ARGUMENT);
    int admitted=bndroid_app_finish_bind(pid,uid,profile,(uint64_t)sequence,on_create_ns);
    if (admitted!=0) return platform_status(out,admitted==1?EX_SECURITY:EX_ILLEGAL_STATE);
    printf("APK_BOUND pid=%u uid=%u seq=%" PRId64 " package=%s on_create_ns=%" PRId64 "\n",
           pid,uid,sequence,m->pkg.name,on_create_ns);
    if (__system_property_set(APPLICATION_READY,"true")!=0) {
        m->failed=true;
        return platform_status(out,EX_ILLEGAL_STATE);
    }
    return platform_status(out,EX_NONE);
}
static binder_status_t attach(AIBinder *binder,transaction_code_t code,const AParcel *in,AParcel *out) {
    struct manager *m=AIBinder_getUserData(binder);uint32_t pid,uid,profile;
    if(code==ACTIVITY_FINISH_ATTACH && m->pkg.name)return finish(m,in,out);
    if(code!=ACTIVITY_ATTACH)return STATUS_UNKNOWN_TRANSACTION;
    if(m->pkg.name && !m->pkg.bind)return platform_status(out,EX_ILLEGAL_STATE);
    AIBinder *application=NULL;int64_t sequence;
    if(!peer(m,&pid,&uid,&profile))return platform_status(out,EX_SECURITY);
    if(AParcel_readStrongBinder(in,&application)!=STATUS_OK || !application || AParcel_readInt64(in,&sequence)!=STATUS_OK || sequence<=0 || AParcel_getDataPosition(in)!=AParcel_getDataSize(in)) {
        if(application)AIBinder_decStrong(application);
        return platform_status(out,EX_ILLEGAL_ARGUMENT);
    }
    int admitted=bndroid_app_attach(pid,uid,profile,(uint64_t)sequence,(uintptr_t)application,(uintptr_t)m->callback);
    if(admitted!=0){AIBinder_decStrong(application);return platform_status(out,admitted==1?EX_SECURITY:EX_ILLEGAL_STATE);}
    m->application=application;
    if (m->pkg.name) {
        m->elapsed=millis(CLOCK_BOOTTIME);
        m->uptime=millis(CLOCK_MONOTONIC);
        if (m->elapsed<0 || m->uptime<0) {m->failed=true;return platform_status(out,EX_ILLEGAL_STATE);}
    }
    if(!AIBinder_associateClass(application,m->thread_type) || AIBinder_linkToDeath(application,m->death,m)!=STATUS_OK){m->failed=true;return platform_status(out,EX_ILLEGAL_STATE);}
    AParcel *request=NULL,*response=NULL;
    binder_status_t result=AIBinder_prepareTransaction(application,&request);
    if(result==STATUS_OK)result=AParcel_writeInt32(request,1); // typed RemoteCallback present
    if(result==STATUS_OK)result=AParcel_writeStrongBinder(request,m->callback);
    if(result==STATUS_OK)result=AIBinder_transact(application,APPLICATION_PING,&request,&response,FLAG_ONEWAY);
    if(request)AParcel_delete(request);if(response)AParcel_delete(response);
    if(result!=STATUS_OK){m->failed=true;return platform_status(out,EX_ILLEGAL_STATE);}
    printf("ACTIVITY_THREAD_ATTACHED pid=%u uid=%u profile=%u seq=%" PRIu64 "\n",pid,uid,profile,(uint64_t)sequence);
    return platform_status(out,EX_NONE);
}
static binder_status_t query(AIBinder *binder,transaction_code_t code,const AParcel *in,AParcel *out) {
    struct manager *m=AIBinder_getUserData(binder);int32_t version;const char *sid=m->api.calling_sid();
    if(!sid || m->api.check_access(sid,APPLICATION_CONTEXT,"service_manager","find",NULL)!=0)return platform_status(out,EX_SECURITY);
    if (code==2 && m->pkg.name) {
        uint32_t pid,uid,profile;
        if (!peer(m,&pid,&uid,&profile) || !pid || uid!=1003 || profile!=4)
            return platform_status(out,EX_SECURITY);
        return package_publish(&m->pkg,pid,in,out);
    }
    if(code!=1)return STATUS_UNKNOWN_TRANSACTION;
    if(AParcel_readInt32(in,&version)!=STATUS_OK || version!=1 || AParcel_getDataPosition(in)!=AParcel_getDataSize(in))return platform_status(out,EX_ILLEGAL_ARGUMENT);
    uint64_t state[5];if(bndroid_app_snapshot(state)!=0)return platform_status(out,EX_ILLEGAL_STATE);
    binder_status_t result=platform_status(out,EX_NONE);
    for(size_t i=0;i<5 && result==STATUS_OK;++i)result=AParcel_writeUint64(out,state[i]);
    return result;
}
static bool app_caller(struct manager *m,bool oneway) {
    uint32_t pid,uid,profile;
    uint64_t state[5];
    return peer(m,&pid,&uid,&profile) && bndroid_app_snapshot(state)==0
        && (state[0]==5 || state[0]==6) && uid==state[2] && profile==state[3]
        && (pid==state[1] || (oneway && pid==0));
}
static binder_status_t packages(AIBinder *binder,transaction_code_t code,const AParcel *in,AParcel *out) {
    struct manager *m=AIBinder_getUserData(binder);
    if (!app_caller(m,code==PM_NOTIFY_USE)) return platform_status(out,EX_SECURITY);
    return package_query(&m->pkg,code,in,out,AIBinder_getCallingUid());
}
static binder_status_t permissions(AIBinder *binder,transaction_code_t code,const AParcel *in,AParcel *out) {
    struct manager *m=AIBinder_getUserData(binder);
    uint32_t pid,uid,profile;
    if (!peer(m,&pid,&uid,&profile) || !pid || (!(uid==1003 && profile==4) && !app_caller(m,false)))
        return platform_status(out,EX_SECURITY);
    return package_permissions(&m->pkg,code,in,out);
}
static AIBinder *endpoint(struct manager *m,const char *name,AIBinder_Class_onTransact handler) {
    AIBinder_Class *type=AIBinder_Class_define(name,create,destroy,handler);
    AIBinder *binder=type?AIBinder_new(type,m):NULL;
    if(binder)m->api.request_sid(binder,true);
    return binder;
}
static uint64_t number(const char *text) {
    char *end;errno=0;unsigned long long value=strtoull(text,&end,10);
    if(errno || !*text || *end){fputs("Invalid native launch permit\n",stderr);exit(71);}
    for(const char *p=text;*p;++p)if(*p<'0' || *p>'9')exit(71);
    return value;
}
int main(int argc,char **argv) {
    setvbuf(stdout,NULL,_IOLBF,0);
    if(argc!=4 && argc!=5 && argc!=10)return 71;
    uint64_t uid=number(argv[1]),profile=number(argv[2]),seq=number(argv[3]);
    if(uid>=UINT32_MAX || profile>7 || seq==0 || seq>INT64_MAX || (argc>=5 && strcmp(argv[4],"--exit-on-death")!=0))return 71;
    struct manager m={.exit_on_death=argc>=5,.sequence=seq};
    AIBinder *pm=NULL,*permission=NULL;
    if (argc==10) {
        uint64_t target=number(argv[8]),version=number(argv[9]);
        if (target==0 || target>INT32_MAX || version>INT64_MAX || strlen(argv[7])!=64) return 71;
        m.pkg=(struct package){.name=argv[5],.launcher=argv[6],.digest=argv[7],
            .target=(int32_t)target,.version=(int64_t)version};
        if (!package_load_splits(&m.pkg)) return 71;
    }
    if(!platform_api_open(&m.api) || !m.api.pool_max(0) || bndroid_app_authorize((uint32_t)uid,(uint32_t)profile,seq)!=0)return 72;
    m.thread_type=AIBinder_Class_define(APPLICATION_THREAD_DESCRIPTOR,create,destroy,unused);
    m.death=AIBinder_DeathRecipient_new(died);
    m.callback=endpoint(&m,CALLBACK_DESCRIPTOR,callback);
    AIBinder *activity=endpoint(&m,ACTIVITY_DESCRIPTOR,attach),*control=endpoint(&m,APPLICATION_DESCRIPTOR,query);
    if(!m.thread_type || !m.death || !m.callback || !activity || !control)return 73;
    int fd;if(m.api.setup_poll(&fd)!=STATUS_OK || m.api.add(activity,"activity")!=EX_NONE || m.api.add(control,APPLICATION_SERVICE)!=EX_NONE)return 74;
    if (m.pkg.name) {
        pm=endpoint(&m,PACKAGE_DESCRIPTOR,packages);
        permission=endpoint(&m,PERMISSION_DESCRIPTOR,permissions);
        if (!pm || !permission || m.api.add(pm,"package")!=EX_NONE ||
                m.api.add(permission,"permissionmgr")!=EX_NONE) return 74;
    }
    printf("APPLICATION_MANAGER_READY pid=%d uid=%u target_uid=%" PRIu64 " profile=%" PRIu64 " seq=%" PRIu64 "\n",getpid(),getuid(),uid,profile,seq);
    while(!m.failed && !(m.dead && m.exit_on_death)) {
        struct pollfd event={.fd=fd,.events=POLLIN};int result=poll(&event,1,-1);
        if(result<0 && errno==EINTR)continue;
        if(result!=1 || !(event.revents&POLLIN) || m.api.handle_poll()!=STATUS_OK)return 75;
    }
    if(pm)AIBinder_decStrong(pm);
    if(permission)AIBinder_decStrong(permission);
    package_close(&m.pkg);
    if(m.application)AIBinder_decStrong(m.application);
    AIBinder_DeathRecipient_delete(m.death);
    AIBinder_decStrong(m.callback);AIBinder_decStrong(control);AIBinder_decStrong(activity);
    return m.failed?76:0;
}
