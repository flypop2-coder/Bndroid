#define _GNU_SOURCE
#include "package.h"
#include "parcel.h"
#include "offline.h"
#include "clipboard.h"
#include "notification.h"
#include "content.h"
#include "receivers.h"
#include "services.h"
#include "alarms.h"
#include "senders.h"
#include <time.h>
#include "activitythread-contract.h"
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/system_properties.h>
#include <unistd.h>

// Seven subordinate Activities plus the root. The Rust owner independently
// checks depth, token identity and the expected acknowledgement at each step.
#define MAX_VISITS 7
struct display_preferences {
    bool show_when_locked, turn_screen_on;
};

struct visit {
    struct display_preferences display;
    struct task_call call;
    AIBinder *token;
    uint32_t number;
    bool child_on_top;
};

struct manager {
    struct platform_api api;
    struct package pkg;
    struct offline_services offline;
    struct clipboard clipboard;
    struct notification notification;
    struct content content;
    struct receivers receivers;
    struct service_book services;
    bool pause_pending, home_ready;
#if BNDROID_APK_PAIR
    int32_t inbox_generation, inbox_kind;
#endif
    enum { SHELL_ACTIVE, SHELL_PAUSING, SHELL_STOPPING, SHELL_PARKED, SHELL_RESUMING } overview;
    struct alarms alarms;
    struct senders senders;
    int64_t elapsed, uptime;
    AIBinder *application, *callback;
    AIBinder *token, *client, *started, *display, *window, *listener, *settings, *user;
    int64_t display_events;
    AParcel *task_description, *size_configurations;
    bool looked_up_display, resumed, touch_mode;
    AIBinder *grant, *ime, *ime_client, *input_connection;
    AIBinder *input, *input_listener;
    bool input_seen[2];
    AIBinder *tasks;
    AIBinder_Class *activity_token_type;
    // token remains the template token. A replacement root has its own
    // live token and callback. No permission or child result is inherited.
    struct task_call pending_launch, pending_intent;
    uint32_t queued_pid, queued_uid, queued_profile;
    AIBinder *replacement, *replacement_started;
    const char *root_name;
    bool early_finish, destroying_entry, retiring, promoting;
    struct display_preferences root_display;
    struct visit stack[MAX_VISITS];
    uint32_t depth, visits;
    AIBinder_Class *thread_type, *finish_type;
    AIBinder_DeathRecipient *death;
    uint64_t sequence; // immutable for this manager/endpoint lifetime
    bool exit_on_death, dead, failed;
};
static void *create(void *state) { return state; }
static void destroy(void *state) { (void)state; }
static binder_status_t unused(AIBinder *b, transaction_code_t c, const AParcel *in, AParcel *out) {
    (void)b;
    (void)c;
    (void)in;
    (void)out;
    return STATUS_UNKNOWN_TRANSACTION;
}
static bool peer(struct manager *m, uint32_t *pid, uint32_t *uid, uint32_t *profile) {
    const char *sid = m->api.calling_sid(), *prefix = "u:r:bndroid_profile_";
    size_t length = strlen(prefix);
    if (!sid || strncmp(sid, prefix, length) != 0 || sid[length] < '0' || sid[length] > '7' ||
        strcmp(sid + length + 1, ":s0") != 0)
        return false;
    *profile = (uint32_t)(sid[length] - '0');
    *pid = (uint32_t)AIBinder_getCallingPid();
    *uid = (uint32_t)AIBinder_getCallingUid();
    return true;
}
static int64_t millis(clockid_t clock) {
    struct timespec t;
    if (clock_gettime(clock, &t) != 0)
        return -1;
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static AIBinder *root_token(struct manager *m) { return m->root_name ? m->replacement : m->token; }
static binder_status_t schedule_visit(struct manager *m, struct task_call *call);
static binder_status_t finish_step(struct manager *m, uint32_t event);
static bool app_caller(struct manager *m, bool oneway);
static binder_status_t ping(AIBinder *application, AIBinder *callback) {
    AParcel *request = NULL, *response = NULL;
    binder_status_t result = AIBinder_prepareTransaction(application, &request);
    if (result == STATUS_OK)
        result = AParcel_writeInt32(request, 1);
    if (result == STATUS_OK)
        result = AParcel_writeStrongBinder(request, callback);
    if (result == STATUS_OK)
        result = AIBinder_transact(application, APPLICATION_PING, &request, &response, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (response)
        AParcel_delete(response);
    return result;
}
static void died(void *cookie) {
    struct manager *m = cookie;
    uint64_t state[5];
    if (bndroid_app_snapshot(state) != 0 ||
        bndroid_app_death(m->sequence, (uintptr_t)m->application) != 0) {
        m->failed = true;
        return;
    }
    m->dead = true;
    if (!services_empty(&m->services) || state[0] != (m->pkg.screen            ? APP_FINISHED
                                                      : m->pkg.launch_activity ? APP_STARTED
                                                      : m->pkg.name            ? 6
                                                                               : 3)) {
        fprintf(stderr, "APPLICATION_DIED_EARLY phase=%" PRIu64 "\n", state[0]);
        m->failed = true;
        return;
    }
    // A resident manager must not publish readiness for a dead application.
    if (__system_property_set(APPLICATION_READY, "") != 0) {
        m->failed = true;
        return;
    }
    printf("ACTIVITY_THREAD_DEAD pid=%" PRIu64 " uid=%" PRIu64 " profile=%" PRIu64 " seq=%" PRIu64 "\n",
           state[1], state[2], state[3], state[4]);
}
static binder_status_t callback(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                AParcel *out) {
    (void)out;
    struct manager *m = AIBinder_getUserData(binder);
    uint32_t pid, uid, profile;
    int32_t present;
    if (code != CALLBACK_RESULT)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!peer(m, &pid, &uid, &profile) || AParcel_readInt32(in, &present) != STATUS_OK || present != 0 ||
        AParcel_getDataPosition(in) != AParcel_getDataSize(in))
        return STATUS_BAD_VALUE;
    if (binder == m->started && m->early_finish) {
        // This ping is ordered after the complete launcher transaction.
        // The Activity finished in onCreate, before a window or a resume.
        uint64_t state[5];
        if (m->destroying_entry || m->root_name || !m->pending_launch.target || m->resumed ||
            bndroid_app_snapshot(state) != 0 || state[0] != APP_STARTING || state[2] != uid ||
            state[3] != profile || pid != 0)
            return STATUS_PERMISSION_DENIED;
        m->destroying_entry = true;
        if (package_step(&m->pkg.tasks.child_destroy, m->application, m->token, m->token, NULL) !=
            STATUS_OK) {
            m->failed = true;
            return STATUS_FAILED_TRANSACTION;
        }
        printf("APK_ENTRY_DESTROY_REQUEST seq=%" PRIu64 "\n", m->sequence);
        return STATUS_OK;
    }
    if (binder == (m->root_name ? m->replacement_started : m->started)) {
        uint64_t state[5];
        if (!m->looked_up_display || (m->pkg.screen && !m->resumed) || bndroid_app_snapshot(state) != 0 ||
            bndroid_app_started(pid, uid, profile, m->sequence, (uintptr_t)root_token(m),
                                (uintptr_t)binder) != 0)
            return STATUS_PERMISSION_DENIED;
        printf("APK_ACTIVITY_STARTED pid=%" PRIu64 " uid=%u seq=%" PRIu64
               " launcher=%s display=0 callback_pid=%u\n",
               state[1], uid, m->sequence, m->pkg.launcher, pid);
        if (m->pending_launch.target && schedule_visit(m, &m->pending_launch) != STATUS_OK) {
            m->failed = true;
            return STATUS_FAILED_TRANSACTION;
        }
        if (__system_property_set(APPLICATION_READY, "true") != 0) {
            m->failed = true;
            return STATUS_FAILED_TRANSACTION;
        }
        return STATUS_OK;
    }
    if (bndroid_app_ack(pid, uid, profile, m->sequence, (uintptr_t)binder) != 0)
        return STATUS_PERMISSION_DENIED;
    uint64_t state[5];
    if (bndroid_app_snapshot(state) != 0) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    printf("ACTIVITY_THREAD_LOOPER_OK pid=%" PRIu64 " uid=%u profile=%u seq=%" PRIu64
           " callback_pid=%u original_handler=1\n",
           state[1], uid, profile, state[4], pid);
    if (m->pkg.name) {
        // Only this manager can set the one-shot decision on this attached
        // process. The kernel permits private loopback and, only in a
        // mapped boot, the endpoints selected by the launcher.
        const int set_app_loopback = 0x424e4c50;
        if (bndroid_app_begin_bind(m->sequence, (uintptr_t)m->application) != 0 ||
            prctl(set_app_loopback, (unsigned long)state[1], (unsigned long)m->pkg.catalog.loopback, 0UL, 0UL) ||
            package_bind(&m->pkg, m->application, m->elapsed, m->uptime) != STATUS_OK) {
            m->failed = true;
            return STATUS_FAILED_TRANSACTION;
        }
        printf("APK_BIND_SENT pid=%" PRIu64 " uid=%u seq=%" PRIu64 " package=%s\n", state[1], uid, state[4],
               m->pkg.name);
    } else if (__system_property_set(APPLICATION_READY, "true") != 0) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    return STATUS_OK;
}
static binder_status_t finish(struct manager *m, const AParcel *in, AParcel *out) {
    uint32_t pid, uid, profile;
    int64_t sequence, on_create_ns;
    uint64_t state[5];
    if (!peer(m, &pid, &uid, &profile) || bndroid_app_snapshot(state) != 0 || !pid || uid != state[2] ||
        profile != state[3])
        return platform_status(out, EX_SECURITY);
    if (AParcel_readInt64(in, &sequence) != STATUS_OK ||
        AParcel_readInt64(in, &on_create_ns) != STATUS_OK || sequence <= 0 ||
        AParcel_getDataPosition(in) != AParcel_getDataSize(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (m->pkg.provider_count && !m->pkg.providers_published)
        return platform_status(out, EX_ILLEGAL_STATE);
    int admitted = bndroid_app_finish_bind(pid, uid, profile, (uint64_t)sequence, on_create_ns);
    if (admitted != 0)
        return platform_status(out, admitted == 1 ? EX_SECURITY : EX_ILLEGAL_STATE);
    printf("APK_BOUND pid=%u uid=%u seq=%" PRId64 " package=%s on_create_ns=%" PRId64 "\n", pid, uid,
           sequence, m->pkg.name, on_create_ns);
    if (m->pkg.launch_activity) {
        // The two one-way transactions target the same application endpoint.
        // The second callback runs on the main Looper after launch and start.
        if (bndroid_app_launch(m->sequence, (uintptr_t)m->application, (uintptr_t)m->token,
                               (uintptr_t)m->started) != 0 ||
            package_schedule(&m->pkg.launch, m->application) != STATUS_OK ||
            ping(m->application, m->started) != STATUS_OK) {
            m->failed = true;
            return platform_status(out, EX_ILLEGAL_STATE);
        }
        printf("APK_ACTIVITY_SENT pid=%u uid=%u seq=%" PRId64 " launcher=%s\n", pid, uid, sequence,
               m->pkg.launcher);
    } else if (__system_property_set(APPLICATION_READY, "true") != 0) {
        m->failed = true;
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    return platform_status(out, EX_NONE);
}
static binder_status_t attach(AIBinder *binder, transaction_code_t code, const AParcel *in, AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    uint32_t pid, uid, profile;
    if (code == ACTIVITY_FINISH_ATTACH && m->pkg.name)
        return finish(m, in, out);
    if (m->pkg.name &&
        (code == ACTIVITY_MEMORY || code == ACTIVITY_PROCESSES || code == ACTIVITY_HISTORY)) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return process_query(&m->pkg, m->resumed, m->uptime, code, in, out);
    }
    if ((code == ACTIVITY_RECEIVER || code == ACTIVITY_UNREGISTER || code == ACTIVITY_BROADCAST) &&
        m->pkg.name) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return receivers_update(&m->receivers, &m->pkg, m->application, code, in, out);
    }
    if (m->pkg.screen && services_handles(code)) {
        bool callback = code == ACTIVITY_SERVICE_DONE;
        if (!app_caller(m, callback))
            return callback ? STATUS_PERMISSION_DENIED : platform_status(out, EX_SECURITY);
        AIBinder *tokens[MAX_VISITS + 1] = {root_token(m)};
        for (uint32_t i = 0; i < m->depth; ++i)
            tokens[i + 1] = m->stack[i].token;
        binder_status_t status = services_query(&m->services, tokens, m->depth + 1, code, in, out);
        if (m->services.failed)
            m->failed = true;
        if (callback && m->pause_pending && status == STATUS_OK && services_empty(&m->services)) {
            m->pause_pending = false;
            if (finish_step(m, FINISH_REQUEST) != STATUS_OK)
                m->failed = true;
        }
        return m->failed ? STATUS_FAILED_TRANSACTION : status;
    }
    if (m->pkg.name && senders_handle(code)) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return senders_query(&m->senders, &m->receivers, &m->pkg, m->application, code, in, out);
    }
    if (code == ACTIVITY_PUBLISH_PROVIDERS && m->pkg.name) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return package_publish_providers(&m->pkg, m->application, in, out);
    }
    if (code == ACTIVITY_PROVIDER && m->pkg.name) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return package_provider(&m->pkg, m->application, in, out);
    }
    if ((code == ACTIVITY_CURRENT_USER || code == ACTIVITY_MONKEY) && m->pkg.name) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        if (AParcel_getDataPosition(in) != AParcel_getDataSize(in))
            return STATUS_BAD_VALUE;
        binder_status_t result = platform_status(out, EX_NONE);
        return result == STATUS_OK ? AParcel_writeInt32(out, 0) : result;
    }
    if (code == ACTIVITY_OPTIMIZATION && m->pkg.name) {
        if (!app_caller(m, true))
            return STATUS_PERMISSION_DENIED;
        return package_report_optimization(m->application, in);
    }
    if ((code == ACTIVITY_CHECK_DEVICE || code == ACTIVITY_CHECK_PERMISSION) && m->pkg.name) {
        if (!app_caller(m, false))
            return platform_status(out, EX_SECURITY);
        return package_check_permission(&m->pkg, code, in, out);
    }
    if (code == ACTIVITY_FROZEN && m->pkg.name) {
        if (!app_caller(m, true))
            return STATUS_PERMISSION_DENIED;
        int32_t values[4];
        for (size_t i = 0; i < 4; i++)
            if (AParcel_readInt32(in, &values[i]) != STATUS_OK)
                return STATUS_BAD_VALUE;
        if (AParcel_getDataPosition(in) != AParcel_getDataSize(in))
            return STATUS_BAD_VALUE;
        printf("APK_BINDER_REPORT values=%d,%d,%d,%d\n", values[0], values[1], values[2], values[3]);
        return STATUS_OK;
    }
    if (code != ACTIVITY_ATTACH) {
        fprintf(stderr, "APK_ACTIVITY_MANAGER_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (m->pkg.name && !m->pkg.bind)
        return platform_status(out, EX_ILLEGAL_STATE);
    AIBinder *application = NULL;
    int64_t sequence;
    if (!peer(m, &pid, &uid, &profile))
        return platform_status(out, EX_SECURITY);
    if (AParcel_readStrongBinder(in, &application) != STATUS_OK || !application ||
        AParcel_readInt64(in, &sequence) != STATUS_OK || sequence <= 0 ||
        AParcel_getDataPosition(in) != AParcel_getDataSize(in)) {
        if (application)
            AIBinder_decStrong(application);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    int admitted = bndroid_app_attach(pid, uid, profile, (uint64_t)sequence, (uintptr_t)application,
                                      (uintptr_t)m->callback);
    if (admitted != 0) {
        AIBinder_decStrong(application);
        return platform_status(out, admitted == 1 ? EX_SECURITY : EX_ILLEGAL_STATE);
    }
    m->application = application;
    m->services.app = application;
    m->services.pkg = &m->pkg;
    if (m->pkg.name) {
        m->elapsed = millis(CLOCK_BOOTTIME);
        m->uptime = millis(CLOCK_MONOTONIC);
        if (m->elapsed < 0 || m->uptime < 0) {
            m->failed = true;
            return platform_status(out, EX_ILLEGAL_STATE);
        }
    }
    if (!AIBinder_associateClass(application, m->thread_type) ||
        AIBinder_linkToDeath(application, m->death, m) != STATUS_OK) {
        m->failed = true;
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    binder_status_t result = ping(application, m->callback);
    if (result != STATUS_OK) {
        m->failed = true;
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    printf("ACTIVITY_THREAD_ATTACHED pid=%u uid=%u profile=%u seq=%" PRIu64 "\n", pid, uid, profile,
           (uint64_t)sequence);
    return platform_status(out, EX_NONE);
}
static binder_status_t query(AIBinder *binder, transaction_code_t code, const AParcel *in, AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    int32_t version;
    const char *sid = m->api.calling_sid();
    if (!sid || m->api.check_access(sid, APPLICATION_CONTEXT, "service_manager", "find", NULL) != 0)
        return platform_status(out, EX_SECURITY);
    if ((code == 2 || code == 5 || (code == 3 && m->pkg.launch_activity) || (code == 4 && m->pkg.screen)) &&
        m->pkg.name) {
        uint32_t pid, uid, profile;
        if (!peer(m, &pid, &uid, &profile) || !pid || uid != 1003 || profile != 4)
            return platform_status(out, EX_SECURITY);
        if (code == 3 || code == 4) {
            uint64_t state[5];
            if (AParcel_getDataPosition(in) != AParcel_getDataSize(in) ||
                bndroid_app_snapshot(state) != 0 || state[0] != 1 || m->pkg.bind)
                return platform_status(out, EX_ILLEGAL_STATE);
            binder_status_t result = platform_status(out, EX_NONE);
            if (code == 4)
                return result == STATUS_OK ? AParcel_writeStrongBinder(out, m->grant) : result;
            if (result == STATUS_OK)
                result = AParcel_writeStrongBinder(out, m->token);
            if (result == STATUS_OK)
                result = AParcel_writeStrongBinder(out, m->client);
            if (result == STATUS_OK)
                result = AParcel_writeStrongBinder(out, m->settings);
            return result;
        }
        return package_publish(&m->pkg, pid, code == 5, in, out);
    }
    if (code != 1)
        return STATUS_UNKNOWN_TRANSACTION;
    if (AParcel_readInt32(in, &version) != STATUS_OK || version != 1 ||
        AParcel_getDataPosition(in) != AParcel_getDataSize(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    uint64_t state[5];
    if (bndroid_app_snapshot(state) != 0)
        return platform_status(out, EX_ILLEGAL_STATE);
    binder_status_t result = platform_status(out, EX_NONE);
    for (size_t i = 0; i < 5 && result == STATUS_OK; ++i)
        result = AParcel_writeUint64(out, state[i]);
    return result;
}
static bool app_caller(struct manager *m, bool oneway) {
    uint32_t pid, uid, profile;
    uint64_t state[5];
    return peer(m, &pid, &uid, &profile) && bndroid_app_snapshot(state) == 0 &&
           (state[0] >= 5 && state[0] <= APP_DESTROYING) && uid == state[2] && profile == state[3] &&
           (pid == state[1] || (oneway && pid == 0));
}
static bool finishing_reader(struct manager *m) {
    uint32_t pid, uid, profile;
    return peer(m, &pid, &uid, &profile) && bndroid_app_finishing_reader(pid, uid, profile, m->sequence);
}

static binder_status_t packages(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, code == PM_NOTIFY_USE)) {
        // Final Activity destruction races with worker threads draining the app.
        // Do not extend the lifetime of mutation or one-way transactions.
        bool metadata = code == PM_PACKAGE_INFO || code == PM_APPLICATION_INFO || code == PM_PACKAGE_UID ||
                        code == PM_PACKAGE_GIDS || code == PM_ACTIVITY_INFO || code == PM_SERVICE_INFO ||
                        code == PM_RECEIVER_INFO || code == PM_PROVIDER_INFO ||
                        code == PM_CHECK_PERMISSION || code == PM_CHECK_UID_PERMISSION;
        if (!metadata || !finishing_reader(m))
            return platform_status(out, EX_SECURITY);
        printf("APK_FINAL_METADATA code=%u\n", code);
    }
    return package_query(&m->pkg, code, in, out, AIBinder_getCallingUid());
}
static binder_status_t permissions(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                   AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    uint32_t pid, uid, profile;
    bool check = code == PERMISSION_CHECK_UID || code == PERMISSION_CHECK || code == PERMISSION_FLAGS ||
                 code == PERMISSION_RATIONALE || code == PERMISSION_REVOKED;
    if (!peer(m, &pid, &uid, &profile) || !pid ||
        (!(uid == 1003 && profile == 4 && code == PERMISSION_SPLITS) && !app_caller(m, false) &&
         !(check && bndroid_app_finishing_reader(pid, uid, profile, m->sequence))))
        return platform_status(out, EX_SECURITY);
    return package_permissions(&m->pkg, code, in, out);
}
static AIBinder *endpoint(struct manager *m, const char *name, AIBinder_Class_onTransact handler) {
    AIBinder_Class *type = AIBinder_Class_define(name, create, destroy, handler);
    AIBinder *binder = type ? AIBinder_new(type, m) : NULL;
    if (binder)
        m->api.request_sid(binder, true);
    return binder;
}

#define TRY(expr)                                                                                          \
    do {                                                                                                   \
        binder_status_t result_ = (expr);                                                                  \
        if (result_ != STATUS_OK)                                                                          \
            return result_;                                                                                \
    } while (0)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

static binder_status_t offline_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                           AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    return offline_query(&m->offline, &m->pkg, binder, code, in, out);
}

static binder_status_t clipboard_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                             AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    return clipboard_query(&m->clipboard, m->pkg.name, code, in, out, millis(CLOCK_REALTIME));
}

static binder_status_t notification_transaction(AIBinder *binder, transaction_code_t code,
                                                const AParcel *in, AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    m->notification.enabled = m->pkg.catalog.notifications;
    return notification_query(&m->notification, m->pkg.name, code, in, out, millis(CLOCK_REALTIME));
}

static binder_status_t content_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                           AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    return content_query(&m->content, &m->pkg, code, in, out);
}

static binder_status_t alarm_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                         AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    return alarm_query(&m->alarms, &m->senders, binder, m->pkg.name, code, in, out);
}

