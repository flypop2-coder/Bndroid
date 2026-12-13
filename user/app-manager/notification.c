// Text toasts plus opt-in notifications scoped to one package and one
// display session. No host deliveries or cross-package parcel forwarding.
#include "notification.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>
#include <stdlib.h>
#include <inttypes.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

static binder_status_t reply(AParcel *out, int32_t value) {
    binder_status_t status = platform_status(out, EX_NONE);
    return status == STATUS_OK ? AParcel_writeInt32(out, value) : status;
}

static void release(struct toast *entry) {
    if (entry->token)
        AIBinder_decStrong(entry->token);
    if (entry->callback)
        AIBinder_decStrong(entry->callback);
    if (entry->text)
        AParcel_delete(entry->text);
    *entry = (struct toast){0};
}

static void erase(struct notification *s, int index) {
    release(&s->queue[index]);
    --s->count;
    memmove(&s->queue[index], &s->queue[index + 1], (size_t)(s->count - index) * sizeof(struct toast));
    s->queue[s->count] = (struct toast){0};
}

static void callback(AIBinder *target, transaction_code_t event) {
    if (!target)
        return;
    AParcel *request = NULL, *response = NULL;
    binder_status_t status = AIBinder_prepareTransaction(target, &request);
    if (OK(status))
        status = AIBinder_transact(target, event, &request, &response, FLAG_ONEWAY);
    if (!OK(status))
        fprintf(stderr, "APK_TOAST_CALLBACK_FAILED status=%d\n", status);
    if (request)
        AParcel_delete(request);
    if (response)
        AParcel_delete(response);
}

static int find(const struct notification *s, AIBinder *token) {
    for (int i = 0; i < s->count; ++i) {
        AIBinder *other = s->queue[i].token;
        if (!s->queue[i].cancelled && !AIBinder_lt(token, other) && !AIBinder_lt(other, token))
            return i;
    }
    return -1;
}

static bool take_text(const AParcel *in, AParcel **out) {
    int32_t kind, length;
    if (!integer(in, 1))
        return false;
    int32_t at = AParcel_getDataPosition(in);
    if (!OK(AParcel_readInt32(in, &kind)) || (kind != 0 && kind != 1) ||
        !OK(AParcel_readInt32(in, &length)) || length < 1 || length > 4096)
        return false;
    int32_t size = 8 + ((length + 4) & ~3) + (kind == 0 ? 4 : 0);
    // Isolate TextUtils data between two Binder objects. Only this slice
    // can reach the preview's CharSequence creator.
    uint8_t raw[4096];
    if (size > (int32_t)sizeof(raw) || !flat_bytes(in, at, size, raw) || !bndroid_app_text(raw, size) ||
        !OK(AParcel_setDataPosition(in, at + size)))
        return false;
    *out = AParcel_create();
    return *out && OK(AParcel_unmarshal(*out, raw, size));
}

static binder_status_t enqueue(struct notification *s, const AParcel *in, AParcel *out) {
    struct toast entry = {0};
    int32_t context, duration;
    if (!s->preview || !OK(AParcel_readStrongBinder(in, &entry.token)) || !entry.token ||
        !AIBinder_isRemote(entry.token) || !take_text(in, &entry.text) ||
        !OK(AParcel_readInt32(in, &duration)) || (duration != 0 && duration != 1) ||
        !OK(AParcel_readInt32(in, &context)) || (context != 0 && context != 1) || !integer(in, 0) ||
        !OK(AParcel_readStrongBinder(in, &entry.callback)) || !END(in) ||
        (entry.callback && (!AIBinder_isRemote(entry.callback) ||
                            !AIBinder_associateClass(entry.callback, s->callback_type)))) {
        release(&entry);
        return reply(out, 0);
    }
    entry.duration = duration == 1 ? 3500 : 2000;
    int index = find(s, entry.token);
    if (index >= 0) {
        // Repeated show() on one token does not queue another callback.
        if (!s->queue[index].until)
            s->queue[index].duration = entry.duration;
        release(&entry);
        return reply(out, 1);
    }
    if (s->count == MAX_TOASTS || s->generation == INT32_MAX) {
        release(&entry);
        return reply(out, 0);
    }
    entry.id = ++s->generation;
    s->queue[s->count++] = entry;
    return reply(out, 1);
}

// StatusBarNotification on the Android 16 runtime carries the application's
// Notification parcel directly between initialPid and user. Retain one bounded
// copy on behalf of the authenticated sender. Do not inflate app-defined
// parcelables, render RemoteViews or execute PendingIntents in this service.
#define ALERT_LIMIT (48 * 1024)
#define ALERT_CLASS "android.service.notification.StatusBarNotification"
struct alert {
    int32_t id;
    struct name tag;
    int64_t when;
    AParcel *body;
};

