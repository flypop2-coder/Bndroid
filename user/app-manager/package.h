#ifndef BNDROID_PACKAGE_H
#define BNDROID_PACKAGE_H
#include "protocol.h"

#define PACKAGE_DESCRIPTOR "android.content.pm.IPackageManager"
#define PERMISSION_DESCRIPTOR "android.permission.IPermissionManager"

#define MAX_LOCAL_PROVIDERS 16
struct local_provider {
    char component[512], authorities[512];
    AParcel *info;
};
#define MAX_TASK_TARGETS 12
struct task_template {
    AParcel *data;
    int32_t token_at[3];
    int32_t slots;
};
struct task_target {
    char name[512];
    AParcel *info, *intent;
    struct task_template launch;
};
struct task_catalog {
    int32_t count;
    AParcel *cover, *stop, *resume;
    struct task_template child_pause, child_stop, child_destroy;
    struct task_target *targets;
};
struct package {
    const char *name, *launcher, *digest;
    int32_t target;
    int64_t version;
    AParcel *splits, *application, *info, *activity, *bind;
    bool launch_activity, screen;
    bool providers_published;
    int32_t provider_count;
    struct local_provider *providers;
    AParcel *instrumentation, *preview;
    AParcel *display, *settings, *scale;
    AParcel *launch, *pause, *stop, *destroy;
    struct task_catalog tasks;
};
binder_status_t package_publish_providers(struct package *pkg, AIBinder *app, const AParcel *in,
                                          AParcel *out);
binder_status_t package_provider(struct package *pkg, AIBinder *app, const AParcel *in, AParcel *out);
binder_status_t package_setting(struct package *pkg, transaction_code_t code, const AParcel *in,
                                AParcel *out);
binder_status_t package_replay(const AParcel *item, AIBinder *thread);
binder_status_t package_child(const struct task_template *step, AIBinder *thread, AIBinder *root,
                              AIBinder *token);
struct task_target *package_destination(struct package *pkg, AIBinder *app, AIBinder *root,
                                        const AParcel *in);
binder_status_t package_schedule(AParcel **item, AIBinder *thread);
binder_status_t package_report_optimization(AIBinder *application, const AParcel *in);
binder_status_t package_check_permission(const AParcel *in, AParcel *out);
bool package_load_splits(struct package *pkg);
void package_close(struct package *pkg);
binder_status_t package_publish(struct package *pkg, uint32_t pid, const AParcel *in, AParcel *out);
binder_status_t package_query(struct package *pkg, transaction_code_t code, const AParcel *in, AParcel *out,
                              int32_t uid);
binder_status_t package_permissions(struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out);
binder_status_t package_bind(struct package *pkg, AIBinder *thread, int64_t elapsed, int64_t uptime);
#endif
