// One-shot listener alarms for the admitted process only. A session never
// wakes another process, grants exact-alarm privileges or adjusts the RTC.
#include "alarms.h"
#include "senders.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

static bool same(AIBinder *a, AIBinder *b) { return a && b && !AIBinder_lt(a, b) && !AIBinder_lt(b, a); }

static void drop(struct alarms *s, struct session_alarm *a) {
    if (a->target) {
        AIBinder_decStrong(a->target);
        *a = (struct session_alarm){0};
        --s->live;
    }
}

static binder_status_t cancel(struct alarms *s, const AParcel *in, AParcel *out, bool completion) {
    AIBinder *target = NULL;
    if (!OK(AParcel_readStrongBinder(in, &target)) || !target || !AIBinder_isRemote(target) || !END(in)) {
        if (target)
            AIBinder_decStrong(target);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    bool found = false;
    for (int i = 0; i < MAX_SESSION_ALARMS; ++i) {
        struct session_alarm *a = &s->slots[i];
        if (a->firing == completion && same(target, a->target)) {
            drop(s, a);
            found = true;
            break;
        }
    }
    AIBinder_decStrong(target);
    if (found)
        printf("APK_ALARM_%s live=%d\n", completion ? "COMPLETE" : "CANCEL", s->live);
    return platform_status(out, completion && !found ? EX_ILLEGAL_STATE : EX_NONE);
}

static binder_status_t schedule(struct alarms *s, struct senders *senders, const AParcel *in,
                                AParcel *out) {
    AIBinder *target = NULL;
    struct name tag;
    int64_t trigger, window, interval;
    int32_t type, flags, pending;
    if (!OK(AParcel_readInt32(in, &type)) || type < 0 || type > 3 || !OK(AParcel_readInt64(in, &trigger)) ||
        trigger < 0 || !OK(AParcel_readInt64(in, &window)) || window < -1 ||
        !OK(AParcel_readInt64(in, &interval)) || interval != 0 || !OK(AParcel_readInt32(in, &flags)) ||
        flags != 0 || !OK(AParcel_readInt32(in, &pending)) || (pending != 0 && pending != 1))
        return platform_status(out, EX_UNSUPPORTED_OPERATION);
    if (pending) {
        if (window == 0)
            return platform_status(out, EX_SECURITY);
        return senders_alarm(senders, in, out, type, trigger);
    }
    if (!OK(AParcel_readStrongBinder(in, &target)) || !target || !AIBinder_isRemote(target) ||
        !read_name(in, &tag, true) || !integer(in, 0) || !integer(in, 0) || !END(in) ||
        !AIBinder_associateClass(target, s->listener_type)) {
        if (target)
            AIBinder_decStrong(target);
        return platform_status(out, EX_UNSUPPORTED_OPERATION);
    }
    struct session_alarm *slot = NULL;
    for (int i = 0; i < MAX_SESSION_ALARMS; ++i) {
        struct session_alarm *a = &s->slots[i];
        if (!a->target && !slot)
            slot = a;
        if (!a->firing && same(a->target, target)) {
            slot = a;
            break;
        }
    }
    if (!slot) {
        AIBinder_decStrong(target);
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    drop(s, slot);
    *slot = (struct session_alarm){.target = target, .deadline = trigger, .elapsed = type >= 2};
    ++s->live;
    printf("APK_ALARM_SET elapsed=%d live=%d\n", slot->elapsed, s->live);
    return platform_status(out, EX_NONE);
}

binder_status_t alarm_query(struct alarms *s, struct senders *senders, AIBinder *binder,
                            const char *package, transaction_code_t code, const AParcel *in, AParcel *out) {
    if (binder == s->completion)
        return code == ALARM_COMPLETE ? cancel(s, in, out, true) : STATUS_UNKNOWN_TRANSACTION;
    if (binder != s->service)
        return STATUS_UNKNOWN_TRANSACTION;
    struct name name;
    switch (code) {
    case ALARM_REMOVE: {
        int32_t pending;
        if (!OK(AParcel_readInt32(in, &pending)) || (pending != 0 && pending != 1))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        return pending ? senders_alarm(senders, in, out, -1, 0) : cancel(s, in, out, false);
    }
    case ALARM_SET:
    case ALARM_REMOVE_ALL:
    case ALARM_CAN_EXACT:
    case ALARM_HAS_EXACT:
        if (!read_name(in, &name, false) || strcmp(name.data, package))
            return platform_status(out, EX_SECURITY);
        if (code == ALARM_SET)
            return schedule(s, senders, in, out);
        if (code == ALARM_HAS_EXACT && !integer(in, 0))
            return platform_status(out, EX_SECURITY);
        break;
    case ALARM_NEXT:
        if (!integer(in, 0))
            return platform_status(out, EX_SECURITY);
        break;
    case ALARM_WAKE:
    case ALARM_CONFIG:
        break;
    case ALARM_SET_TIME:
    case ALARM_SET_ZONE:
        return platform_status(out, EX_SECURITY);
    default:
        fprintf(stderr, "APK_ALARM_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (code == ALARM_REMOVE_ALL) {
        senders_unschedule_all(senders);
        for (int i = 0; i < MAX_SESSION_ALARMS; ++i)
            if (!s->slots[i].firing)
                drop(s, &s->slots[i]);
        return platform_status(out, EX_NONE);
    }
    binder_status_t status = platform_status(out, EX_NONE);
    if (!OK(status))
        return status;
    return code == ALARM_WAKE ? AParcel_writeInt64(out, INT64_MAX) : AParcel_writeInt32(out, 0);
}

static binder_status_t fire(struct alarms *s, AIBinder *target) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(target, &request);
    if (OK(status))
        status = AParcel_writeStrongBinder(request, s->completion);
    if (OK(status))
        status = AIBinder_transact(target, ALARM_FIRE, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return status;
}

int alarms_dispatch(struct alarms *s, int64_t wall, int64_t elapsed) {
    int wait = -1;
    if (wall < 0 || elapsed < 0 || elapsed > INT64_MAX - 60000)
        return -1;
    for (int i = 0; i < MAX_SESSION_ALARMS; ++i) {
        struct session_alarm *a = &s->slots[i];
        if (!a->target)
            continue;
        int64_t now = a->elapsed ? elapsed : wall;
        if (a->deadline <= now) {
            if (a->firing) {
                fprintf(stderr, "APK_ALARM_COMPLETION_TIMEOUT\n");
                drop(s, a);
                continue;
            }
            // ListenerWrapper holds one completion Binder. A new pending
            // alarm for the same listener waits until that callback ends.
            bool busy = false;
            for (int j = 0; j < MAX_SESSION_ALARMS; ++j)
                busy |= s->slots[j].firing && same(a->target, s->slots[j].target);
            if (busy) {
                if (wait < 0 || wait > 100)
                    wait = 100;
                continue;
            }
            binder_status_t status = fire(s, a->target);
            if (!OK(status)) {
                fprintf(stderr, "APK_ALARM_FAILED status=%d\n", status);
                drop(s, a);
                continue;
            }
            printf("APK_ALARM_FIRE elapsed=%d\n", a->elapsed);
            a->elapsed = a->firing = true;
            now = elapsed;
            a->deadline = elapsed + 60000;
        }
        int64_t delay = a->deadline - now;
        if (wait < 0 || delay < wait)
            wait = delay > INT32_MAX ? INT32_MAX : (int)delay;
    }
    return wait;
}

void alarms_close(struct alarms *s) {
    for (int i = 0; i < MAX_SESSION_ALARMS; ++i)
        drop(s, &s->slots[i]);
    if (s->completion)
        AIBinder_decStrong(s->completion);
    if (s->service)
        AIBinder_decStrong(s->service);
    *s = (struct alarms){0};
}
