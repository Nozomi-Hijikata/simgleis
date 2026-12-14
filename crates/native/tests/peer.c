// Test double compiled both as a C ABI library and as an immediate IPC peer.
// No Simulator work or artificial gesture delay in the benchmark.
#define _POSIX_C_SOURCE 200809L
#include "simgleis.h"
#include <arpa/inet.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static void pause_ms(long ms) {
    struct timespec duration = {0, ms * 1000000};
    nanosleep(&duration, NULL);
}

static const char *root(void) { return getenv("TEST_ROOT"); }
static int mode(const char *name) {
    return getenv("MODE") && !strcmp(getenv("MODE"), name);
}
static void event(const char *kind, const char *id) {
    if (!root()) return;
    char path[1024];
    snprintf(path, sizeof path, "%s/events", root());
    FILE *log = fopen(path, "a");
    if (!log) abort();
    fprintf(log, "%s %s\n", kind, id);
    fclose(log);
}
static size_t ax(char *out, const char *id) {
    char role[64] = "buyer", path[1024];
    const char *key = "open";
    if (root()) {
        snprintf(path,sizeof path,"%s/devices/%s/role",root(),id);
        FILE *file=fopen(path,"r");
        if (!file || fscanf(file,"%63s",role)!=1) abort();
        fclose(file);
        snprintf(path,sizeof path,"%s/devices/%s/tap",root(),id);
        if (!access(path,F_OK)) key=!strcmp(role,"buyer") ? "cart":"inventory";
    }
    return (size_t)snprintf(out,1024,"[{\"frame\":{\"x\":0,\"y\":0,\"width\":400,\"height\":800},"
        "\"role_description\":\"application\",\"children\":[{\"AXUniqueId\":\"%s.%s\","
        "\"frame\":{\"x\":100,\"y\":350,\"width\":200,\"height\":100},"
        "\"role_description\":\"button\",\"children\":[]}]}]",role,key);
}

uint32_t sg_version(void) { return mode("bad-abi") ? 99 : 1; }
uintptr_t sg_open(const char *id) {
    if (!*id || mode("wrong")) return 0;
    event("native-control",id);
    return (uintptr_t)strdup(id);
}
void sg_close(uintptr_t handle) {
    event("closed",(char *)handle);
    free((void *)handle);
}
struct deferred { uint64_t key; sg_reply reply; };
static void *late(void *arg) {
    struct deferred *job=arg;
    pause_ms(80);
    job->reply(job->key,0,(const uint8_t *)"[]",2);
    // A stale duplicate must never resolve a newer call.
    job->reply(job->key,1,NULL,0);
    free(job);
    return NULL;
}
void sg_request(uintptr_t handle,uint64_t key,int32_t op,double x,double y,
                double ex,double ey,uint32_t ms,const uint8_t *text,size_t len,sg_reply reply) {
    const char *id=(const char *)handle;
    if (op==SG_AX) {
        if (!strcmp(id,"slow")) {
            struct deferred *job=malloc(sizeof *job);
            *job=(struct deferred){key,reply};
            pthread_t t;
            if (pthread_create(&t,NULL,late,job)) abort();
            pthread_detach(t);
            return;
        }
        if (!strcmp(id,"null")) { reply(key,0,NULL,4); return; }
        if (!strcmp(id,"oversize")) { reply(key,0,(const uint8_t *)"x",9000000); return; }
        if (!strcmp(id,"malformed")) { reply(key,0,(const uint8_t *)"{",1); return; }
        event("ax",id);
        char data[1024];
        size_t n=ax(data,id);
        reply(key,0,(const uint8_t *)data,n);
        return;
    }
    int ok=0;
    if (op==SG_TYPE) {
        event("type",id);
        ok=len==10 && !memcmp(text,"hello test",10);
    } else if (op==SG_TAP || op==SG_SWIPE) {
        event("touch",id);
        ok=op==SG_TAP ? x==0.5 && y==0.5 && ms==40 :
                        x==0.5 && y==0.8 && ex==0.5 && ey==0.2 && ms==16;
        if (op==SG_TAP && root()) {
            char path[1024];
            snprintf(path,sizeof path,"%s/devices/%s/tap",root(),id);
            FILE *file=fopen(path,"w");
            if (!file) abort();
            fclose(file);
        }
    }
    reply(key,ok && !mode("uncertain") ? 0 : 1,NULL,0);
}
struct video { pthread_t thread; atomic_int stop; sg_reply frame; uint64_t key; };
static void *pump(void *arg) {
    struct video *v=arg;
    const uint8_t jpeg[]={255,216,42,255,217};
    while (!atomic_load(&v->stop)) {
        v->frame(v->key,0,jpeg,sizeof jpeg);
        pause_ms(25);
    }
    v->frame(v->key,1,NULL,0);
    return NULL;
}
uintptr_t sg_video_start(uintptr_t handle,uint64_t key,sg_reply frame) {
    event("native-video",(char *)handle);
    event("stream",(char *)handle);
    struct video *v=calloc(1,sizeof *v);
    atomic_init(&v->stop,0);
    v->frame=frame;
    v->key=key;
    if (pthread_create(&v->thread,NULL,pump,v)) abort();
    return (uintptr_t)v;
}
void sg_video_stop(uintptr_t raw) {
    struct video *v=(struct video *)raw;
    atomic_store(&v->stop,1);
    pthread_join(v->thread,NULL);
    free(v);
}

#ifdef IPC
static void packet(const char *s) {
    size_t n=strlen(s);
    uint32_t size=htonl((uint32_t)n);
    fwrite(&size,4,1,stdout);
    fwrite(s,1,n,stdout);
    fflush(stdout);
}
int main(int argc,char **argv) {
    if (argc!=3) return 1;
    char buf[1024];
    snprintf(buf,sizeof buf,"{\"device\":\"%s\",\"mode\":\"%s\",\"protocol\":1}",argv[2],argv[1]);
    packet(buf);
    while (fgets(buf,sizeof buf,stdin)) {
        if (strstr(buf,"\"ax\"")) { ax(buf,argv[2]); packet(buf); }
        else packet("{\"ok\":true}");
    }
    return 0;
}
#endif