static int alert_index(const struct notification *s, const struct name *tag, int32_t id) {
    for (int i = 0; i < s->active; ++i) {
        struct alert *a = s->alerts[i];
        if (a->id == id && a->tag.length == tag->length &&
            (tag->length == -1 || !strcmp(tag->data, a->tag.data)))
            return i;
    }
    return -1;
}

static void remove_alert(struct notification *s, int index) {
    struct alert *a = s->alerts[index];
    AParcel_delete(a->body);
    free(a);
    --s->active;
    memmove(&s->alerts[index], &s->alerts[index + 1], (size_t)(s->active - index) * sizeof(a));
    s->alerts[s->active] = NULL;
}

static void clear_alerts(struct notification *s) {
    while (s->active)
        remove_alert(s, s->active - 1);
}

static binder_status_t post(struct notification *s, const char *package, const AParcel *in, AParcel *out,
                            int64_t now) {
    struct name op, tag = {0};
    int32_t id;
    if (!read_name(in, &op, false) || strcmp(op.data, package))
        return platform_status(out, EX_SECURITY);
    if (!read_name(in, &tag, true) || !OK(AParcel_readInt32(in, &id)) || !integer(in, 1))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    int32_t at = AParcel_getDataPosition(in), end = AParcel_getDataSize(in);
    if (at < 0 || end - at < 8 || !integer(in, 1) ||
        !OK(AParcel_setDataPosition(in, end - 4)) || !integer(in, 0) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (!s->enabled || !s->preview || !s->channels.count) {
        printf("APK_NOTIFICATION_BLOCKED id=%d\n", id);
        return platform_status(out, EX_NONE);
    }
    int index = alert_index(s, &tag, id);
    int32_t bytes = end - at - 4;
    if (bytes > ALERT_LIMIT)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    int32_t total = bytes;
    for (int i = 0; i < s->active; i++)
        if (i != index)
            total += AParcel_getDataSize(s->alerts[i]->body);
    // A full queue must not destroy the previous valid revision of an alert.
    if (total > ALERT_LIMIT || (index < 0 && s->active >= MAX_ALERTS))
        return platform_status(out, EX_NONE);
    struct alert *a = calloc(1, sizeof(*a));
    if (!a)
        return STATUS_NO_MEMORY;
    a->id = id;
    a->tag = tag;
    a->when = now;
    a->body = AParcel_create();
    if (!a->body || !OK(AParcel_appendFrom(in, a->body, at, bytes))) {
        if (a->body)
            AParcel_delete(a->body);
        free(a);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    if (index >= 0)
        remove_alert(s, index);
    s->alerts[s->active++] = a;
    printf("APK_NOTIFICATION_POST update=%d active=%d\n", index >= 0, s->active);
    return platform_status(out, EX_NONE);
}

#define WRITE(expression) do { binder_status_t status_ = (expression); if (!OK(status_)) return status_; } while (0)

static binder_status_t alerts(const struct notification *s, const char *package, AParcel *out) {
    WRITE(reply(out, 1));
    WRITE(AParcel_writeInt32(out, s->active));
    if (!s->active)
        return STATUS_OK;
    WRITE(AParcel_writeString(out, ALERT_CLASS, sizeof(ALERT_CLASS) - 1));
    for (int i = s->active - 1; i >= 0; --i) {
        const struct alert *a = s->alerts[i];
        WRITE(AParcel_writeInt32(out, 1));
        WRITE(AParcel_writeString(out, package, strlen(package)));
        WRITE(AParcel_writeString(out, package, strlen(package)));
        WRITE(AParcel_writeInt32(out, a->id));
        WRITE(AParcel_writeInt32(out, a->tag.length >= 0));
        if (a->tag.length >= 0)
            WRITE(AParcel_writeString(out, a->tag.data, a->tag.length - 1));
        WRITE(AParcel_writeInt32(out, (int32_t)AIBinder_getCallingUid()));
        WRITE(AParcel_writeInt32(out, (int32_t)AIBinder_getCallingPid()));
        WRITE(AParcel_appendFrom(a->body, out, 0, AParcel_getDataSize(a->body)));
        WRITE(AParcel_writeInt32(out, 0)); // user 0
        WRITE(AParcel_writeInt64(out, a->when));
        WRITE(AParcel_writeInt32(out, 0)); // override group
        WRITE(AParcel_writeInt32(out, 0)); // instance ID
    }
    return STATUS_OK;
}
#undef WRITE

binder_status_t notification_query(struct notification *s, const char *package, transaction_code_t code,
                                   const AParcel *in, AParcel *out, int64_t now) {
    switch (code) {
    case NOTIFY_CHANNELS:
    case NOTIFY_CHANNEL:
    case NOTIFY_CREATE:
    case NOTIFY_DELETE:
    case NOTIFY_GROUPS:
    case NOTIFY_GROUPS_EMPTY:
        return channels_query(&s->channels, package, code, in, out);
    case NOTIFY_POST:
    case NOTIFY_ENABLED:
    case NOTIFY_PACKAGE:
    case NOTIFY_PAUSED:
    case NOTIFY_BUBBLES:
    case NOTIFY_POLICY:
    case NOTIFY_IMPORTANCE:
    case NOTIFY_CANCEL:
    case NOTIFY_TEXT:
    case NOTIFY_DISMISS:
    case NOTIFY_DISMISS_ALL:
    case NOTIFY_ACTIVE:
    case NOTIFY_CUSTOM:
        break;
    default:
        fprintf(stderr, "APK_NOTIFICATION_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    struct name name;
    if (!read_name(in, &name, false) || strcmp(name.data, package))
        return platform_status(out, EX_SECURITY);
    if (code == NOTIFY_POST)
        return post(s, package, in, out, now);
    if (code == NOTIFY_DISMISS || code == NOTIFY_DISMISS_ALL || code == NOTIFY_ACTIVE) {
        int32_t id = 0;
        if (code == NOTIFY_DISMISS) {
            if (!read_name(in, &name, false) || strcmp(name.data, package))
                return platform_status(out, EX_SECURITY);
            if (!read_name(in, &name, true) || !OK(AParcel_readInt32(in, &id)))
                return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
        if (!integer(in, 0) || !END(in))
            return platform_status(out, EX_SECURITY);
        if (code == NOTIFY_ACTIVE)
            return alerts(s, package, out);
        int32_t count = s->active;
        if (code == NOTIFY_DISMISS_ALL) {
            clear_alerts(s);
        } else {
            int index = alert_index(s, &name, id);
            if (index >= 0)
                remove_alert(s, index);
        }
        if (count != s->active)
            printf("APK_NOTIFICATION_REMOVE count=%d active=%d\n", count - s->active, s->active);
        return platform_status(out, EX_NONE);
    }
    if (code == NOTIFY_TEXT)
        return enqueue(s, in, out);
    if (code == NOTIFY_CUSTOM)
        return reply(out, 0);
    if (code == NOTIFY_CANCEL) {
        AIBinder *token = NULL;
        if (!OK(AParcel_readStrongBinder(in, &token)) || !token || !END(in)) {
            if (token)
                AIBinder_decStrong(token);
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
        int index = find(s, token);
        AIBinder_decStrong(token);
        if (index == 0 && s->queue[0].until)
            s->queue[0].cancelled = true;
        else if (index >= 0)
            erase(s, index);
        return platform_status(out, EX_NONE);
    }
    if (code == NOTIFY_PACKAGE && !integer(in, (int32_t)AIBinder_getCallingUid()))
        return platform_status(out, EX_SECURITY);
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (s->enabled && (code == NOTIFY_PACKAGE || code == NOTIFY_ENABLED || code == NOTIFY_IMPORTANCE))
        return reply(out, code == NOTIFY_IMPORTANCE ? 3 : 1);
    // No policy access, bubbles or paused state.
    return reply(out, 0);
}

// Preview transaction 2 observes the head. Transaction 3 acknowledges
// a frame containing that ID (or 0 for a clean frame). Callbacks follow
// scanout, including cancellation and expiry of an already visible toast.
binder_status_t notification_update(struct notification *s, transaction_code_t code, const AParcel *in,
                                    AParcel *out, int64_t now) {
    int32_t shown;
    if (!OK(AParcel_readInt32(in, &shown)) || shown < 0 || !END(in) || now < 0)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    struct toast *head = s->count ? &s->queue[0] : NULL;
    bool remove = head && (head->cancelled || (head->until && now >= head->until));
    int32_t next = head && !remove ? head->id : 0;
    if (code == 2) {
        binder_status_t status = reply(out, next);
        if (status == STATUS_OK && next && next != shown)
            status = AParcel_appendFrom(head->text, out, 0, AParcel_getDataSize(head->text));
        return status;
    }
    if (code != 3)
        return STATUS_UNKNOWN_TRANSACTION;
    if (head && !shown && head->until && remove) {
        printf("APK_TOAST_HIDE id=%d reason=%s elapsed_ms=%" PRId64 "\n", head->id,
               head->cancelled ? "cancel" : "timeout", now - head->until + head->duration);
        callback(head->callback, TOAST_HIDDEN);
        erase(s, 0);
    } else if (head && shown == head->id && !head->until) {
        head->until = now + head->duration;
        callback(head->callback, TOAST_SHOWN);
    }
    return platform_status(out, EX_NONE);
}

void notification_close(struct notification *s) {
    clear_alerts(s);
    channels_close(&s->channels);
    while (s->count)
        erase(s, s->count - 1);
    if (s->service)
        AIBinder_decStrong(s->service);
    *s = (struct notification){0};
}