static bool start_offline_services(struct manager *m) {
    m->senders.type = AIBinder_Class_define("android.content.IIntentSender", create, destroy, unused);
    if (!m->senders.type)
        return false;
    m->alarms.service = endpoint(m, "android.app.IAlarmManager", alarm_transaction);
    m->alarms.completion = endpoint(m, "android.app.IAlarmCompleteListener", alarm_transaction);
    m->alarms.listener_type = AIBinder_Class_define("android.app.IAlarmListener", create, destroy, unused);
    if (!m->alarms.service || !m->alarms.completion || !m->alarms.listener_type ||
        m->api.add(m->alarms.service, "alarm") != EX_NONE)
        return false;
    m->content.service = endpoint(m, "android.content.IContentService", content_transaction);
    m->content.observer_type =
        AIBinder_Class_define("android.database.IContentObserver", create, destroy, unused);
    if (!m->content.service || !m->content.observer_type ||
        m->api.add(m->content.service, "content") != EX_NONE)
        return false;
    m->notification.preview = m->pkg.screen;
    m->notification.service = endpoint(m, "android.app.INotificationManager", notification_transaction);
    m->notification.callback_type =
        AIBinder_Class_define("android.app.ITransientNotificationCallback", create, destroy, unused);
    if (!m->notification.service || !m->notification.callback_type ||
        m->api.add(m->notification.service, "notification") != EX_NONE)
        return false;
    m->clipboard.service = endpoint(m, "android.content.IClipboard", clipboard_transaction);
    m->clipboard.listener_type =
        AIBinder_Class_define("android.content.IOnPrimaryClipChangedListener", create, destroy, unused);
    if (!m->clipboard.service || !m->clipboard.listener_type ||
        m->api.add(m->clipboard.service, "clipboard") != EX_NONE)
        return false;
    struct offline_services *s = &m->offline;
    s->jobs = endpoint(m, "android.app.job.IJobScheduler", offline_transaction);
    s->shortcuts = endpoint(m, "android.content.pm.IShortcutService", offline_transaction);
    if (!s->jobs || !s->shortcuts || m->api.add(s->jobs, "jobscheduler") != EX_NONE ||
        m->api.add(s->shortcuts, "shortcut") != EX_NONE)
        return false;
    s->accounts = endpoint(m, "android.accounts.IAccountManager", offline_transaction);
    s->profiles = endpoint(m, "android.content.pm.ICrossProfileApps", offline_transaction);
    s->response_type =
        AIBinder_Class_define("android.accounts.IAccountManagerResponse", create, destroy, unused);
    if (!s->accounts || !s->profiles || !s->response_type ||
        m->api.add(s->accounts, "account") != EX_NONE ||
        m->api.add(s->profiles, "crossprofileapps") != EX_NONE)
        return false;
    s->restrictions = endpoint(m, "android.content.IRestrictionsManager", offline_transaction);
    s->ui_mode = endpoint(m, "android.app.IUiModeManager", offline_transaction);
    if (!s->restrictions || !s->ui_mode || m->api.add(s->restrictions, "restrictions") != EX_NONE ||
        m->api.add(s->ui_mode, "uimode") != EX_NONE)
        return false;
    s->roles = endpoint(m, "android.app.role.IRoleManager", offline_transaction);
    s->text = endpoint(m, "com.android.internal.textservice.ITextServicesManager", offline_transaction);
    if (!s->roles || !s->text || m->api.add(s->roles, "role") != EX_NONE ||
        m->api.add(s->text, "textservices") != EX_NONE)
        return false;
    s->uri_grants = endpoint(m, "android.app.IUriGrantsManager", offline_transaction);
    if (!s->uri_grants || m->api.add(s->uri_grants, "uri_grants") != EX_NONE)
        return false;
    s->widgets = endpoint(m, "com.android.internal.appwidget.IAppWidgetService", offline_transaction);
    if (!s->widgets || m->api.add(s->widgets, "appwidget") != EX_NONE)
        return false;
    s->mount = endpoint(m, "android.os.storage.IStorageManager", offline_transaction);
    s->battery = endpoint(m, "com.android.internal.app.IBatteryStats", offline_transaction);
    s->properties = endpoint(m, "android.os.IBatteryPropertiesRegistrar", offline_transaction);
    if (!s->mount || !s->battery || !s->properties || m->api.add(s->mount, "mount") != EX_NONE ||
        m->api.add(s->battery, "batterystats") != EX_NONE ||
        m->api.add(s->properties, "batteryproperties") != EX_NONE)
        return false;
    // SystemServiceRegistry constructs PowerManager only after resolving both services.
    s->thermal = endpoint(m, "android.os.IThermalService", offline_transaction);
    s->thermal_type = AIBinder_Class_define("android.os.IThermalStatusListener", create, destroy, unused);
    if (!s->thermal || !s->thermal_type || m->api.add(s->thermal, "thermalservice") != EX_NONE)
        return false;
    s->power = endpoint(m, "android.os.IPowerManager", offline_transaction);
    if (!s->power || m->api.add(s->power, "power") != EX_NONE)
        return false;
    s->ops = endpoint(m, "com.android.internal.app.IAppOpsService", offline_transaction);
    s->legacy = endpoint(m, "android.permission.ILegacyPermissionManager", offline_transaction);
    s->stats = endpoint(m, "android.net.INetworkStatsService", offline_transaction);
    s->connectivity = endpoint(m, "android.net.IConnectivityManager", offline_transaction);
    s->messenger_type = AIBinder_Class_define("android.os.IMessenger", create, destroy, unused);
    return s->ops && s->legacy && s->stats && s->connectivity && s->messenger_type &&
           m->api.add(s->ops, "appops") == EX_NONE &&
           m->api.add(s->legacy, "legacy_permission") == EX_NONE &&
           m->api.add(s->stats, "netstats") == EX_NONE &&
           m->api.add(s->connectivity, "connectivity") == EX_NONE;
}

