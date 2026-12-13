#ifndef BNDROID_APPLICATION_PROTOCOL_H
#define BNDROID_APPLICATION_PROTOCOL_H
#include "../runtime-service/protocol.h"

#define ACTIVITY_DESCRIPTOR "android.app.IActivityManager"
#define APPLICATION_THREAD_DESCRIPTOR "android.app.IApplicationThread"
#define CALLBACK_DESCRIPTOR "android.os.IRemoteCallback"
#define APPLICATION_SERVICE "bndroid.application"
#define APPLICATION_DESCRIPTOR "org.bndroid.core.IApplicationControl"
#define APPLICATION_CONTEXT "u:object_r:bndroid_application_service:s0"
#define PREVIEW_SERVICE "bndroid.preview"
#define PREVIEW_DESCRIPTOR "org.bndroid.preview.ISurface"
#define PREVIEW_GRANT "org.bndroid.preview.IGrant"
#define APPLICATION_READY "bndroid.application.ready"

// Internal native-owner ABI; Android callers cannot reach these entry points.
bool bndroid_app_extras(const uint8_t *data, size_t size);
size_t bndroid_startup_extra(const uint8_t *data, size_t size, const uint8_t *sample, size_t length,
                             size_t offset, size_t tail, uint8_t key[128]);
bool bndroid_absent_broadcast(const char *package, const uint8_t *data, size_t size, const uint8_t *plain,
                              size_t length);
bool bndroid_broadcast_action(const char *package, const uint8_t *data, size_t size);
int32_t bndroid_app_authorize(uint32_t uid, uint32_t profile, uint64_t sequence);
int32_t bndroid_app_attach(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence,
                           uint64_t endpoint, uint64_t callback);
int32_t bndroid_app_ack(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence, uint64_t callback);
int32_t bndroid_app_begin_bind(uint64_t sequence, uint64_t endpoint);
int32_t bndroid_app_finish_bind(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence,
                                int64_t on_create_ns);
int32_t bndroid_app_launch(uint64_t sequence, uint64_t endpoint, uint64_t token, uint64_t callback);
int32_t bndroid_app_started(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence, uint64_t token,
                            uint64_t callback);
int32_t bndroid_app_redirect(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence,
                             uint64_t previous, uint64_t token, uint64_t callback);
enum { APP_STARTING = 7, APP_STARTED = 8, APP_DESTROYING = 11, APP_FINISHED = 12 };
enum {
    TASK_OPEN = 1,
    TASK_PARENT_PAUSED,
    TASK_PARENT_STOPPED,
    TASK_CHILD_RESUMED,
    TASK_CLOSE,
    TASK_CHILD_PAUSED,
    TASK_CHILD_STOPPED,
    TASK_CHILD_DESTROYED,
    TASK_PARENT_RESUMED,
    TASK_NEW_INTENT,
    TASK_INTENT_PAUSED,
    TASK_INTENT_RESUMED,
    TASK_REPLACE_PARENT,
    TASK_REPLACING_PAUSED,
    TASK_REPLACING_STOPPED,
    TASK_REPLACING_DESTROYED,
    TASK_REPLACEMENT_RESUMED
};
int32_t bndroid_app_task_event(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence,
                               uint64_t caller, uint64_t child, uint32_t event);
enum { FINISH_REQUEST = 1, FINISH_PAUSED, FINISH_STOPPED, FINISH_DESTROYED };
int32_t bndroid_app_finish_activity(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence,
                                    uint64_t token, uint32_t event);
int32_t bndroid_app_death(uint64_t sequence, uint64_t endpoint);
bool bndroid_app_finishing_reader(uint32_t pid, uint32_t uid, uint32_t profile, uint64_t sequence);
int32_t bndroid_app_snapshot(uint64_t output[5]);
#endif
