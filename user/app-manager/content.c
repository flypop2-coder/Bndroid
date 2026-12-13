// Process-local ContentResolver observation. Provider handles never leave
// ActivityThread. Deliver only validated Uri bytes through one-way callbacks.
#include "content.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdlib.h>
#include <stdio.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define MAX_OBSERVERS 32
#define MAX_CHANGES 16
#define SKIP_DESCENDANTS 2

struct change {
    struct content_key key;
    int32_t at, length;
};

static bool same(AIBinder *a, AIBinder *b) { return a && b && !AIBinder_lt(a, b) && !AIBinder_lt(b, a); }

static void drop(struct listener *slot) {
    if (slot->target)
        AIBinder_decStrong(slot->target);
    *slot = (struct listener){0};
}

static bool uri(const AParcel *in, struct change *item) {
    int32_t kind, length;
    item->at = AParcel_getDataPosition(in);
    if (!integer(in, 1) || !OK(AParcel_readInt32(in, &kind)) || (kind != 1 && kind != 3) ||
        !OK(AParcel_readInt32(in, &length)) || length < 1 || length > 1024)
        return false;
    item->length = 12 + ((length + 4) & ~3);
    uint8_t raw[1040];
    return flat_bytes(in, item->at, item->length, raw) &&
           bndroid_content_key(raw, (size_t)item->length, &item->key) &&
           OK(AParcel_setDataPosition(in, item->at + item->length));
}

static bool contacts(const struct package *pkg, const char *authority, int grant) {
    return (pkg->catalog.contact_grants & grant) && !strcmp(authority, "com.android.contacts");
}

static binder_status_t observe(struct content *s, const struct package *pkg, bool add, const AParcel *in,
                               AParcel *out) {
    struct change item;
    int32_t descendants = 0;
    if (add && (!uri(in, &item) || !OK(AParcel_readInt32(in, &descendants)) ||
                (descendants != 0 && descendants != 1)))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    AIBinder *target = NULL;
    if (!OK(AParcel_readStrongBinder(in, &target)) || !target || !AIBinder_isRemote(target) ||
        (add &&
         (!integer(in, 0) || !integer(in, pkg->target) ||
          (strcmp(item.key.authority, "settings") && !contacts(pkg, item.key.authority, CONTACTS_READ) &&
           !package_has_authority(pkg, item.key.authority)))) ||
        !END(in) || !AIBinder_associateClass(target, s->observer_type)) {
        if (target)
            AIBinder_decStrong(target);
        return platform_status(out, EX_SECURITY);
    }
    if (add && !s->slots)
        s->slots = calloc(MAX_OBSERVERS, sizeof(*s->slots));
    struct listener *free_slot = NULL;
    int removed = 0;
    for (int i = 0; s->slots && i < MAX_OBSERVERS; ++i) {
        struct listener *slot = &s->slots[i];
        if (!slot->target) {
            if (!free_slot)
                free_slot = slot;
        } else if (!add && same(slot->target, target)) {
            drop(slot);
            ++removed;
        }
    }
    if (add && free_slot) {
        *free_slot = (struct listener){.target = target, .key = item.key, .descendants = descendants != 0};
        printf("APK_CONTENT_REGISTER descendants=%d\n", descendants);
    } else {
        AIBinder_decStrong(target);
        if (!add)
            printf("APK_CONTENT_UNREGISTER removed=%d\n", removed);
    }
    return platform_status(out, add && !free_slot ? EX_ILLEGAL_STATE : EX_NONE);
}

static binder_status_t deliver(AIBinder *observer, bool self, const AParcel *in, const struct change *items,
                               const int *indices, int count, int32_t flags) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(observer, &request);
    if (OK(status))
        status = AParcel_writeBool(request, self);
    if (OK(status))
        status = AParcel_writeInt32(request, count);
    for (int i = 0; i < count && OK(status); ++i) {
        const struct change *item = &items[indices[i]];
        status = AParcel_appendFrom(in, request, item->at, item->length);
    }
    if (OK(status))
        status = AParcel_writeInt32(request, flags);
    if (OK(status))
        status = AParcel_writeInt32(request, 0);
    if (OK(status))
        status = AIBinder_transact(observer, OBSERVER_CHANGE, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return status;
}