// Task descriptions and resource size buckets are read-only opaque platform
// parcelables. They cannot grant authority or select a task.
static binder_status_t retain_record(const AParcel *in, AParcel **slot) {
    int32_t at = AParcel_getDataPosition(in), size = AParcel_getDataSize(in) - at;
    if (at < 0 || size < 4 || size > 65536)
        return STATUS_BAD_VALUE;
    AParcel *value = AParcel_create();
    if (!value)
        return STATUS_NO_MEMORY;
    binder_status_t status = AParcel_appendFrom(in, value, at, size);
    if (status != STATUS_OK) {
        AParcel_delete(value);
        return status;
    }
    if (*slot)
        AParcel_delete(*slot);
    *slot = value;
    return STATUS_OK;
}

static bool same_token(AIBinder *token, AIBinder *expected) {
    return token && expected && !AIBinder_lt(token, expected) && !AIBinder_lt(expected, token);
}

static struct visit *top_visit(struct manager *m) { return m->depth ? &m->stack[m->depth - 1] : NULL; }

// During a transition the newest record is retained until the immediate
// parent acknowledges resume. The visible token can already be that parent.
static uint32_t top_index(struct manager *m) {
    struct visit *v = top_visit(m);
    return v && !v->child_on_top ? m->depth - 1 : m->depth;
}

static AIBinder *top_token(struct manager *m) {
    uint32_t top = top_index(m);
    return top ? m->stack[top - 1].token : root_token(m);
}

static void pop_visit(struct manager *m) {
    struct visit *v = top_visit(m);
    if (!v)
        return;
    package_release_call(&v->call);
    AIBinder_decStrong(v->token);
    *v = (struct visit){0};
    --m->depth;
}

static bool task_admit(struct manager *m, uint32_t event) {
    uint32_t pid, uid, profile;
    struct visit *v = top_visit(m);
    return v && peer(m, &pid, &uid, &profile) &&
           bndroid_app_task_event(pid, uid, profile, m->sequence, (uintptr_t)top_token(m),
                                  (uintptr_t)v->token, event) == 0;
}

// Retain the original task record and its result recipient. The second
// Intent is owned by the manager until the same token acknowledges resume.
static binder_status_t deliver_top(struct manager *m, uint32_t event, AParcel *out) {
    uint32_t pid, uid, profile;
    AIBinder *token = top_token(m);
    struct task_call *call = &m->pending_intent;
    if (!call->target || !peer(m, &pid, &uid, &profile) ||
        bndroid_app_task_event(pid, uid, profile, m->sequence, (uintptr_t)token, (uintptr_t)token,
                               event) != 0)
        return event == TASK_INTENT_RESUMED ? STATUS_INVALID_OPERATION : platform_status(out, EX_ILLEGAL_STATE);
    printf("APK_NEW_INTENT seq=%" PRIu64 " depth=%u step=%u\n", m->sequence, m->depth, event);
    if (event == TASK_INTENT_RESUMED) {
        package_release_call(call);
        m->resumed = true;
        return STATUS_OK;
    }
    m->resumed = false;
    bool paused = event == TASK_INTENT_PAUSED;
    const struct task_catalog *tasks = &m->pkg.tasks;
    const struct task_template *step = paused ? &tasks->new_intent : &tasks->cover;
    if (package_step(step, m->application, m->token, token, call) != STATUS_OK) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    TRY(platform_status(out, EX_NONE));
    return paused ? STATUS_OK : AParcel_writeInt32(out, 3); // START_DELIVERED_TO_TOP
}

