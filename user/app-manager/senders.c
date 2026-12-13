// Immutable, session-local PendingIntent broadcast tokens. Binder identity
// (never a caller-supplied slot number) authorizes each operation.
#include "senders.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>
#include <string.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

#define ONE_SHOT 0x40000000
#define NO_CREATE 0x20000000
#define CANCEL_CURRENT 0x10000000
#define UPDATE_CURRENT 0x08000000
#define IMMUTABLE 0x04000000

static bool null_token(const AParcel *in) {
    AIBinder *token = NULL;
    if (!OK(AParcel_readStrongBinder(in, &token)))
        return false;
    if (!token)
        return true;
    AIBinder_decStrong(token);
    return false;
}

static struct pending_broadcast *lookup(struct senders *s, const AParcel *in) {
    AIBinder *token = NULL;
    if (!OK(AParcel_readStrongBinder(in, &token)) || !token)
        return NULL;
    struct pending_broadcast *found = NULL;
    for (int i = 0; i < MAX_SENDERS; ++i) {
        AIBinder *own = s->slots[i].token;
        if (own && !AIBinder_lt(token, own) && !AIBinder_lt(own, token)) {
            found = &s->slots[i];
            break;
        }
    }
    AIBinder_decStrong(token);
    return found;
}

static void unschedule(struct senders *s, struct pending_broadcast *item) {
    if (item->scheduled) {
        item->scheduled = false;
        --s->scheduled;
    }
}

static void release(struct senders *s, struct pending_broadcast *item) {
    if (!item->token)
        return;
    unschedule(s, item);
    AIBinder_decStrong(item->token);
    AParcel_delete(item->intent);
    *item = (struct pending_broadcast){0};
    --s->live;
}

static binder_status_t answer(AParcel *out, AIBinder *token) {
    binder_status_t status = platform_status(out, EX_NONE);
    return OK(status) ? AParcel_writeStrongBinder(out, token) : status;
}

