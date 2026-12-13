// Dynamic and explicit manifest receivers in the attached process. The only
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

static bool bounded(const AParcel *in, int32_t max, int32_t *value) {
    return OK(AParcel_readInt32(in, value)) && *value >= 0 && *value <= max;
}

// All emitted broadcasts currently have no URI, MIME type or categories.
// Categories in a filter need not appear in an Intent. A nonempty scheme
// or type requirement, however, must never become an action-only match.
static bool constraints(const AParcel *in, bool *accept) {
    struct name item;
    int32_t present, count, n, kind;
    for (int i = 0; i < 5; ++i) {
        if (!bounded(in, 1, &present))
            return false;
        if (!present)
            continue;
        if (!bounded(in, 64, &count))
            return false;
        bool empty_scheme = false;
        for (int j = 0; j < count; ++j) {
            if (!read_name(in, &item, true) || item.length < 1)
                return false;
            empty_scheme |= item.length == 1;
        }
        // Categories, schemes, static types, resolved types and MIME groups.
        if (count && ((i == 1 && !empty_scheme) || i >= 2))
            *accept = false;
    }
    for (int i = 0; i < 3; ++i) {
        if (!bounded(in, 32, &count))
            return false;
        if (count)
            *accept = false;
        for (int j = 0; j < count; ++j) {
            if (!read_name(in, &item, true) || item.length < 1)
                return false;
            if (i == 1) {
                // AuthorityEntry: original host, canonical host, wildcard, port.
                if (!read_name(in, &item, true) || item.length < 1 || !bounded(in, 1, &kind) ||
                    !OK(AParcel_readInt32(in, &n)) || n < -1 || n > 65535)
                    return false;
            } else {
                // PatternMatcher: pattern, type and optional compiled glob.
                if (!bounded(in, 4, &kind) || !OK(AParcel_readInt32(in, &n)) || n < -1 || n > 2048)
                    return false;
                for (int k = 0; k < n; ++k)
                    if (!OK(AParcel_readInt32(in, &kind)))
                        return false;
            }
        }
    }
    return true;
}

static bool filter(const AParcel *in, bool *tick, bool *battery, const char *package,
                   struct receiver_actions *actions, int *local) {
    int32_t count, priority, order, attribute;
    bool accept = true;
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
    if (!constraints(in, &accept) || !OK(AParcel_readInt32(in, &priority)) ||
        !bounded(in, 1, &attribute) || !bounded(in, 1, &attribute) || !bounded(in, 1, &attribute) ||
        !bounded(in, 2, &attribute) || !OK(AParcel_readInt32(in, &order)) ||
        !integer(in, 0) || !integer(in, 0))
        return false;
    if (!accept) {
        *tick = *battery = false;
        *local = 0;
        printf("APK_RECEIVER_FILTER requires_data=1\n");
    }
    return true;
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
    if (error != EX_NONE)
        printf("APK_RECEIVER_REJECTED add=%d offset=%d size=%d error=%d\n", add,
               AParcel_getDataPosition(in), AParcel_getDataSize(in), error);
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

// Android sends optional broadcasts to peer apps even on single-package
// devices. Compare against the trusted external template and consume the
// Intent only if the destination cannot be the caller. No payload escapes.
static bool absent_peer(const struct package *pkg, const AParcel *in, int32_t start) {
    const AParcel *plain = pkg->catalog.broadcast[0].plain;
    int32_t base = AParcel_getDataSize(plain), total = AParcel_getDataSize(in);
    uint8_t reference[256], bytes[768];
    if (base < 64 || base > (int32_t)sizeof(reference) || start < 0 || start > total - base)
        return false;
    // Each non-null String8 replaces a four-byte null length, adding
    // its NUL-terminated bytes rounded up to a four-byte boundary.
    int32_t length = base;
    for (int32_t field = 4; field <= 28; field += 24) {
        int32_t size;
        if (!OK(AParcel_setDataPosition(in, start + field + length - base)) ||
            !OK(AParcel_readInt32(in, &size)) || size <= 0 || size > 255)
            return false;
        length += (size + 4) & ~3;
        if (length > total - start)
            return false;
    }
    return flat_bytes(plain, 0, base, reference) && flat_bytes(in, start, length, bytes) &&
           bndroid_absent_broadcast(pkg->name, bytes, length, reference, base) &&
           OK(AParcel_setDataPosition(in, start + length));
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
    struct broadcast_route route;
    int32_t start = AParcel_getDataPosition(in);
    if (!package_broadcast_intent(pkg, in, &route, &intent)) {
        if (!absent_peer(pkg, in, start))
            return platform_status(out, EX_SECURITY);
        if (!broadcast_tail(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        printf("APK_BROADCAST_ABSENT delivered=0\n");
        binder_status_t status = platform_status(out, EX_NONE);
        return OK(status) ? AParcel_writeInt32(out, 0) : status;
    }
    if (!broadcast_tail(in)) {
        AParcel_delete(intent);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    int sent = receivers_send(s, app, &route, intent, -1);
    AParcel_delete(intent);
    if (sent < 0)
        return platform_status(out, EX_ILLEGAL_STATE);
    printf("APK_BROADCAST_SEND scoped=%d delivered=%d\n", route.scoped, sent);
    binder_status_t status = platform_status(out, EX_NONE);
    return OK(status) ? AParcel_writeInt32(out, 0) : status;
}

// Component and dynamic delivery are mutually exclusive. Pass the verified
// ActivityInfo and CompatibilityInfo directly to the real ApplicationThread.
// This foreground-only unordered dispatch needs no finishReceiver handshake.
static int deliver_manifest(AIBinder *app, const struct manifest_receiver *target, const AParcel *intent,
                            int32_t result) {
    // An alarm may outlive a later disable operation. Check again at fire time.
    if (target->component->state == 2)
        return 0;
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(app, &request);
    const AParcel *items[] = {intent, target->info, target->compatibility};
    for (size_t i = 0; OK(status) && i < sizeof(items) / sizeof(items[0]); ++i)
        status = AParcel_appendFrom(items[i], request, 0, AParcel_getDataSize(items[i]));
    // No data or extras, unordered, assume delivered, user 0, top state,
    // no shared origin UID or package.
    const int32_t args[] = {result, -1, 0, 0, 1, 0, 2, -1, -1};
    for (size_t i = 0; OK(status) && i < sizeof(args) / sizeof(args[0]); ++i)
        status = AParcel_writeInt32(request, args[i]);
    if (OK(status))
        status = AIBinder_transact(app, APPLICATION_MANIFEST_RECEIVER, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    if (OK(status))
        printf("APK_MANIFEST_RECEIVER scheduled=1\n");
    return OK(status) ? 1 : -1;
}

int receivers_send(struct receivers *s, AIBinder *app, const struct broadcast_route *route,
                   const AParcel *intent, int32_t result) {
    if (route->target)
        return deliver_manifest(app, route->target, intent, result);
    int sent = 0;
    for (int i = 0; i < MAX_RECEIVERS; ++i) {
        if (!s->slots[i].actions || !bndroid_receiver_matches(s->slots[i].actions, route->action))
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