static binder_status_t task_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                        AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    if (code != TASK_START) {
        fprintf(stderr, "APK_TASK_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    struct task_call call = {0};
    AIBinder *caller = top_token(m);
    uint64_t state[5];
    bool starting = !m->resumed && !m->depth && !m->root_name && !m->pending_launch.target &&
                    m->pkg.screen && !bndroid_app_snapshot(state) && state[0] == APP_STARTING;
    const char *top = m->depth ? top_visit(m)->call.target->name
                              : (m->root_name ? m->root_name : m->pkg.launcher);
    bool accepted = !m->pending_launch.target && !m->pending_intent.target && (starting || m->resumed) &&
                    package_destination(&m->pkg, m->application, caller, in, starting, &call);
    bool same = accepted && !strcmp(top, call.target->name);
    if (same && !starting && call.reuse_top && call.request == -1) {
        m->pending_intent = call;
        binder_status_t status = deliver_top(m, TASK_NEW_INTENT, out);
        if (m->resumed)
            package_release_call(&m->pending_intent);
        return status;
    }
    // A same-token result request cannot be redirected to the original
    // caller. Until cancellation is implemented, reject it without a push.
    if (!accepted || (same && (starting || call.reuse_top)) || m->depth == MAX_VISITS ||
        m->visits == UINT32_MAX) {
        package_release_call(&call);
        if (starting)
            printf("APK_ENTRY_REJECTED seq=%" PRIu64 " targets=%d\n", m->sequence, m->pkg.tasks.count);
        printf("APK_TASK_REJECTED seq=%" PRIu64 "\n", m->sequence);
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeInt32(out, -92); // START_CLASS_NOT_FOUND
    }
    if (starting) {
        if (!peer(m, &m->queued_pid, &m->queued_uid, &m->queued_profile) || !m->queued_pid) {
            package_release_call(&call);
            return platform_status(out, EX_SECURITY);
        }
        m->pending_launch = call;
        printf("APK_ENTRY_QUEUED seq=%" PRIu64 " nested=%d result=%d\n", m->sequence, call.nested,
               call.request >= 0);
    } else {
        binder_status_t result = schedule_visit(m, &call);
        package_release_call(&call);
        if (result != STATUS_OK)
            return platform_status(out, EX_ILLEGAL_STATE);
    }
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(out, 0);
}

static binder_status_t schedule_visit(struct manager *m, struct task_call *call) {
    if (!m->resumed || !call->target || m->depth == MAX_VISITS || m->visits == UINT32_MAX)
        return STATUS_INVALID_OPERATION;
    AIBinder *caller = top_token(m);
    AIBinder *child = AIBinder_new(m->activity_token_type, m);
    if (!child)
        return STATUS_NO_MEMORY;
    struct visit *v = &m->stack[m->depth++];
    *v = (struct visit){.call = *call, .token = child};
    *call = (struct task_call){0};
    // Open is a synchronous caller operation. A queued call was admitted
    // before the one-way Looper ping, so retain its authenticated identity.
    bool admitted;
    if (call == &m->pending_launch) {
        admitted = bndroid_app_task_event(m->queued_pid, m->queued_uid, m->queued_profile, m->sequence,
                                          (uintptr_t)caller, (uintptr_t)child, TASK_OPEN) == 0;
    } else {
        admitted = task_admit(m, TASK_OPEN);
    }
    if (!admitted) {
        pop_visit(m);
        return STATUS_PERMISSION_DENIED;
    }
    m->resumed = false;
    v->number = ++m->visits;
    printf("APK_TASK_OPEN seq=%" PRIu64 " visit=%u\n", m->sequence, v->number);
    if (package_step(&m->pkg.tasks.cover, m->application, m->token, caller, &v->call) != STATUS_OK) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    return STATUS_OK;
}

static binder_status_t replace_entry(struct manager *m, AParcel *out) {
    uint32_t pid, uid, profile;
    if (!m->pending_launch.target || m->pending_launch.request >= 0 || m->early_finish ||
        !services_empty(&m->services) || !peer(m, &pid, &uid, &profile))
        return platform_status(out, EX_ILLEGAL_STATE);
    AIBinder *token = AIBinder_new(m->activity_token_type, m);
    AIBinder *started = endpoint(m, CALLBACK_DESCRIPTOR, callback);
    if (!token || !started ||
        bndroid_app_redirect(pid, uid, profile, m->sequence, (uintptr_t)m->token, (uintptr_t)token,
                             (uintptr_t)started) != 0) {
        if (token)
            AIBinder_decStrong(token);
        if (started)
            AIBinder_decStrong(started);
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    m->replacement = token;
    m->replacement_started = started;
    m->early_finish = true;
    printf("APK_ENTRY_FINISH seq=%" PRIu64 "\n", m->sequence);
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeBool(out, true);
}

static binder_status_t launch_replacement(struct manager *m) {
    if (!m->destroying_entry || !m->pending_launch.target || m->root_name || !m->replacement)
        return STATUS_INVALID_OPERATION;
    struct task_call *call = &m->pending_launch;
    m->root_name = call->target->name;
    m->root_display = (struct display_preferences){0};
    printf("APK_ENTRY_DESTROYED seq=%" PRIu64 "\n", m->sequence);
    if (package_step(&call->target->launch, m->application, m->token, m->replacement, call) != STATUS_OK ||
        ping(m->application, m->replacement_started) != STATUS_OK) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    package_release_call(call);
    printf("APK_ENTRY_REPLACED seq=%" PRIu64 " component=%s\n", m->sequence, m->root_name);
    return STATUS_OK;
}

// A regular startActivity followed synchronously by finish() has already
// queued the caller's pause. Keep the controller and the display alive while
// Android retires that caller. Only a launch without a result can replace it.
static binder_status_t retire_parent(struct manager *m, struct visit *v, const AParcel *in,
                                     int32_t present, AParcel *out) {
    int32_t mode;
    if (present || AParcel_readInt32(in, &mode) != STATUS_OK || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    bool accept = !mode && !m->retiring && !m->promoting && !m->resumed && !v->child_on_top &&
                  m->overview == SHELL_ACTIVE && v->call.request < 0 &&
                  (m->depth == 1 || m->stack[m->depth - 2].call.request < 0) &&
                  task_admit(m, TASK_REPLACE_PARENT);
    if (accept) {
        m->retiring = true;
        printf("APK_TASK_REPLACE seq=%" PRIu64 " visit=%u depth=%u\n", m->sequence, v->number, m->depth);
    }
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeBool(out, accept);
}

static binder_status_t replacement_step(struct manager *m, uint32_t event, AParcel *out) {
    const struct task_catalog *catalog = &m->pkg.tasks;
    struct visit *v = top_visit(m);
    binder_status_t status;
    if (!m->retiring || !v || !task_admit(m, event))
        return event == TASK_REPLACING_PAUSED ? platform_status(out, EX_ILLEGAL_STATE) : STATUS_INVALID_OPERATION;
    printf("APK_TASK_STEP seq=%" PRIu64 " visit=%u step=%u\n", m->sequence, v->number, event);
    if (event == TASK_REPLACING_DESTROYED) {
        // Transfer ownership without dropping the child's launch Intent or
        // Binder token. The original root token is still the template key.
        struct visit next = *v;
        *v = (struct visit){0};
        --m->depth;
        m->retiring = false;
        m->promoting = true;
        if (!m->depth) {
            if (m->replacement)
                AIBinder_decStrong(m->replacement);
            m->root_name = next.call.target->name;
            m->replacement = next.token;
            m->root_display = (struct display_preferences){0};
        } else {
            struct visit *old = top_visit(m);
            AIBinder_decStrong(old->token);
            package_release_call(&old->call);
            next.child_on_top = true;
            *old = next;
        }
        status = package_step(&next.call.target->launch, m->application, m->token, next.token, &next.call);
        if (!m->depth)
            package_release_call(&next.call);
    } else {
        const struct task_template *step = event == TASK_REPLACING_PAUSED ? &catalog->stop : &catalog->child_destroy;
        status = package_step(step, m->application, m->token, top_token(m), NULL);
    }
    if (status != STATUS_OK) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    return event == TASK_REPLACING_PAUSED ? platform_status(out, EX_NONE) : STATUS_OK;
}

static binder_status_t task_report(struct manager *m, uint32_t event, AParcel *out) {
    bool sync = event == TASK_PARENT_PAUSED || event == TASK_CLOSE || event == TASK_CHILD_PAUSED;
    struct visit *v = top_visit(m);
    if (!v || !task_admit(m, event))
        return sync ? platform_status(out, EX_ILLEGAL_STATE) : STATUS_INVALID_OPERATION;
    const struct task_catalog *catalog = &m->pkg.tasks;
    const struct task_template *step = NULL;
    printf("APK_TASK_STEP seq=%" PRIu64 " visit=%u step=%u\n", m->sequence, v->number, event);
    switch (event) {
    case TASK_PARENT_PAUSED:
        step = &catalog->stop;
        break;
    case TASK_PARENT_STOPPED:
        v->child_on_top = true;
        step = &v->call.target->launch;
        break;
    case TASK_CHILD_RESUMED:
        m->resumed = true;
        break;
    case TASK_CLOSE:
        m->resumed = false;
        step = &catalog->child_pause;
        break;
    case TASK_CHILD_PAUSED:
        step = &catalog->child_stop;
        break;
    case TASK_CHILD_STOPPED:
        step = &catalog->child_destroy;
        break;
    case TASK_CHILD_DESTROYED:
        v->child_on_top = false;
        if (v->call.request >= 0) {
            printf("APK_TASK_RESULT seq=%" PRIu64 " visit=%u\n", m->sequence, v->number);
            step = &catalog->delivery;
        } else {
            step = &catalog->resume;
        }
        break;
    case TASK_PARENT_RESUMED:
        pop_visit(m);
        m->resumed = true;
        break;
    default:
        return STATUS_BAD_VALUE;
    }
    if (step) {
        binder_status_t result = package_step(step, m->application, m->token, top_token(m), &v->call);
        if (result != STATUS_OK) {
            m->failed = true;
            fprintf(stderr, "APK_TASK_SCHEDULE_FAILED step=%u status=%d\n", event, result);
            return STATUS_FAILED_TRANSACTION;
        }
    }
    if (sync)
        TRY(platform_status(out, EX_NONE));
    return event == TASK_CLOSE ? AParcel_writeBool(out, true) : STATUS_OK;
}

// A back press can be consumed by the Activity or its fragments. If it
// reaches the controller, let Android post finishAfterTransition on the
// Activity's own Handler. Never run an app-provided callback synchronously.
static binder_status_t request_back(struct manager *m, const AParcel *in) {
    uint64_t state[5];
    if (!m->pkg.screen || !m->resumed || bndroid_app_snapshot(state) || state[0] != APP_STARTED)
        return STATUS_INVALID_OPERATION;
    AIBinder *target = NULL;
    TRY(AParcel_readStrongBinder(in, &target));
    if (!target)
        return STATUS_BAD_VALUE;
    binder_status_t result = STATUS_BAD_VALUE;
    AParcel *request = NULL, *reply = NULL;
    if (END(in) && AIBinder_isRemote(target) && AIBinder_associateClass(target, m->finish_type)) {
        result = AIBinder_prepareTransaction(target, &request);
        if (result == STATUS_OK) {
            if (m->depth)
                printf("APK_TASK_BACK seq=%" PRIu64 " visit=%u\n", m->sequence, top_visit(m)->number);
            else
                printf("APK_ACTIVITY_BACK seq=%" PRIu64 "\n", m->sequence);
            result = AIBinder_transact(target, REQUEST_FINISH, &request, &reply, FLAG_ONEWAY);
        }
    }
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    AIBinder_decStrong(target);
    return result;
}

// Only the foreground root in this single-task session can finish. Keep
// Android's original transaction objects in the manager, never in the app.
static binder_status_t finish_step(struct manager *m, uint32_t event) {
    if (m->root_name) {
        const struct task_catalog *tasks = &m->pkg.tasks;
        const struct task_template *step = event == FINISH_REQUEST  ? &tasks->child_pause
                                           : event == FINISH_PAUSED ? &tasks->child_stop
                                                                    : &tasks->child_destroy;
        return package_step(step, m->application, m->token, root_token(m), NULL);
    }
    AParcel **next = event == FINISH_REQUEST  ? &m->pkg.pause
                     : event == FINISH_PAUSED ? &m->pkg.stop
                                              : &m->pkg.destroy;
    return package_schedule(next, m->application);
}

static binder_status_t advance_finish(struct manager *m, uint32_t event, AParcel *out) {
    uint32_t pid, uid, profile;
    bool sync = event == FINISH_REQUEST || event == FINISH_PAUSED;
    if (!m->pkg.screen || m->pause_pending || !peer(m, &pid, &uid, &profile) ||
        (event == FINISH_REQUEST && !m->resumed) ||
        bndroid_app_finish_activity(pid, uid, profile, m->sequence, (uintptr_t)root_token(m), event) != 0) {
        fprintf(stderr, "APK_FINISH_DENIED event=%u\n", event);
        return sync ? platform_status(out, EX_ILLEGAL_STATE) : STATUS_INVALID_OPERATION;
    }
    static const char *names[] = {NULL, "FINISH", "PAUSED", "STOPPED", "DESTROYED"};
    printf("APK_ACTIVITY_%s uid=%u seq=%" PRIu64 " caller_pid=%u\n", names[event], uid, m->sequence, pid);
    if (event == FINISH_REQUEST) {
        m->resumed = false;
        // Keep polling: onDestroy can call back into this same manager.
        if (!services_finish(&m->services))
            m->failed = true;
        m->pause_pending = !services_empty(&m->services);
    }
    if (event == FINISH_DESTROYED) {
        if (__system_property_set(APPLICATION_READY, "finished") != 0)
            m->failed = true;
    } else {
        if (!m->pause_pending && finish_step(m, event) != STATUS_OK)
            m->failed = true;
    }
    if (m->failed)
        return STATUS_FAILED_TRANSACTION;
    if (sync)
        TRY(platform_status(out, EX_NONE));
    return event == FINISH_REQUEST ? AParcel_writeBool(out, true) : STATUS_OK;
}

// Home and Recents both retire the exact foreground token. Let the
// Framework acknowledge pause and stop before the shell consumes input.
static bool overview_available(struct manager *m) {
    uint64_t state[5];
    return m->pkg.screen && m->pkg.pause && !bndroid_app_snapshot(state) && state[0] == APP_STARTED &&
           !m->pause_pending && !m->pending_launch.target && !m->pending_intent.target;
}

#if BNDROID_APK_PAIR
enum { SHARE_TRANSFER = 0x424e5348 };
enum { REGISTER_TARGET = 0, QUERY_TARGET = 1, SEND_TEXT = 2, RECEIVE_TEXT = 3, CANCEL_SEND = 4,
       SEND_FILE = 5, RECEIVE_FILE = 6, OPEN_FILE = 7, FILE_SIZE = 8 };

static int32_t share_destination(struct manager *m) {
    if (m->depth || m->root_name || m->replacement)
        return 0;
    int32_t types = package_share_types(&m->pkg);
    return m->inbox_generation == INT32_MAX ? types & 1 : types;
}

static binder_status_t read_inbox(struct manager *m, transaction_code_t code, const AParcel *in,
                                  AParcel *out) {
    if (!app_caller(m, false) || !m->pkg.screen || !m->home_ready)
        return platform_status(out, EX_SECURITY);
    if (code == 12) {
        if (!END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        int size = prctl(SHARE_TRANSFER, (unsigned long)FILE_SIZE, 0UL, 0UL, 0UL);
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, m->inbox_generation));
        TRY(AParcel_writeInt32(out, m->inbox_kind));
        return AParcel_writeInt32(out, size);
    }
    if (!m->inbox_generation || !integer(in, m->inbox_generation) || !END(in))
        return platform_status(out, EX_SECURITY);
    int fd = prctl(SHARE_TRANSFER, (unsigned long)OPEN_FILE, 0UL, 0UL, 0UL);
    if (fd < 0)
        return platform_status(out, EX_ILLEGAL_STATE);
    binder_status_t status = platform_status(out, EX_NONE);
    if (status == STATUS_OK)
        status = AParcel_writeParcelFileDescriptor(out, fd);
    close(fd);
    return status;
}

static binder_status_t resume_or_receive(struct manager *m) {
    int kind = prctl(SHARE_TRANSFER, (unsigned long)RECEIVE_FILE, 0UL, 0UL, 0UL);
    if (kind < 0 || (kind && !(share_destination(m) & kind)))
        return STATUS_BAD_VALUE;
    if (kind) {
        m->inbox_kind = kind;
        m->inbox_generation++;
        binder_status_t result = package_deliver_file(&m->pkg, m->application, m->token, kind, m->inbox_generation);
        if (result == STATUS_OK)
            printf("APK_PAIR_INBOX target=%s kind=%d generation=%d\n", m->pkg.name, kind, m->inbox_generation);
        return result;
    }
    uint8_t *bytes = malloc(16384);
    if (!bytes)
        return STATUS_NO_MEMORY;
    int size = prctl(SHARE_TRANSFER, (unsigned long)RECEIVE_TEXT, bytes, 16384UL, 0UL);
    binder_status_t result = STATUS_BAD_VALUE;
    if (size == 0) {
        result = package_step(&m->pkg.tasks.resume, m->application, m->token, top_token(m), NULL);
    } else if (size > 0 && share_destination(m)) {
        result = package_deliver_text(&m->pkg, m->application, m->token, bytes, size);
        if (result == STATUS_OK)
            printf("APK_PAIR_DELIVER target=%s\n", m->pkg.name);
    }
    free(bytes);
    return result;
}
#endif

static binder_status_t overview_transition(struct manager *m, bool park) {
    const struct task_template *step = park ? &m->pkg.tasks.cover : &m->pkg.tasks.resume;
    if (!park)
        clipboard_resume(&m->clipboard);
    m->overview = park ? SHELL_PAUSING : SHELL_RESUMING;
    m->resumed = false;
    binder_status_t result;
#if BNDROID_APK_PAIR
    if (!park)
        result = resume_or_receive(m);
    else
#endif
        result = package_step(step, m->application, m->token, top_token(m), NULL);
    if (result != STATUS_OK) {
        m->failed = true;
        return STATUS_FAILED_TRANSACTION;
    }
    printf("APK_OVERVIEW_%s depth=%u\n", park ? "PARK" : "RESTORE", m->depth);
    return STATUS_OK;
}

static binder_status_t client_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                          AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    bool oneway = code == CLIENT_SIZES || code == CLIENT_RESUMED || code == CLIENT_IDLE ||
                  code == CLIENT_BACK || code == CLIENT_STOPPED || code == CLIENT_DESTROYED ||
                  code == CLIENT_DRAWN || code == CLIENT_SHOW_LOCKED;
    if (!app_caller(m, oneway)) {
        fprintf(stderr, "APK_CLIENT_DENIED code=%u reason=identity uid=%u pid=%u sid=%d\n", code,
                AIBinder_getCallingUid(), AIBinder_getCallingPid(), m->api.calling_sid() != NULL);
        return platform_status(out, EX_SECURITY);
    }
    AIBinder *token = NULL;
    TRY(AParcel_readStrongBinder(in, &token));
    bool valid = same_token(token, top_token(m));
    if (!valid)
        fprintf(stderr, "APK_CLIENT_DENIED code=%u reason=token\n", code);
    if (token)
        AIBinder_decStrong(token);
    if (!valid)
        return platform_status(out, EX_SECURITY);
    bool root = false;
    struct visit *v = top_visit(m);
    switch (code) {
    case CLIENT_BACK:
        return request_back(m, in);
    case CLIENT_MOVE_BACK: {
        int32_t non_root;
        if (AParcel_readInt32(in, &non_root) != STATUS_OK || (non_root != 0 && non_root != 1) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        bool accepted = m->home_ready && overview_available(m) && m->overview == SHELL_ACTIVE &&
                        m->resumed && (!m->depth || non_root);
        if (accepted) {
            printf("APK_MOVE_TO_BACK depth=%u non_root=%d\n", m->depth, non_root);
            TRY(overview_transition(m, true));
        }
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out, accepted);
    }
    case CLIENT_FINISH: {
        int32_t result, present, mode;
        TRY(AParcel_readInt32(in, &result));
        TRY(AParcel_readInt32(in, &present));
        if (v && !v->child_on_top && !m->resumed)
            return retire_parent(m, v, in, present, out);
        if (v) {
            if (!v->child_on_top || !m->resumed)
                return platform_status(out, EX_ILLEGAL_STATE);
            if (!package_result(&m->pkg.tasks, &v->call, in, result, present))
                return platform_status(out, EX_UNSUPPORTED_OPERATION);
            return task_report(m, TASK_CLOSE, out);
        }
        // The root has no result recipient.
        if (present != 0)
            return platform_status(out, EX_UNSUPPORTED_OPERATION);
        TRY(AParcel_readInt32(in, &mode));
        if (!END(in) || mode < 0 || mode > 2)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (!m->resumed && m->pending_launch.target && mode == 0)
            return replace_entry(m, out);
        return advance_finish(m, FINISH_REQUEST, out);
    }
    case CLIENT_PAUSED:
        if (!END(in))
            return STATUS_BAD_VALUE;
        if (m->retiring)
            return replacement_step(m, TASK_REPLACING_PAUSED, out);
        if (m->overview == SHELL_PAUSING) {
            m->overview = SHELL_STOPPING;
            printf("APK_OVERVIEW_PAUSED depth=%u\n", m->depth);
            if (package_step(&m->pkg.tasks.stop, m->application, m->token, top_token(m), NULL) != STATUS_OK) {
                m->failed = true;
                return STATUS_FAILED_TRANSACTION;
            }
            return platform_status(out, EX_NONE);
        }
        if (m->pending_intent.target)
            return deliver_top(m, TASK_INTENT_PAUSED, out);
        if (v)
            return task_report(m, v->child_on_top ? TASK_CHILD_PAUSED : TASK_PARENT_PAUSED, out);
        return advance_finish(m, FINISH_PAUSED, out);
    case CLIENT_STOPPED: {
        // The parent stays resident. Discard the bounded, opaque state,
        // persistent state, handoff data and description. Never replay them.
        int32_t bytes = AParcel_getDataSize(in) - AParcel_getDataPosition(in);
        if (bytes < 16 || bytes > 65536 || (bytes & 3))
            return STATUS_BAD_VALUE;
        if (m->retiring)
            return replacement_step(m, TASK_REPLACING_STOPPED, out);
        if (m->overview == SHELL_STOPPING) {
            m->overview = SHELL_PARKED;
#if BNDROID_APK_PAIR
            if (prctl(SHARE_TRANSFER, (unsigned long)REGISTER_TARGET, (unsigned long)share_destination(m), 0UL, 0UL))
                return STATUS_FAILED_TRANSACTION;
#endif
            printf("APK_OVERVIEW_STOPPED depth=%u\n", m->depth);
            return STATUS_OK;
        }
        if (v)
            return task_report(m, v->child_on_top ? TASK_CHILD_STOPPED : TASK_PARENT_STOPPED, out);
        return advance_finish(m, FINISH_STOPPED, out);
    }
    case CLIENT_DESTROYED:
        if (!END(in))
            return STATUS_BAD_VALUE;
        if (m->retiring)
            return replacement_step(m, TASK_REPLACING_DESTROYED, out);
        if (!v && m->destroying_entry && !m->root_name)
            return launch_replacement(m);
        return v ? task_report(m, TASK_CHILD_DESTROYED, out) : advance_finish(m, FINISH_DESTROYED, out);
    case CLIENT_RESUMED: {
        bool splashExit;
        TRY(AParcel_readBool(in, &splashExit));
        if (!m->pkg.screen || !m->pkg.pause || m->resumed || !END(in))
            return STATUS_BAD_VALUE;
        if (m->promoting) {
            uint32_t pid, uid, profile;
            AIBinder *token = top_token(m);
            if (!peer(m, &pid, &uid, &profile) ||
                bndroid_app_task_event(pid, uid, profile, m->sequence, (uintptr_t)token, (uintptr_t)token,
                                       TASK_REPLACEMENT_RESUMED))
                return STATUS_INVALID_OPERATION;
            m->promoting = false;
            m->resumed = true;
            printf("APK_TASK_REPLACED seq=%" PRIu64 " depth=%u\n", m->sequence, m->depth);
            return pid == 0 ? STATUS_OK : platform_status(out, EX_NONE);
        }
        if (m->overview == SHELL_RESUMING) {
            m->overview = SHELL_ACTIVE;
            m->resumed = true;
            printf("APK_OVERVIEW_RESUMED depth=%u\n", m->depth);
            return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
        }
        if (m->pending_intent.target)
            return deliver_top(m, TASK_INTENT_RESUMED, out);
        // ResumeActivityItem posts this report even when Activity.finish()
        // in onCreate prevented the application's onResume and first draw.
        if (!v && m->early_finish && !m->root_name) {
            printf("APK_ENTRY_SKIPPED_RESUME seq=%" PRIu64 "\n", m->sequence);
            return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
        }
        if (v)
            return task_report(m, v->child_on_top ? TASK_CHILD_RESUMED : TASK_PARENT_RESUMED, out);
        m->resumed = true;
        printf("APK_ACTIVITY_RESUMED launcher=%s seq=%" PRIu64 "\n", m->pkg.launcher, m->sequence);
        return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
    }
    case CLIENT_SHOW_LOCKED:
    case CLIENT_TURN_ON: {
        // This session has one always-on display and no keyguard. Retain
        // preferences on the addressed Activity only, without a wake grant.
        int32_t value;
        TRY(AParcel_readInt32(in, &value));
        if (!m->pkg.screen || !END(in) || (value != 0 && value != 1))
            return STATUS_BAD_VALUE;
        uint32_t index = top_index(m);
        struct display_preferences *prefs = index ? &m->stack[index - 1].display : &m->root_display;
        if (code == CLIENT_SHOW_LOCKED)
            prefs->show_when_locked = value;
        else
            prefs->turn_screen_on = value;
        printf("APK_DISPLAY_PREFERENCES depth=%u show_locked=%d turn_on=%d\n", index,
               prefs->show_when_locked, prefs->turn_screen_on);
        return code == CLIENT_SHOW_LOCKED ? STATUS_OK : platform_status(out, EX_NONE);
    }
    case CLIENT_DRAWN: {
        bool restored;
        TRY(AParcel_readBool(in, &restored));
        if (!m->pkg.screen || !END(in))
            return STATUS_BAD_VALUE;
        printf("APK_ACTIVITY_DRAWN seq=%" PRIu64 " restored=%d\n", m->sequence, restored);
        return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
    }
    case CLIENT_IDLE:
        if (!m->resumed || AParcel_getDataSize(in) - AParcel_getDataPosition(in) < 8)
            return STATUS_BAD_VALUE;
        printf("APK_ACTIVITY_IDLE seq=%" PRIu64 "\n", m->sequence);
        return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
    case CLIENT_SIZES:
    case CLIENT_DESCRIPTION:
        TRY(retain_record(in, code == CLIENT_SIZES ? &m->size_configurations : &m->task_description));
        printf("APK_ACTIVITY_RECORD type=%s\n", code == CLIENT_SIZES ? "sizes" : "description");
        return AIBinder_getCallingPid() == 0 ? STATUS_OK : platform_status(out, EX_NONE);
    case CLIENT_TASK:
        TRY(AParcel_readBool(in, &root));
        break;
    case CLIENT_DISPLAY:
    case CLIENT_TOP:
    case CLIENT_UID:
    case CLIENT_SOURCE:
    case CLIENT_CALLER_PACKAGE:
    case CLIENT_CALLER_ACTIVITY:
        break;
    default:
        fprintf(stderr, "APK_CLIENT_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return STATUS_BAD_VALUE;
    TRY(platform_status(out, EX_NONE));
    uint32_t top = top_index(m);
    bool has_caller = top && m->stack[top - 1].call.request >= 0;
    if (code == CLIENT_CALLER_PACKAGE)
        return has_caller ? AParcel_writeString(out, m->pkg.name, (int32_t)strlen(m->pkg.name))
                          : AParcel_writeString(out, NULL, -1);
    if (code == CLIENT_CALLER_ACTIVITY) {
        TRY(AParcel_writeInt32(out, has_caller ? 1 : 0));
        if (!has_caller)
            return STATUS_OK;
        TRY(AParcel_writeString(out, m->pkg.name, (int32_t)strlen(m->pkg.name)));
        const char *parent = top == 1 ? (m->root_name ? m->root_name : m->pkg.launcher)
                                      : m->stack[top - 2].call.target->name;
        return AParcel_writeString(out, parent, (int32_t)strlen(parent));
    }
    // The root alone was launched by the native owner.
    if (code == CLIENT_SOURCE)
        return top ? AParcel_writeString(out, m->pkg.name, (int32_t)strlen(m->pkg.name))
                   : AParcel_writeString(out, NULL, -1);
    if (code == CLIENT_TOP)
        return AParcel_writeBool(out, true);
    if (code == CLIENT_TASK)
        return AParcel_writeInt32(out, root && top ? -1 : 1);
    return AParcel_writeInt32(out, code == CLIENT_UID ? (top ? (int32_t)AIBinder_getCallingUid() : 1001) : 0);
}

static binder_status_t display_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                           AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    int32_t id, uid;
    bool include_disabled;
    switch (code) {
    case DISPLAY_GAMUT:
    case DISPLAY_OVERLAY:
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        // sRGB only, no hardware overlay capabilities on this scanout.
        return AParcel_writeInt32(out, 0);
    case DISPLAY_INFO:
        TRY(AParcel_readInt32(in, &id));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        if (id != 0)
            return AParcel_writeInt32(out, 0);
        TRY(AParcel_appendFrom(m->pkg.display, out, 0, AParcel_getDataSize(m->pkg.display)));
        if (!m->looked_up_display)
            printf("APK_DISPLAY_INFO id=0 width=720 height=1600 density=320\n");
        m->looked_up_display = true;
        return STATUS_OK;
    case DISPLAY_IDS:
        TRY(AParcel_readBool(in, &include_disabled));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, 1));
        return AParcel_writeInt32(out, 0);
    case DISPLAY_UID:
        TRY(AParcel_readInt32(in, &uid));
        TRY(AParcel_readInt32(in, &id));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out, id == 0 && uid == (int32_t)AIBinder_getCallingUid());
    case DISPLAY_MASK:
    case DISPLAY_REGISTER: {
        // The only logical display lives for the entire session. Its
        // configuration and membership cannot change during this run.
        AIBinder *listener = NULL;
        int64_t events = 7;
        TRY(AParcel_readStrongBinder(in, &listener));
        if (!listener)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if ((code == DISPLAY_MASK && AParcel_readInt64(in, &events) != STATUS_OK) || !END(in)) {
            AIBinder_decStrong(listener);
            return STATUS_BAD_VALUE;
        }
        if (m->listener)
            AIBinder_decStrong(m->listener);
        m->listener = listener;
        m->display_events = events;
        return platform_status(out, EX_NONE);
    }
    default:
        fprintf(stderr, "APK_DISPLAY_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

static binder_status_t window_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                          AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    int32_t id;
    const AParcel *record = NULL;
    switch (code) {
    case WINDOW_ANIMATOR_SCALE:
    case WINDOW_ROTATION:
        break;
    case WINDOW_SET_TOUCH_MODE: {
        int32_t enabled;
        TRY(AParcel_readInt32(in, &enabled));
        TRY(AParcel_readInt32(in, &id));
        if (!END(in) || id != 0 || (enabled != 0 && enabled != 1) || !m->pkg.screen)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (m->touch_mode != (enabled != 0))
            printf("APK_TOUCH_MODE display=0 enabled=%d\n", enabled);
        m->touch_mode = enabled != 0;
        return platform_status(out, EX_NONE);
    }
    case WINDOW_INSETS: {
        AIBinder *token = NULL;
        TRY(AParcel_readInt32(in, &id));
        TRY(AParcel_readStrongBinder(in, &token));
        // Non-Activity contexts have no token. The record is immutable,
        // display-wide and conveys no authority to attach another window.
        bool valid = !token || same_token(token, root_token(m));
        for (uint32_t i = 0; !valid && i < m->depth; ++i)
            valid = same_token(token, m->stack[i].token);
        if (token)
            AIBinder_decStrong(token);
        if (!valid)
            return platform_status(out, EX_SECURITY);
        if (id != 0)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        record = m->pkg.insets;
        break;
    }
    case WINDOW_INITIAL_SIZE:
    case WINDOW_BASE_SIZE:
    case WINDOW_STABLE:
    case WINDOW_POSSIBLE:
    case WINDOW_SCALE:
    case WINDOW_BASE_DENSITY:
    case WINDOW_INITIAL_DENSITY:
    case WINDOW_NAVIGATION:
    case WINDOW_TOUCH_MODE:
        TRY(AParcel_readInt32(in, &id));
        if (id < 0 || id > (code == WINDOW_SCALE ? 2 : 0))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (code == WINDOW_INITIAL_SIZE || code == WINDOW_BASE_SIZE)
            record = m->pkg.size;
        else if (code == WINDOW_STABLE)
            record = m->pkg.stable;
        else if (code == WINDOW_POSSIBLE)
            record = m->pkg.display;
        break;
    default:
        fprintf(stderr, "APK_WINDOW_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return STATUS_BAD_VALUE;
    TRY(platform_status(out, EX_NONE));
    if (record) {
        if (code == WINDOW_POSSIBLE)
            TRY(AParcel_writeInt32(out, 1)); // singleton typed list
        return AParcel_appendFrom(record, out, 0, AParcel_getDataSize(record));
    }
    if (code == WINDOW_ROTATION)
        return AParcel_writeInt32(out, 0);
    if (code == WINDOW_TOUCH_MODE)
        return AParcel_writeBool(out, m->touch_mode);
    if (code == WINDOW_NAVIGATION)
        return AParcel_writeBool(out, false);
    if (code == WINDOW_ANIMATOR_SCALE || code == WINDOW_SCALE)
        return AParcel_writeFloat(out, 1.0f);
    return AParcel_writeInt32(out, 320);
}

static binder_status_t user_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                        AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    switch (code) {
    case USER_PROFILE:
    case USER_RUNNING:
    case USER_VISIBLE:
    case USER_FOREGROUND:
    case USER_UNLOCKING:
    case USER_UNLOCKED:
    case USER_MAIN:
    case USER_DEMO:
    case USER_QUIET:
        break;
    default: {
        binder_status_t status = user_profile(&m->pkg, code, in, out);
        if (status == STATUS_UNKNOWN_TRANSACTION)
            fprintf(stderr, "APK_USER_UNSUPPORTED code=%u\n", code);
        return status;
    }
    }
    int32_t user;
    TRY(AParcel_readInt32(in, &user));
    if (!END(in))
        return STATUS_BAD_VALUE;
    TRY(platform_status(out, EX_NONE));
    if (code == USER_PROFILE)
        return user == 0 ? AParcel_writeString(out, "", 0) : AParcel_writeString(out, NULL, -1);
    return AParcel_writeBool(out, user == 0 && code != USER_DEMO && code != USER_QUIET);
}

// The keyboard (-1) and the touch device (0) belong to the software
// display for one session. Clients can inspect these records but cannot
// inject events or obtain a hardware file descriptor through this service.
static bool mapped_key(const struct input_devices *d, int32_t code) {
    return code > 0 && code < (int32_t)sizeof(d->keys) && d->keys[code];
}

static binder_status_t input_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                         AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false) || !m->pkg.screen || !m->pkg.devices.keyboard || !m->pkg.devices.touch)
        return platform_status(out, EX_SECURITY);
    const struct input_devices *devices = &m->pkg.devices;
    int32_t id, key;
    switch (code) {
    case INPUT_VELOCITY:
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeString(out, NULL, -1); // platform default
    case INPUT_IDS:
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, 2));
        TRY(AParcel_writeInt32(out, -1));
        return AParcel_writeInt32(out, 0);
    case INPUT_DEVICE: {
        TRY(AParcel_readInt32(in, &id));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        if (id != -1 && id != 0)
            return AParcel_writeInt32(out, 0);
        const AParcel *device = id == -1 ? devices->keyboard : devices->touch;
        TRY(AParcel_appendFrom(device, out, 0, AParcel_getDataSize(device)));
        if (!m->input_seen[id + 1]) {
            printf("APK_INPUT_DEVICE id=%d display=0\n", id);
            m->input_seen[id + 1] = true;
        }
        return STATUS_OK;
    }
    case INPUT_LISTENER: {
        AIBinder *listener = NULL;
        TRY(AParcel_readStrongBinder(in, &listener));
        if (!listener || !AIBinder_isRemote(listener) || !END(in) || m->input_listener) {
            if (listener)
                AIBinder_decStrong(listener);
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
        m->input_listener = listener; // no hotplug during a session
        return platform_status(out, EX_NONE);
    }
    case INPUT_KEY_LOCATION:
        TRY(AParcel_readInt32(in, &id));
        TRY(AParcel_readInt32(in, &key));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeInt32(out, id == -1 && mapped_key(devices, key) ? key : 0);
    case INPUT_HAS_KEYS: {
        int32_t mask, count, capacity;
        bool supported[512];
        TRY(AParcel_readInt32(in, &id));
        TRY(AParcel_readInt32(in, &mask));
        TRY(AParcel_readInt32(in, &count));
        if (count < 0 || count > (int32_t)sizeof(supported))
            return STATUS_BAD_VALUE;
        for (int32_t i = 0; i < count; i++) {
            TRY(AParcel_readInt32(in, &key));
            supported[i] = id == -1 && (mask & 0x100) && mapped_key(devices, key);
        }
        TRY(AParcel_readInt32(in, &capacity));
        if (!END(in) || capacity != count)
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeBool(out, true));
        TRY(AParcel_writeInt32(out, count));
        for (int32_t i = 0; i < count; i++)
            TRY(AParcel_writeBool(out, supported[i]));
        return STATUS_OK;
    }
    default:
        fprintf(stderr, "APK_INPUT_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

// One input client can attach to the software display. There is no
// installed keyboard, handwriting service, picker or trace session.
static binder_status_t input_method_transaction(AIBinder *binder, transaction_code_t code,
                                                const AParcel *in, AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    int32_t id;
    switch (code) {
    case IME_ADD: {
        if (m->ime_client)
            return platform_status(out, EX_ILLEGAL_STATE);
        AIBinder *client = NULL, *connection = NULL;
        bool valid = AParcel_readStrongBinder(in, &client) == STATUS_OK && client &&
                     AIBinder_isRemote(client) && AParcel_readStrongBinder(in, &connection) == STATUS_OK &&
                     connection && AIBinder_isRemote(connection) && client != connection &&
                     AParcel_readInt32(in, &id) == STATUS_OK && id == 0 && END(in);
        if (!valid) {
            if (client)
                AIBinder_decStrong(client);
            if (connection)
                AIBinder_decStrong(connection);
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
        m->ime_client = client;
        m->input_connection = connection;
        printf("APK_INPUT_CLIENT pid=%d display=0\n", AIBinder_getCallingPid());
        return platform_status(out, EX_NONE);
    }
    case IME_CURRENT:
    case IME_HANDWRITING: {
        bool connectionless;
        TRY(AParcel_readInt32(in, &id));
        if (id != 0)
            return platform_status(out, EX_SECURITY);
        if (code == IME_HANDWRITING)
            TRY(AParcel_readBool(in, &connectionless));
        break;
    }
    case IME_TRACKER:
        if (!END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeStrongBinder(out, NULL);
    case IME_TRACE:
    case IME_PICKER:
        break;
    default:
        fprintf(stderr, "APK_INPUT_METHOD_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    TRY(platform_status(out, EX_NONE));
    return code == IME_CURRENT ? AParcel_writeInt32(out, 0) : AParcel_writeBool(out, false);
}

static binder_status_t settings_transaction(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                            AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
    if (!app_caller(m, false))
        return platform_status(out, EX_SECURITY);
    return package_setting(&m->pkg, code, in, out);
}

static binder_status_t get_surface(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                   AParcel *out) {
    struct manager *m = AIBinder_getUserData(binder);
#if BNDROID_APK_PAIR
    if (code == 12 || code == 13)
        return read_inbox(m, code, in, out);
    if (code >= 9 && code <= 11) {
        if (!app_caller(m, false) || !m->home_ready || !overview_available(m) ||
            m->overview != SHELL_ACTIVE || !m->resumed)
            return platform_status(out, EX_SECURITY);
        int targets = prctl(SHARE_TRANSFER, (unsigned long)QUERY_TARGET, 0UL, 0UL, 0UL);
        if (code == 9) {
            if (!END(in))
                return platform_status(out, EX_ILLEGAL_ARGUMENT);
            TRY(platform_status(out, EX_NONE));
            return AParcel_writeInt32(out, targets > 0 ? targets : 0);
        }
        bool accepted = false;
        if (code == 11) {
            int32_t kind;
            int fd = -1;
            if (AParcel_readInt32(in, &kind) != STATUS_OK || kind < 2 || kind > SHARE_ALL ||
                (kind & (kind - 1)) || AParcel_readParcelFileDescriptor(in, &fd) != STATUS_OK || fd < 0)
                return platform_status(out, EX_ILLEGAL_ARGUMENT);
            accepted = END(in) && targets > 0 && (targets & kind) &&
                       !prctl(SHARE_TRANSFER, (unsigned long)SEND_FILE, (unsigned long)fd,
                              (unsigned long)kind, 0UL);
            close(fd);
        } else if (targets > 0 && (targets & 1)) {
            int32_t at = AParcel_getDataPosition(in), size = AParcel_getDataSize(in) - at;
            if (at < 0 || size <= 0 || size > 16384)
                return platform_status(out, EX_ILLEGAL_ARGUMENT);
            uint8_t *bytes = malloc((size_t)size);
            if (!bytes)
                return STATUS_NO_MEMORY;
            accepted = flat_bytes(in, at, size, bytes) &&
                       !prctl(SHARE_TRANSFER, (unsigned long)SEND_TEXT, bytes, (unsigned long)size, 0UL);
            free(bytes);
        }
        if (accepted && overview_transition(m, true) != STATUS_OK) {
            prctl(SHARE_TRANSFER, (unsigned long)CANCEL_SEND, 0UL, 0UL, 0UL);
            return STATUS_FAILED_TRANSACTION;
        }
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out, accepted);
    }
#endif
    // Read-only observation of an already authorized Activity handoff.
    if (code == 15) {
        if (!END(in) || !app_caller(m, false) || !m->pkg.screen)
            return platform_status(out, EX_SECURITY);
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out, m->retiring);
    }
    // Read-only numeric slots. Never use caller strings as paths.
    if (code == 14) {
        if (!app_caller(m, false) || !m->pkg.screen || !m->pkg.pause)
            return platform_status(out, EX_SECURITY);
        int32_t index;
        if (AParcel_readInt32(in, &index) != STATUS_OK || index < 0 || index >= 8 || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        char path[64];
        snprintf(path, sizeof(path), "/system/etc/bndroid-pick-%d.bin", index);
        int fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
        if (fd < 0)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        binder_status_t status = platform_status(out, EX_NONE);
        if (status == STATUS_OK)
            status = AParcel_writeParcelFileDescriptor(out, fd);
        close(fd);
        if (status == STATUS_OK)
            printf("APK_PICKER_FD slot=%d mode=r\n", index);
        return status;
    }
    if (code >= 4 && code <= 8) {
        if (!END(in) || !app_caller(m, false) || !m->pkg.screen || !m->pkg.pause)
            return platform_status(out, EX_SECURITY);
        // A background request needs an attached display that can resume it.
        if (code == 7) {
            m->home_ready = true;
            return platform_status(out, EX_NONE);
        }
        if (code == 8 || code == 6) {
            TRY(platform_status(out, EX_NONE));
            return AParcel_writeBool(out, code == 6 ? m->overview == SHELL_PARKED
                                                  : m->overview == SHELL_PAUSING);
        }
        bool park = code == 4;
        if (!overview_available(m) || (park ? (m->overview != SHELL_ACTIVE || !m->resumed)
                                            : (m->overview != SHELL_PARKED || m->resumed)))
            return platform_status(out, EX_ILLEGAL_STATE);
        TRY(overview_transition(m, park));
        return platform_status(out, EX_NONE);
    }
    if (code == 2 || code == 3) {
        if (!app_caller(m, false) || !m->pkg.pause)
            return platform_status(out, EX_SECURITY);
        return notification_update(&m->notification, code, in, out, millis(CLOCK_MONOTONIC));
    }
    if (code != 1)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!END(in) || !app_caller(m, false) || !m->resumed || !m->pkg.pause)
        return platform_status(out, EX_SECURITY);
    AIBinder *surface = m->api.check(PREVIEW_SERVICE);
    if (!surface)
        return platform_status(out, EX_ILLEGAL_STATE);
    binder_status_t result = platform_status(out, EX_NONE);
    if (result == STATUS_OK)
        result = AParcel_writeStrongBinder(out, surface);
    AIBinder_decStrong(surface);
    return result;
}

static bool start_activity_services(struct manager *m) {
    m->touch_mode = true;
    if (m->pkg.screen) {
        m->services.token_type =
            AIBinder_Class_define("org.bndroid.core.IServiceToken", create, destroy, unused);
        m->services.connection_type =
            AIBinder_Class_define("android.app.IServiceConnection", create, destroy, unused);
        if (!m->services.token_type || !m->services.connection_type)
            return false;
        m->finish_type =
            AIBinder_Class_define("android.app.IRequestFinishCallback", create, destroy, unused);
        m->input = endpoint(m, "android.hardware.input.IInputManager", input_transaction);
        if (!m->input || m->api.add(m->input, "input") != EX_NONE)
            return false;
        m->tasks = endpoint(m, "android.app.IActivityTaskManager", task_transaction);
        if (!m->tasks || m->api.add(m->tasks, "activity_task") != EX_NONE)
            return false;
        m->grant = endpoint(m, PREVIEW_GRANT, get_surface);
        m->ime = endpoint(m, "com.android.internal.view.IInputMethodManager", input_method_transaction);
        if (!m->finish_type || !m->grant || !m->ime || m->api.add(m->ime, "input_method") != EX_NONE)
            return false;
    }
    m->activity_token_type =
        AIBinder_Class_define("org.bndroid.core.IActivityToken", create, destroy, unused);
    if (!m->activity_token_type)
        return false;
    m->token = AIBinder_new(m->activity_token_type, m);
    m->client = endpoint(m, "android.app.IActivityClientController", client_transaction);
    m->started = endpoint(m, CALLBACK_DESCRIPTOR, callback);
    m->display = endpoint(m, "android.hardware.display.IDisplayManager", display_transaction);
    m->window = endpoint(m, "android.view.IWindowManager", window_transaction);
    m->settings = endpoint(m, "android.content.IContentProvider", settings_transaction);
    return m->settings && m->token && m->client && m->started && m->display && m->window &&
           m->api.add(m->display, "display") == EX_NONE && m->api.add(m->window, "window") == EX_NONE;
}

static void close_activity_services(struct manager *m) {
    package_release_call(&m->pending_launch);
    package_release_call(&m->pending_intent);
    if (m->replacement)
        AIBinder_decStrong(m->replacement);
    if (m->replacement_started)
        AIBinder_decStrong(m->replacement_started);
    while (m->depth)
        pop_visit(m);
    if (m->grant)
        AIBinder_decStrong(m->grant);
    if (m->input_listener)
        AIBinder_decStrong(m->input_listener);
    if (m->input)
        AIBinder_decStrong(m->input);
    if (m->ime_client)
        AIBinder_decStrong(m->ime_client);
    if (m->input_connection)
        AIBinder_decStrong(m->input_connection);
    if (m->ime)
        AIBinder_decStrong(m->ime);
    if (m->listener)
        AIBinder_decStrong(m->listener);
    if (m->task_description)
        AParcel_delete(m->task_description);
    if (m->size_configurations)
        AParcel_delete(m->size_configurations);
    if (m->tasks)
        AIBinder_decStrong(m->tasks);
    AIBinder_decStrong(m->token);
    AIBinder_decStrong(m->client);
    AIBinder_decStrong(m->started);
    AIBinder_decStrong(m->settings);
    AIBinder_decStrong(m->display);
    AIBinder_decStrong(m->window);
}

static uint64_t number(const char *text) {
    char *end;
    errno = 0;
    unsigned long long value = strtoull(text, &end, 10);
    if (errno || !*text || *end) {
        fputs("Invalid native launch permit\n", stderr);
        exit(71);
    }
    for (const char *p = text; *p; ++p)
        if (*p < '0' || *p > '9')
            exit(71);
    return value;
}
int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (argc != 4 && argc != 5 && argc != 10 &&
        !(argc == 11 && (strcmp(argv[10], "--activity") == 0 || strcmp(argv[10], "--screen") == 0)))
        return 71;
    uint64_t uid = number(argv[1]), profile = number(argv[2]), seq = number(argv[3]);
    if (uid >= UINT32_MAX || profile > 7 || seq == 0 || seq > INT64_MAX ||
        (argc >= 5 && strcmp(argv[4], "--exit-on-death") != 0))
        return 71;
    struct manager m = {.exit_on_death = argc >= 5, .sequence = seq};
    AIBinder *pm = NULL, *permission = NULL;
    if (argc >= 10) {
        uint64_t target = number(argv[8]), version = number(argv[9]);
        if (target == 0 || target > INT32_MAX || version > INT64_MAX || strlen(argv[7]) != 64)
            return 71;
        m.pkg = (struct package){.name = argv[5],
                                 .launcher = argv[6],
                                 .digest = argv[7],
                                 .target = (int32_t)target,
                                 .version = (int64_t)version,
                                 .launch_activity = argc == 11,
                                 .screen = argc == 11 && strcmp(argv[10], "--screen") == 0};
        if (!package_load_splits(&m.pkg))
            return 71;
    }
    if (!platform_api_open(&m.api) || !m.api.pool_max(0) ||
        bndroid_app_authorize((uint32_t)uid, (uint32_t)profile, seq) != 0)
        return 72;
    m.thread_type = AIBinder_Class_define(APPLICATION_THREAD_DESCRIPTOR, create, destroy, unused);
    m.death = AIBinder_DeathRecipient_new(died);
    m.callback = endpoint(&m, CALLBACK_DESCRIPTOR, callback);
    AIBinder *activity = endpoint(&m, ACTIVITY_DESCRIPTOR, attach),
             *control = endpoint(&m, APPLICATION_DESCRIPTOR, query);
    if (!m.thread_type || !m.death || !m.callback || !activity || !control)
        return 73;
    int fd;
    if (m.api.setup_poll(&fd) != STATUS_OK || m.api.add(activity, "activity") != EX_NONE ||
        m.api.add(control, APPLICATION_SERVICE) != EX_NONE)
        return 74;
    if (m.pkg.name) {
        pm = endpoint(&m, PACKAGE_DESCRIPTOR, packages);
        permission = endpoint(&m, PERMISSION_DESCRIPTOR, permissions);
        // Credential-protected preferences can be opened in Application.onCreate
        // even if the launch ends before any Activity is created.
        m.user = endpoint(&m, "android.os.IUserManager", user_transaction);
        if (!pm || !permission || !m.user || m.api.add(m.user, "user") != EX_NONE ||
            m.api.add(pm, "package") != EX_NONE || m.api.add(permission, "permissionmgr") != EX_NONE ||
            !start_offline_services(&m)) {
            printf("APK_SERVICE_SETUP_FAILED stage=package uid=%u\n", getuid());
            return 74;
        }
    }
    if (m.pkg.launch_activity && !start_activity_services(&m)) {
        printf("APK_SERVICE_SETUP_FAILED stage=activity uid=%u\n", getuid());
        return 74;
    }
    printf("APPLICATION_MANAGER_READY pid=%d uid=%u target_uid=%" PRIu64 " profile=%" PRIu64 " seq=%" PRIu64
           "\n",
           getpid(), getuid(), uid, profile, seq);
    while (!m.failed && !(m.dead && m.exit_on_death)) {
        struct pollfd event = {.fd = fd, .events = POLLIN};
        int timeout = m.receivers.ticking && !m.dead
                          ? receivers_tick(&m.receivers, &m.pkg, m.application, millis(CLOCK_REALTIME))
                          : -1;
        if (!m.dead && m.alarms.live) {
            int wake = alarms_dispatch(&m.alarms, millis(CLOCK_REALTIME), millis(CLOCK_BOOTTIME));
            if (wake >= 0 && (timeout < 0 || wake < timeout))
                timeout = wake;
        }
        if (!m.dead && m.senders.scheduled) {
            int wake = senders_dispatch(&m.senders, &m.receivers, m.application, millis(CLOCK_REALTIME),
                                        millis(CLOCK_BOOTTIME));
            if (wake >= 0 && (timeout < 0 || wake < timeout))
                timeout = wake;
        }
        int result = poll(&event, 1, timeout);
        if (result == 0 || (result < 0 && errno == EINTR))
            continue;
        if (result != 1 || !(event.revents & POLLIN) || m.api.handle_poll() != STATUS_OK)
            return 75;
    }
    if (m.pkg.launch_activity)
        close_activity_services(&m);
    if (m.user)
        AIBinder_decStrong(m.user);
    if (pm)
        AIBinder_decStrong(pm);
    if (permission)
        AIBinder_decStrong(permission);
    alarms_close(&m.alarms);
    senders_close(&m.senders);
    services_close(&m.services);
    receivers_close(&m.receivers);
    content_close(&m.content);
    notification_close(&m.notification);
    clipboard_close(&m.clipboard);
    offline_close(&m.offline);
    package_close(&m.pkg);
    if (m.application)
        AIBinder_decStrong(m.application);
    AIBinder_DeathRecipient_delete(m.death);
    AIBinder_decStrong(m.callback);
    AIBinder_decStrong(control);
    AIBinder_decStrong(activity);
    return m.failed ? 76 : 0;
}
