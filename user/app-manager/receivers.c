// Dynamic action-only receivers within the attached process. No sticky
// state, manifest dispatch, or sender/receiver traffic with other apps.
#include "receivers.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

static bool same(AIBinder *a, AIBinder *b) { return a && b && !AIBinder_lt(a, b) && !AIBinder_lt(b, a); }

static void release(struct receivers *s, int i) {
    if (s->slots[i].target)
        AIBinder_decStrong(s->slots[i].target);
    if (s->slots[i].tick && --s->ticking == 0)
        s->next_minute = 0;
    s->slots[i].target = NULL;
    s->slots[i].tick = false;
}

static bool filter(const AParcel *in, bool *tick) {
    int32_t count, priority, order;
    struct name action;
    if (!integer(in, 1) || !OK(AParcel_readInt32(in, &count)) || count < 0 || count > 64)
        return false;
    for (int32_t i = 0; i < count; ++i) {
        if (!read_name(in, &action, false))
            return false;
        if (!strcmp(action.data, "android.intent.action.TIME_TICK"))
            *tick = true;
    }
    // Android 16 encodes five optional string lists, then SSP, authority
    // and path counts. An action-only filter has no matching constraints.
    for (int i = 0; i < 8; ++i)
        if (!integer(in, 0))
            return false;
    return OK(AParcel_readInt32(in, &priority)) && integer(in, 0) && integer(in, 0) && integer(in, 0) &&
           integer(in, 0) && OK(AParcel_readInt32(in, &order)) && integer(in, 0) && integer(in, 0);
}

binder_status_t receivers_update(struct receivers *s, const struct package *pkg, AIBinder *app,
                                 transaction_code_t code, const AParcel *in, AParcel *out) {
    struct name name, permission;
    bool add = code == ACTIVITY_RECEIVER;
    if (add && (!package_application_thread(app, in) || !read_name(in, &name, false) ||
                strcmp(name.data, pkg->name) || !read_name(in, &name, true) || !read_name(in, &name, true)))
        return platform_status(out, EX_SECURITY);
    AIBinder *target = NULL;
    bool tick = false;
    int32_t flags, error = EX_ILLEGAL_ARGUMENT;
    if (!OK(AParcel_readStrongBinder(in, &target)) || (target && !AIBinder_isRemote(target)))
        goto done;
    if (!add) {
        if (!target || !END(in))
            goto done;
        int removed = 0;
        for (int i = 0; i < MAX_RECEIVERS; ++i) {
            if (same(target, s->slots[i].target)) {
                release(s, i);
                ++removed;
            }
        }
        printf("APK_RECEIVER_UNREGISTER removed=%d\n", removed);
        error = EX_NONE;
        goto done;
    }
    if (!filter(in, &tick) || !read_name(in, &permission, true) || !integer(in, 0) ||
        !OK(AParcel_readInt32(in, &flags)) || (flags & ~7) || ((flags & 4) && (flags & 3)) || !END(in))
        goto done;
    error = EX_NONE;
    if (target) {
        // The guest produces only TIME_TICK. A permission-constrained
        // registration is never eligible for an unverified sender.
        if (permission.length != -1)
            tick = false;
        int free_slot = -1;
        for (int i = 0; i < MAX_RECEIVERS; ++i) {
            if (same(target, s->slots[i].target)) {
                if (tick && !s->slots[i].tick) {
                    s->slots[i].tick = true;
                    ++s->ticking;
                }
                goto done;
            }
            if (free_slot == -1 && !s->slots[i].target)
                free_slot = i;
        }
        if (free_slot < 0) {
            error = EX_ILLEGAL_STATE;
            goto done;
        }
        s->slots[free_slot].target = target;
        s->slots[free_slot].tick = tick;
        target = NULL;
        if (tick)
            ++s->ticking;
        printf("APK_RECEIVER_REGISTER tick=%d\n", tick);
    }
done:
    if (target)
        AIBinder_decStrong(target);
    binder_status_t status = platform_status(out, error);
    return OK(status) && error == EX_NONE && add ? AParcel_writeInt32(out, 0) : status;
}

static binder_status_t minute(AIBinder *app, AIBinder *target, AParcel *tick) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(app, &request);
    if (OK(status))
        status = AParcel_writeStrongBinder(request, target);
    if (OK(status))
        status = AParcel_appendFrom(tick, request, 0, AParcel_getDataSize(tick));
    // Result code, null data/extras, unordered, nonsticky, assume delivered,
    // user 0, foreground process state, no shared sender UID or package.
    const int32_t args[] = {0, -1, 0, 0, 0, 1, 0, 2, -1, -1};
    for (size_t i = 0; OK(status) && i < sizeof(args) / sizeof(args[0]); ++i)
        status = AParcel_writeInt32(request, args[i]);
    if (OK(status))
        status = AIBinder_transact(app, APPLICATION_RECEIVER, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return status;
}

// Re-check wall time on both poll timeout and Binder activity. A busy
// foreground app cannot starve delivery, and missed minutes never burst.
int receivers_tick(struct receivers *s, const struct package *pkg, AIBinder *app, int64_t now) {
    if (!app || !pkg->tick || now < 0 || now > INT64_MAX - 60000 || !s->ticking)
        return -1;
    int64_t next = now + 60000 - now % 60000;
    if (s->next_minute && now >= s->next_minute) {
        int sent = 0;
        for (int i = 0; i < MAX_RECEIVERS; ++i)
            if (s->slots[i].tick && OK(minute(app, s->slots[i].target, pkg->tick)))
                ++sent;
        printf("APK_RECEIVER_MINUTE delivered=%d\n", sent);
    }
    s->next_minute = next;
    return (int)(next - now);
}

void receivers_close(struct receivers *s) {
    for (int i = 0; i < MAX_RECEIVERS; ++i)
        release(s, i);
}