static binder_status_t notify(struct content *s, const struct package *pkg, const AParcel *in,
                              AParcel *out) {
    int32_t count, self, flags;
    struct name name;
    if (!OK(AParcel_readInt32(in, &count)) || count < 1 || count > MAX_CHANGES)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    struct change *items = calloc((size_t)count, sizeof(*items));
    if (!items)
        return STATUS_NO_MEMORY;
    AIBinder *origin = NULL;
    int32_t error = EX_ILLEGAL_ARGUMENT;
    int delivered = 0;
    // Validate the whole batch before sending the first callback. In
    // particular an app may never originate a settings change.
    for (int i = 0; i < count; ++i) {
        if (!uri(in, &items[i]))
            goto done;
        if (!package_has_authority(pkg, items[i].key.authority) &&
            !contacts(pkg, items[i].key.authority, CONTACTS_WRITE)) {
            error = EX_SECURITY;
            goto done;
        }
    }
    if (!OK(AParcel_readStrongBinder(in, &origin)) || (origin && !AIBinder_isRemote(origin)) ||
        !OK(AParcel_readInt32(in, &self)) || (self != 0 && self != 1) || (self && !origin) ||
        !OK(AParcel_readInt32(in, &flags)) || (flags & ~0x801f) || !integer(in, 0) ||
        !integer(in, pkg->target) || !read_name(in, &name, false) || strcmp(name.data, pkg->name) ||
        !END(in))
        goto done;
    error = EX_NONE;
    for (int i = 0; s->slots && i < MAX_OBSERVERS; ++i) {
        struct listener *slot = &s->slots[i];
        bool own = same(slot->target, origin);
        if (!slot->target || (own && !self))
            continue;
        int indices[MAX_CHANGES], matches = 0;
        for (int j = 0; j < count; ++j) {
            if (bndroid_content_matches(&slot->key, &items[j].key, slot->descendants,
                                        (flags & SKIP_DESCENDANTS) != 0))
                indices[matches++] = j;
        }
        if (!matches)
            continue;
        binder_status_t status = deliver(slot->target, own, in, items, indices, matches, flags);
        if (OK(status))
            ++delivered;
        else if (status == STATUS_DEAD_OBJECT)
            drop(slot);
        else
            error = EX_ILLEGAL_STATE;
    }
    printf("APK_CONTENT_NOTIFY uris=%d delivered=%d\n", count, delivered);
done:
    if (origin)
        AIBinder_decStrong(origin);
    free(items);
    return platform_status(out, error);
}

binder_status_t content_query(struct content *s, const struct package *pkg, transaction_code_t code,
                              const AParcel *in, AParcel *out) {
    switch (code) {
    case CONTENT_MASTER_SYNC:
    case CONTENT_MASTER_USER:
    case CONTENT_ADAPTERS:
    case CONTENT_ADAPTERS_USER:
    case CONTENT_CURRENT_SYNCS:
    case CONTENT_SYNCS_USER: {
        bool user =
            code == CONTENT_MASTER_USER || code == CONTENT_ADAPTERS_USER || code == CONTENT_SYNCS_USER;
        bool master = code == CONTENT_MASTER_SYNC || code == CONTENT_MASTER_USER;
        bool current = code == CONTENT_CURRENT_SYNCS || code == CONTENT_SYNCS_USER;
        if ((user && !integer(in, 0)) || !END(in) || (master && !pkg->catalog.sync_settings) ||
            (current && !pkg->catalog.sync_stats))
            return platform_status(out, EX_SECURITY);
        if (master)
            printf("APK_SYNC_MASTER enabled=0\n");
        binder_status_t status = platform_status(out, EX_NONE);
        return OK(status) ? AParcel_writeInt32(out, 0) : status;
    }
    case CONTENT_SYNC_ADD:
    case CONTENT_SYNC_REMOVE: {
        // The guest has no mutable sync state, hence no callbacks to retain.
        AIBinder *observer = NULL;
        int32_t mask;
        bool valid = (code == CONTENT_SYNC_REMOVE || OK(AParcel_readInt32(in, &mask))) &&
                     OK(AParcel_readStrongBinder(in, &observer)) && observer &&
                     AIBinder_isRemote(observer) && END(in);
        if (observer)
            AIBinder_decStrong(observer);
        if (!pkg->catalog.sync_stats)
            return platform_status(out, EX_SECURITY);
        return platform_status(out, valid ? EX_NONE : EX_ILLEGAL_ARGUMENT);
    }
    case CONTENT_REGISTER:
    case CONTENT_UNREGISTER:
        return observe(s, pkg, code == CONTENT_REGISTER, in, out);
    case CONTENT_CHANGED:
        return notify(s, pkg, in, out);
    default:
        fprintf(stderr, "APK_CONTENT_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

void content_close(struct content *s) {
    for (int i = 0; s->slots && i < MAX_OBSERVERS; ++i)
        drop(&s->slots[i]);
    free(s->slots);
    if (s->service)
        AIBinder_decStrong(s->service);
    *s = (struct content){0};
}
