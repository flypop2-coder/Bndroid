// Dynamic action-only receivers within the attached process. The only
// sticky state is the system's fixed power source. No cross-app traffic.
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
    s->slots[i].tick = s->slots[i].battery = false;
}

static binder_status_t deliver(AIBinder *app, AIBinder *target, const AParcel *intent, bool sticky);

static bool filter(const AParcel *in, bool *tick, bool *battery) {
    int32_t count, priority, order;
    struct name action;
    if (!integer(in, 1) || !OK(AParcel_readInt32(in, &count)) || count < 0 || count > 64)
        return false;
    for (int32_t i = 0; i < count; ++i) {
        if (!read_name(in, &action, false))
            return false;
        if (!strcmp(action.data, "android.intent.action.TIME_TICK"))
            *tick = true;
        if (!strcmp(action.data, "android.intent.action.BATTERY_CHANGED"))
            *battery = true;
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
    bool tick = false, battery = false;
    int32_t flags, error = EX_ILLEGAL_ARGUMENT;
    if (!OK(AParcel_readStrongBinder(in, &target)) || (target && !AIBinder_isRemote(target)))
        goto done;
    if (!add) {
        if (!target || !END(in))
            goto done;
        int removed = 0;
        bool power = false;
        for (int i = 0; i < MAX_RECEIVERS; ++i) {
            if (same(target, s->slots[i].target)) {
                power |= s->slots[i].battery;
                release(s, i);
                ++removed;
            }
        }
        printf("APK_%s_UNREGISTER removed=%d\n", power ? "BATTERY" : "RECEIVER", removed);
        error = EX_NONE;
        goto done;
    }
    if (!filter(in, &tick, &battery) || !read_name(in, &permission, true) || !integer(in, 0) ||
        !OK(AParcel_readInt32(in, &flags)) || (flags & ~7) || ((flags & 4) && (flags & 3)) || !END(in))
        goto done;
    error = EX_NONE;
    if (permission.length != -1)
        tick = battery = false;
    if (target) {
        int slot = -1;
        for (int i = 0; i < MAX_RECEIVERS; ++i) {
            if (same(target, s->slots[i].target)) {
                slot = i;
                break;
            }
            if (slot < 0 && !s->slots[i].target)
                slot = i;
        }
        if (slot < 0 || (battery && !OK(deliver(app, target, pkg->catalog.battery, true)))) {
            error = EX_ILLEGAL_STATE;
            goto done;
        }
        if (!s->slots[slot].target) {
            s->slots[slot].target = target;
            target = NULL;
            printf("APK_%s_REGISTER tick=%d\n", battery ? "BATTERY" : "RECEIVER", tick);
        }
        s->slots[slot].battery |= battery;
        if (tick && !s->slots[slot].tick) {
            s->slots[slot].tick = true;
            ++s->ticking;
        }
    }
done:
    if (target)
        AIBinder_decStrong(target);
    binder_status_t status = platform_status(out, error);
    if (!OK(status) || error != EX_NONE || !add)
        return status;
    if (!battery)
        return AParcel_writeInt32(out, 0);
    AParcel *item = pkg->catalog.battery;
    printf("APK_BATTERY_STICKY present=0 plugged=1\n");
    return AParcel_appendFrom(item, out, 0, AParcel_getDataSize(item));
}

static binder_status_t deliver(AIBinder *app, AIBinder *target, const AParcel *intent, bool sticky) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(app, &request);
    if (OK(status))
        status = AParcel_writeStrongBinder(request, target);
    if (OK(status))
        status = AParcel_appendFrom(intent, request, 0, AParcel_getDataSize(intent));
    // Result code, null data/extras, unordered, sticky, assume delivered,
    // user 0, foreground process state, no shared sender UID or package.
    const int32_t args[] = {0, -1, 0, 0, sticky, 1, 0, 2, -1, -1};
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
            if (s->slots[i].tick && OK(deliver(app, s->slots[i].target, pkg->tick, false)))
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
