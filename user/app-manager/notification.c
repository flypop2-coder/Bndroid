// Text toasts for one foreground display. No notification posting rights,
// custom app windows, action Intents, or data shared with the host.
#include "notification.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>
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

binder_status_t notification_query(struct notification *s, const char *package, transaction_code_t code,
                                   const AParcel *in, AParcel *out) {
    switch (code) {
    case NOTIFY_CHANNELS:
    case NOTIFY_CHANNEL:
    case NOTIFY_CREATE:
    case NOTIFY_DELETE:
    case NOTIFY_GROUPS:
    case NOTIFY_GROUPS_EMPTY:
    case NOTIFY_POST:
        return channels_query(&s->channels, package, code, in, out);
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
    if (code == NOTIFY_DISMISS || code == NOTIFY_DISMISS_ALL || code == NOTIFY_ACTIVE) {
        if (code == NOTIFY_DISMISS) {
            int32_t id;
            if (!read_name(in, &name, false) || strcmp(name.data, package))
                return platform_status(out, EX_SECURITY);
            if (!read_name(in, &name, true) || !OK(AParcel_readInt32(in, &id)))
                return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
        if (!integer(in, 0) || !END(in))
            return platform_status(out, EX_SECURITY);
        // Posting is unavailable, so there are no active notifications to remove.
        if (code == NOTIFY_ACTIVE) {
            binder_status_t status = reply(out, 1);
            return status == STATUS_OK ? AParcel_writeInt32(out, 0) : status;
        }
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
    // IMPORTANCE_NONE, notifications disabled, no policy access, not paused.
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
    channels_close(&s->channels);
    while (s->count)
        erase(s, s->count - 1);
    if (s->service)
        AIBinder_decStrong(s->service);
    *s = (struct notification){0};
}
