#define _GNU_SOURCE
#include "../../user/app-manager/protocol.h"
#include "activitythread-contract.h"
#include <errno.h>
#include <inttypes.h>
#include <pthread.h>
#include <fcntl.h>
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/syscall.h>
#include <sys/system_properties.h>
#include <time.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <unistd.h>

#define CHECK(x)                                                                                           \
    do {                                                                                                   \
        if (!(x)) {                                                                                        \
            fprintf(stderr, "ACTIVITY_THREAD_CLIENT_FAIL line=%d errno=%d\n", __LINE__, errno);            \
            exit(81);                                                                                      \
        }                                                                                                  \
    } while (0)
static atomic_bool done;
static bool preview;
static void *watchdog(void *unused) {
    (void)unused;
    for (int i = 0; i < (preview ? 9400 : 3400); ++i) {
        if (atomic_load(&done))
            return NULL;
        usleep(100000);
    }
    fputs("ACTIVITY_THREAD_CLIENT_TIMEOUT\n", stderr);
    _exit(82);
}
static void *create(void *state) { return state; }
static void destroy(void *state) { (void)state; }
static binder_status_t unused(AIBinder *b, transaction_code_t c, const AParcel *in, AParcel *out) {
    (void)b;
    (void)c;
    (void)in;
    (void)out;
    return STATUS_UNKNOWN_TRANSACTION;
}
static AIBinder *discover(struct platform_api *api, const char *name, const char *descriptor) {
    AIBinder *binder = NULL;
    for (int n = 0; n < 1000 && !binder; ++n) {
        binder = api->check(name);
        if (!binder)
            usleep(5000);
    }
    AIBinder_Class *type = AIBinder_Class_define(descriptor, create, destroy, unused);
    CHECK(binder && type && AIBinder_associateClass(binder, type));
    return binder;
}
static void status(AParcel *reply, binder_exception_t expected) {
    AStatus *value = NULL;
    CHECK(reply && AParcel_readStatusHeader(reply, &value) == STATUS_OK && value);
    CHECK(AStatus_getExceptionCode(value) == expected);
    AStatus_delete(value);
}
static bool preview_ready(bool final_only) {
    char value[PROP_VALUE_MAX];
    int length = __system_property_get(APPLICATION_READY, value);
    return (length == 8 && !strcmp(value, "finished")) ||
           (!final_only && length == 4 && !strcmp(value, "true"));
}

// A foreground app can finish between publishing its initial readiness
// and the controller's first query. Never miss a completed launch.
static bool wait_for_preview(void) {
    struct timespec start, now;
    if (clock_gettime(CLOCK_MONOTONIC, &start) != 0)
        return false;
    do {
        if (preview_ready(false))
            return true;
        usleep(50000);
    } while (clock_gettime(CLOCK_MONOTONIC, &now) == 0 && now.tv_sec - start.tv_sec < 300);
    return false;
}
#include "preview.h"

int main(int argc, char **argv) {
    preview = argc == 2 && (strcmp(argv[1], "--screen") == 0 || strcmp(argv[1], "--capture") == 0 ||
                            strcmp(argv[1], "--window") == 0);
    bool start = preview || (argc == 2 && strcmp(argv[1], "--activity") == 0);
    bool apk = start || (argc == 2 && strcmp(argv[1], "--bound") == 0);
    CHECK(apk || argc == 1);
    CHECK(setvbuf(stdout, NULL, _IOLBF, 0) == 0 && getuid() == 1002);
    pthread_t timeout;
    CHECK(pthread_create(&timeout, NULL, watchdog, NULL) == 0);
    struct platform_api api;
    CHECK(platform_api_open(&api));
    struct surface surface = {.api = &api, .fd = -1};
    if (preview)
        start_surface(&surface);
    AIBinder *activity = discover(&api, "activity", ACTIVITY_DESCRIPTOR);
    AIBinder_Class *type = AIBinder_Class_define(APPLICATION_THREAD_DESCRIPTOR, create, destroy, unused);
    AIBinder *fake = type ? AIBinder_new(type, NULL) : NULL;
    CHECK(fake);
    AParcel *request = NULL, *reply = NULL;
    CHECK(AIBinder_prepareTransaction(activity, &request) == STATUS_OK);
    CHECK(AParcel_writeStrongBinder(request, fake) == STATUS_OK &&
          AParcel_writeInt64(request, 1) == STATUS_OK);
    CHECK(AIBinder_transact(activity, ACTIVITY_ATTACH, &request, &reply, 0) == STATUS_OK);
    status(reply, EX_SECURITY);
    AParcel_delete(reply);
    reply = NULL;
    if (apk) {
        CHECK(AIBinder_prepareTransaction(activity, &request) == STATUS_OK);
        CHECK(AParcel_writeInt64(request, 1) == STATUS_OK && AParcel_writeInt64(request, 1) == STATUS_OK);
        CHECK(AIBinder_transact(activity, ACTIVITY_FINISH_ATTACH, &request, &reply, 0) == STATUS_OK);
        status(reply, EX_SECURITY);
        AParcel_delete(reply);
        reply = NULL;
    }
    AIBinder_decStrong(fake);
    AIBinder_decStrong(activity);
    CHECK(preview ? wait_for_preview() : platform_wait_property(APPLICATION_READY, "true", apk ? 300000 : 180000));
    AIBinder *control = discover(&api, APPLICATION_SERVICE, APPLICATION_DESCRIPTOR);
    CHECK(AIBinder_prepareTransaction(control, &request) == STATUS_OK &&
          AParcel_writeInt32(request, 1) == STATUS_OK);
    CHECK(AIBinder_transact(control, 1, &request, &reply, 0) == STATUS_OK);
    status(reply, EX_NONE);
    uint64_t state[5];
    for (size_t i = 0; i < 5; ++i)
        CHECK(AParcel_readUint64(reply, &state[i]) == STATUS_OK);
    CHECK(AParcel_getDataPosition(reply) == AParcel_getDataSize(reply));
    bool closing = preview && state[0] > APP_STARTED && state[0] <= APP_FINISHED;
    CHECK((closing || state[0] == (start ? APP_STARTED : apk ? 6 : 3)) &&
          state[1] > 0 && state[1] != (uint64_t)getpid() && state[2] == (preview ? surface.uid : 10000) && state[3] == 2 &&
          state[4] == 1);
    if (apk)
        printf("APK_CONTROL_OK pid=%d app_pid=%" PRIu64 " unauthorized_finish=1 phase=%" PRIu64 "\n",
               getpid(), state[1], state[0]);
    printf("ACTIVITY_THREAD_CLIENT_OK pid=%d uid=%u app_pid=%" PRIu64 " seq=%" PRIu64
           " unauthorized_attach=1 original_looper=1\n",
           getpid(), getuid(), state[1], state[4]);
    AParcel_delete(reply);
    if (preview) {
        surface.pid = (pid_t)state[1];
        serve_surface(&surface);
        // Surface release precedes ActivityThread's final Binder callback.
        // Keep the app alive until the manager has admitted that callback.
        CHECK(platform_wait_property(APPLICATION_READY, "finished", 30000));
        printf("APK_LIFECYCLE_COMPLETE pid=%d app_pid=%" PRIu64 " seq=%" PRIu64 "\n", getpid(), state[1],
               state[4]);
    }
    AIBinder_decStrong(control);
    atomic_store(&done, true);
    CHECK(pthread_join(timeout, NULL) == 0);
    return 0;
}
