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
#define MAX_TASK_TARGETS 24
#define SHARE_FILE_TYPES 5
#define SHARE_ALL ((2 << SHARE_FILE_TYPES) - 1)
struct task_template {
    AParcel *data, *intent_prefix;
    int32_t token_at[3];
    int32_t slots, field_at;
};
struct task_filter {
    AParcel *plain, *sample;
    int32_t extra_at, extra_length;
};
struct task_target {
    char name[512];
    AParcel *info;
    struct task_filter filter, single_top;
    bool reuse_top;
    struct task_template launch;
};
struct task_catalog {
    int32_t count;
    struct task_template cover, stop, resume, delivery, new_intent;
    AParcel *placeholder;
    struct task_template child_pause, child_stop, child_destroy;
    struct task_target *targets;
    struct task_filter reply, entry, share_filter;
    struct task_template share;
    AParcel *share_placeholder, *share_files[SHARE_FILE_TYPES];
    int32_t share_types;
};
struct task_call {
    struct task_target *target;
    AParcel *intent, *result;
    int32_t request;
    bool nested, reuse_top;
};
struct input_devices {
    AParcel *keyboard, *touch;
    bool keys[512];
};
#define MAX_SIGNING_CERTS 16
#define MAX_PERMISSION_INFO 128
#define MAX_DEVICE_FEATURES 16
struct certificate {
    int8_t *data;
    int32_t size;
};
struct named_item {
    char name[512];
    AParcel *info;
};
enum { RES_ACTIVITY, RES_SERVICE, RES_RECEIVER, RES_PROVIDER, RES_ACTION };
#define MAX_ACTIVITY_ROUTES 16
#define MAX_RESOLUTIONS (MAX_TASK_TARGETS + 5 + 3 * 16 + MAX_ACTIVITY_ROUTES)
struct activity_route {
    struct task_filter query, launch, delivery;
    struct task_target *target;
};
struct intent_resolution {
    int32_t kind, matches_default, component_index;
    AParcel *query, *single, *list;
    struct activity_route *route;
};
struct service_target {
    const struct named_item *installed;
    struct task_filter filter;
};
struct component_setting {
    char name[512];
    int32_t state;
};
struct manifest_receiver {
    const struct component_setting *component;
    AParcel *info, *compatibility;
    struct task_filter filter;
};
struct broadcast_route {
    const struct manifest_receiver *target;
    char action[256], identifier[256];
    bool scoped;
};
struct widget_metadata {
    const struct component_setting *component;
    int32_t count, selected;
    char (*keys)[512];
};
enum { CONTACTS_READ = 1, CONTACTS_WRITE = 2, CONTACTS_ACCOUNTS = 4 };
struct session_catalog {
    int32_t contact_grants, media_grants;
    AParcel *contacts;
    int32_t widget_count;
    struct widget_metadata *widgets;
    bool network_state, wake_lock, sync_settings, sync_stats, loopback, notifications;
    AParcel *empty_accounts;
    int32_t component_count;
    struct component_setting *components;
    struct task_filter broadcast[2];
    AParcel *receiver_compatibility;
    int32_t receiver_count;
    struct manifest_receiver *receivers;
    int32_t service_count;
    struct named_item *services;
    int32_t local_service_count;
    struct service_target *local_services;
    AParcel *compatibility;
    int32_t track_default, request_id_at, available_id_at;
    int32_t network_id, network_type;
    AParcel *network_request, *available_message;
    AParcel *network, *network_info, *capabilities, *link_properties;
    int32_t resolution_count;
    struct intent_resolution resolution[MAX_RESOLUTIONS];
    AParcel *packages, *applications, *source, *features;
    AParcel *storage, *volume, *battery;
    int32_t feature_count, cert_count, permission_count;
    struct {
        char name[128];
        int32_t version;
    } feature[MAX_DEVICE_FEATURES];
    struct {
        struct certificate raw, digest;
    } signer[MAX_SIGNING_CERTS];
    struct named_item *permissions;
};
struct package {
    const char *name, *launcher, *digest;
    int32_t target;
    int64_t version;
    AParcel *splits, *application, *info, *activity, *bind, *tick;
    AParcel *pending;
    uint32_t pending_pid;
    int32_t pending_total, pending_parts;
    bool launch_activity, screen;
    bool providers_published;
    int32_t provider_count;
    struct local_provider *providers;
    AParcel *instrumentation, *preview;
    AParcel *display, *insets, *size, *stable, *settings, *scale;
    AParcel *launch, *pause, *stop, *destroy;
    struct task_catalog tasks;
    struct input_devices devices;
    struct session_catalog catalog;
};
binder_status_t package_publish_providers(struct package *pkg, AIBinder *app, const AParcel *in,
                                          AParcel *out);
binder_status_t package_provider(struct package *pkg, AIBinder *app, const AParcel *in, AParcel *out);
binder_status_t package_setting(struct package *pkg, transaction_code_t code, const AParcel *in,
                                AParcel *out);
binder_status_t package_step(const struct task_template *step, AIBinder *thread, AIBinder *root,
                             AIBinder *token, const struct task_call *call);
bool package_destination(struct package *pkg, AIBinder *app, AIBinder *caller, const AParcel *in,
                         bool startup, struct task_call *call);
bool package_result(const struct task_catalog *catalog, struct task_call *call, const AParcel *in,
                    int32_t result, int32_t present);
void package_release_call(struct task_call *call);
int32_t package_share_types(struct package *pkg);
binder_status_t package_deliver_file(struct package *pkg, AIBinder *thread, AIBinder *token,
                                     int32_t kind, int32_t generation);
binder_status_t package_deliver_text(struct package *pkg, AIBinder *thread, AIBinder *token,
                                     const uint8_t *bytes, int32_t size);
binder_status_t package_schedule(AParcel **item, AIBinder *thread);
binder_status_t package_report_optimization(AIBinder *application, const AParcel *in);
binder_status_t package_check_permission(const struct package *pkg, transaction_code_t code,
                                         const AParcel *in, AParcel *out);
bool package_application_thread(AIBinder *app, const AParcel *in);
bool package_broadcast_intent(const struct package *pkg, const AParcel *in, struct broadcast_route *route,
                              AParcel **intent);
const struct named_item *package_service_intent(const struct session_catalog *catalog, const AParcel *in,
                                                AParcel **intent, bool stopping);
bool package_has_authority(const struct package *pkg, const char *authority);
bool package_load_splits(struct package *pkg);
void package_close(struct package *pkg);
binder_status_t package_publish(struct package *pkg, uint32_t pid, bool multipart, const AParcel *in,
                                AParcel *out);
binder_status_t package_query(struct package *pkg, transaction_code_t code, const AParcel *in, AParcel *out,
                              int32_t uid);
binder_status_t package_permissions(struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out);
binder_status_t package_bind(struct package *pkg, AIBinder *thread, int64_t elapsed, int64_t uptime);
#endif