static binder_status_t obtain(struct senders *s, const struct package *pkg, const AParcel *in,
                              AParcel *out) {
    struct name owner, attribution;
    int32_t type, request, flags;
    if (!OK(AParcel_readInt32(in, &type)) || type < 1 || type > 5 || !read_name(in, &owner, false) ||
        strcmp(owner.data, pkg->name))
        return platform_status(out, EX_SECURITY);

    // One local Intent with an optional explicit component and scalar extras.
    // Unsupported requests keep the offline profile's null-sender behavior.
    struct broadcast_route route;
    AParcel *intent = NULL;
    if (type != 1 || !read_name(in, &attribution, true) || !null_token(in) || !integer(in, -1) ||
        !OK(AParcel_readInt32(in, &request)) || !integer(in, 1) ||
        !package_broadcast_intent(pkg, in, &route, &intent) || !integer(in, -1) ||
        !OK(AParcel_readInt32(in, &flags)) || !(flags & IMMUTABLE) ||
        (flags & ~(IMMUTABLE | ONE_SHOT | NO_CREATE | UPDATE_CURRENT | CANCEL_CURRENT)) ||
        !integer(in, 0) || !integer(in, 0) || !END(in)) {
        if (intent)
            AParcel_delete(intent);
        printf("APK_SENDER_UNAVAILABLE type=%d\n", type);
        return answer(out, NULL);
    }

    bool once = (flags & ONE_SHOT) != 0;
    struct pending_broadcast *free_slot = NULL, *item = NULL;
    for (int i = 0; i < MAX_SENDERS; ++i) {
        struct pending_broadcast *entry = &s->slots[i];
        if (!entry->token) {
            if (!free_slot)
                free_slot = entry;
        } else if (entry->request == request && entry->once == once &&
                   entry->route.scoped == route.scoped && entry->route.target == route.target &&
                   !strcmp(entry->route.action, route.action) &&
                   !strcmp(entry->route.identifier, route.identifier)) {
            item = entry;
            break;
        }
    }
    if (item && !(flags & CANCEL_CURRENT)) {
        if (flags & UPDATE_CURRENT) {
            AParcel_delete(item->intent);
            item->intent = intent;
        } else {
            AParcel_delete(intent);
        }
        printf("APK_PENDING_REUSE updated=%d\n", (flags & UPDATE_CURRENT) != 0);
        return answer(out, item->token);
    }
    if (flags & NO_CREATE) {
        if (item)
            release(s, item);
        AParcel_delete(intent);
        printf("APK_PENDING_MISS\n");
        return answer(out, NULL);
    }
    struct pending_broadcast *slot = item ? item : free_slot;
    AIBinder *token = slot ? AIBinder_new(s->type, s) : NULL;
    if (!token) {
        AParcel_delete(intent);
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    // Write the response before dropping an old identity. The manager polls
    // on one thread so the new token is live before the caller can use it.
    binder_status_t status = answer(out, token);
    if (!OK(status)) {
        AIBinder_decStrong(token);
        AParcel_delete(intent);
        return status;
    }
    if (item)
        release(s, item);
    *slot = (struct pending_broadcast){
        .token = token, .intent = intent, .request = request, .once = once, .route = route};
    ++s->live;
    printf("APK_PENDING_CREATE once=%d replaced=%d live=%d\n", once, item != NULL, s->live);
    return status;
}

static int dispatch(struct senders *s, struct pending_broadcast *item, struct receivers *receivers,
                    AIBinder *app, int32_t result, bool alarm) {
    if (!item || !app)
        return -1;
    if (alarm)
        unschedule(s, item);
    int sent = receivers_send(receivers, app, &item->route, item->intent, result);
    if (item->once)
        release(s, item);
    printf("APK_PENDING_SEND alarm=%d delivered=%d live=%d\n", alarm, sent, s->live);
    return sent < 0 ? -1 : 0;
}

bool senders_handle(transaction_code_t code) {
    return code == ACTIVITY_SENDER || code == ACTIVITY_CANCEL_SENDER || code == ACTIVITY_SENDER_INFO ||
           code == ACTIVITY_SEND;
}

binder_status_t senders_query(struct senders *s, struct receivers *receivers, const struct package *pkg,
                              AIBinder *app, transaction_code_t code, const AParcel *in, AParcel *out) {
    if (code == ACTIVITY_SENDER)
        return obtain(s, pkg, in, out);
    if (code == ACTIVITY_SEND && !package_application_thread(app, in))
        return platform_status(out, EX_SECURITY);
    struct pending_broadcast *item = lookup(s, in);
    if (code == ACTIVITY_SEND) {
        // No whitelist token, fill-in arguments, completion callback,
        // required permission, or caller-supplied launch options.
        int32_t result;
        if (!null_token(in) || !OK(AParcel_readInt32(in, &result)) || !integer(in, 0) || !integer(in, -1) ||
            !null_token(in) || !integer(in, -1) || !integer(in, 0) || !END(in))
            return platform_status(out, EX_UNSUPPORTED_OPERATION);
        int32_t value = dispatch(s, item, receivers, app, result, false);
        if (!item)
            printf("APK_PENDING_CANCELED\n");
        binder_status_t status = platform_status(out, EX_NONE);
        return OK(status) ? AParcel_writeInt32(out, value) : status;
    }
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (code == ACTIVITY_CANCEL_SENDER) {
        if (item) {
            release(s, item);
            printf("APK_PENDING_CANCEL live=%d scheduled=%d\n", s->live, s->scheduled);
        }
        return platform_status(out, EX_NONE);
    }
    // Android 16 ActivityManager.PendingIntentInfo is parcelled in this order.
    if (!item)
        return platform_status(out, EX_ILLEGAL_STATE);
    binder_status_t status = platform_status(out, EX_NONE);
    if (OK(status))
        status = AParcel_writeInt32(out, 1);
    if (OK(status))
        status = AParcel_writeString(out, pkg->name, (int32_t)strlen(pkg->name));
    if (OK(status))
        status = AParcel_writeInt32(out, (int32_t)AIBinder_getCallingUid());
    if (OK(status))
        status = AParcel_writeBool(out, true);
    if (OK(status))
        status = AParcel_writeInt32(out, 1);
    return status;
}

// A PendingIntent alarm has a typed token followed by a null IAlarmListener.
// The scheduling entry is attached to the identity, so UPDATE_CURRENT replaces
// the payload seen at delivery, and cancellation immediately frees the deadline.
binder_status_t senders_alarm(struct senders *s, const AParcel *in, AParcel *out, int type,
                              int64_t deadline) {
    struct pending_broadcast *item = lookup(s, in);
    if (!null_token(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (type == -1) {
        if (!END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (item)
            unschedule(s, item);
        printf("APK_PENDING_UNSCHEDULE scheduled=%d\n", s->scheduled);
        return platform_status(out, EX_NONE);
    }
    if (!item || (type != 1 && type != 3) || !integer(in, -1) || !integer(in, 0) || !integer(in, 0) ||
        !END(in))
        return platform_status(out, EX_UNSUPPORTED_OPERATION);
    if (!item->scheduled)
        ++s->scheduled;
    item->scheduled = true;
    item->deadline = deadline;
    item->elapsed = type == 3;
    printf("APK_PENDING_SCHEDULE elapsed=%d scheduled=%d\n", item->elapsed, s->scheduled);
    return platform_status(out, EX_NONE);
}

int senders_dispatch(struct senders *s, struct receivers *receivers, AIBinder *app, int64_t wall,
                     int64_t elapsed) {
    if (wall < 0 || elapsed < 0)
        return -1;
    int wait = -1;
    for (int i = 0; i < MAX_SENDERS; ++i) {
        struct pending_broadcast *item = &s->slots[i];
        if (!item->scheduled)
            continue;
        int64_t delay = item->deadline - (item->elapsed ? elapsed : wall);
        if (delay <= 0) {
            dispatch(s, item, receivers, app, 0, true);
        } else if (wait < 0 || delay < wait) {
            wait = delay > INT32_MAX ? INT32_MAX : (int)delay;
        }
    }
    return wait;
}

void senders_unschedule_all(struct senders *s) {
    for (int i = 0; i < MAX_SENDERS; ++i)
        unschedule(s, &s->slots[i]);
}

void senders_close(struct senders *s) {
    for (int i = 0; i < MAX_SENDERS; ++i)
        release(s, &s->slots[i]);
}
