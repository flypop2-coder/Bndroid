// Dynamic action-only receivers within the attached process. The only
// sticky state is the system's fixed power source. No cross-app traffic.
#include "receivers.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>
#include <stdlib.h>

// Matches the opaque allocation-free Rust Actions representation.
struct receiver_actions {
    uint8_t bytes[4096];
};
int32_t bndroid_receiver_register(struct receiver_actions *actions, const char *package, const char *name);
bool bndroid_receiver_matches(const struct receiver_actions *actions, const char *name);

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

static bool same(AIBinder *a, AIBinder *b) { return a && b && !AIBinder_lt(a, b) && !AIBinder_lt(b, a); }

static void release(struct receivers *s, int i) {
    if (s->slots[i].target)
        AIBinder_decStrong(s->slots[i].target);
    if (s->slots[i].tick && --s->ticking == 0)
        s->next_minute = 0;
    free(s->slots[i].actions);
    memset(&s->slots[i], 0, sizeof(s->slots[i]));
}

static binder_status_t deliver(AIBinder *app, AIBinder *target, const AParcel *intent, bool sticky,
                               int32_t result);

static bool filter(const AParcel *in, bool *tick, bool *battery, const char *package,
                   struct receiver_actions *actions, int *local) {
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
        *local = bndroid_receiver_register(actions, package, action.data);
        if (*local < 0)
            return false;
    }
    // Android 16 encodes five optional string lists, then SSP, authority
    // and path counts. An action-only filter has no matching constraints.
    for (int i = 0; i < 8; ++i)
        if (!integer(in, 0))
            return false;
    return OK(AParcel_readInt32(in, &priority)) && integer(in, 0) && integer(in, 0) && integer(in, 0) &&
           integer(in, 0) && OK(AParcel_readInt32(in, &order)) && integer(in, 0) && integer(in, 0);
}

static binder_status_t broadcast(struct receivers *s, const struct package *pkg, AIBinder *app,
                                 const AParcel *in, AParcel *out);

binder_status_t receivers_update(struct receivers *s, const struct package *pkg, AIBinder *app,
                                 transaction_code_t code, const AParcel *in, AParcel *out) {
    if (code == ACTIVITY_BROADCAST)
        return broadcast(s, pkg, app, in, out);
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
        bool power = false, local = false;
        for (int i = 0; i < MAX_RECEIVERS; ++i) {
            if (same(target, s->slots[i].target)) {
                power |= s->slots[i].battery;
                local |= s->slots[i].actions != NULL;
                release(s, i);
                ++removed;
            }
        }
        printf("APK_%s_UNREGISTER removed=%d\n",
               power   ? "BATTERY"
               : local ? "BROADCAST"
                       : "RECEIVER",
               removed);
        error = EX_NONE;
        goto done;
    }
    int slot = -1, local = 0;
    struct receiver_actions staged = {0};
    for (int i = 0; target && i < MAX_RECEIVERS; ++i) {
        if (same(target, s->slots[i].target)) {
            slot = i;
            if (s->slots[i].actions)
                staged = *s->slots[i].actions;
            break;
        }
        if (slot < 0 && !s->slots[i].target)
            slot = i;
    }
    if (!filter(in, &tick, &battery, pkg->name, &staged, &local) || !read_name(in, &permission, true) ||
        !integer(in, 0) || !OK(AParcel_readInt32(in, &flags)) || (flags & ~7) ||
        ((flags & 4) && (flags & 3)) || !END(in))
        goto done;
    error = EX_NONE;
    if (permission.length != -1) {
        tick = battery = false;
        local = 0;
    }
    if (target) {
        struct receiver_actions *copy = local ? malloc(sizeof(staged)) : NULL;
        if (slot < 0 || (local && !copy) ||
            (battery && !OK(deliver(app, target, pkg->catalog.battery, true, 0)))) {
            free(copy);
            error = EX_ILLEGAL_STATE;
            goto done;
        }
        if (!s->slots[slot].target) {
            s->slots[slot].target = target;
            target = NULL;
            if (!local)
                printf("APK_%s_REGISTER tick=%d\n", battery ? "BATTERY" : "RECEIVER", tick);
        }
        if (copy) {
            *copy = staged;
            free(s->slots[slot].actions);
            s->slots[slot].actions = copy;
            printf("APK_BROADCAST_REGISTER actions=%d\n", local);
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

static binder_status_t deliver(AIBinder *app, AIBinder *target, const AParcel *intent, bool sticky,
                               int32_t result) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(app, &request);
    if (OK(status))
        status = AParcel_writeStrongBinder(request, target);
    if (OK(status))
        status = AParcel_appendFrom(intent, request, 0, AParcel_getDataSize(intent));
    // Result code, null data/extras, unordered, sticky, assume delivered,
    // user 0, foreground process state, no shared sender UID or package.
    const int32_t args[] = {result, -1, 0, 0, sticky, 1, 0, 2, -1, -1};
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

// Only ordinary unordered broadcasts issued by Context.sendBroadcast
// for user 0. No result endpoint, permissions, exclusions, options or AppOp.
static bool broadcast_tail(const AParcel *in) {
    AIBinder *callback = NULL;
    if (!integer(in, -1) || !OK(AParcel_readStrongBinder(in, &callback)))
        return false;
    if (callback) {
        AIBinder_decStrong(callback);
        return false;
    }
    const int32_t tail[] = {-1, -1, 0, -1, -1, -1, -1, 0, 0, 0, 0};
    for (size_t i = 0; i < sizeof(tail) / sizeof(tail[0]); ++i)
        if (!integer(in, tail[i]))
            return false;
    return END(in);
}

static binder_status_t broadcast(struct receivers *s, const struct package *pkg, AIBinder *app,
                                 const AParcel *in, AParcel *out) {
    struct name attribution;
    if (!package_application_thread(app, in) || !read_name(in, &attribution, true))
        return platform_status(out, EX_SECURITY);
    AParcel *intent = NULL;
    char action[256];
    bool scoped = false;
    if (!package_broadcast_intent(pkg, in, action, &intent, &scoped))
        return platform_status(out, EX_SECURITY);
    if (!broadcast_tail(in)) {
        AParcel_delete(intent);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    int sent = receivers_send(s, app, action, intent, -1);
    AParcel_delete(intent);
    if (sent < 0)
        return platform_status(out, EX_ILLEGAL_STATE);
    printf("APK_BROADCAST_SEND scoped=%d delivered=%d\n", scoped, sent);
    binder_status_t status = platform_status(out, EX_NONE);
    return OK(status) ? AParcel_writeInt32(out, 0) : status;
}

int receivers_send(struct receivers *s, AIBinder *app, const char *action, const AParcel *intent,
                   int32_t result) {
    int sent = 0;
    for (int i = 0; i < MAX_RECEIVERS; ++i) {
        if (!s->slots[i].actions || !bndroid_receiver_matches(s->slots[i].actions, action))
            continue;
        if (!OK(deliver(app, s->slots[i].target, intent, false, result)))
            return -1;
        ++sent;
    }
    return sent;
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
            if (s->slots[i].tick && OK(deliver(app, s->slots[i].target, pkg->tick, false, 0)))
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
