// Read-only Android service views of a supervised session launched with -nic none.
#include "offline.h"
#include "activitythread-contract.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define OK(expr) ((expr) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define TRY(expr)                                                                                          \
    do {                                                                                                   \
        binder_status_t result = (expr);                                                                   \
        if (result != STATUS_OK)                                                                           \
            return result;                                                                                 \
    } while (0)

struct name {
    char data[512];
    int32_t length;
};

static bool allocate_name(void *opaque, int32_t length, char **buffer) {
    struct name *s = opaque;
    if (length < -1 || length == 0 || length > (int32_t)sizeof(s->data))
        return false;
    s->length = length;
    // libbinder_ndk passes a null out-buffer pointer for a null string.
    if (length == -1)
        return true;
    if (!buffer)
        return false;
    *buffer = s->data;
    return true;
}

static bool read_name(const AParcel *in, struct name *s, bool optional) {
    if (!OK(AParcel_readString(in, s, allocate_name)))
        return false;
    if (s->length == -1)
        return optional;
    return s->length >= (optional ? 1 : 2) && !s->data[s->length - 1] &&
           !memchr(s->data, 0, (size_t)s->length - 1);
}

static bool integer(const AParcel *in, int32_t expected) {
    int32_t value;
    return OK(AParcel_readInt32(in, &value)) && value == expected;
}

static binder_status_t answer(AParcel *out, int32_t value) {
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(out, value);
}

static binder_status_t app_ops(const char *package, transaction_code_t code, const AParcel *in,
                               AParcel *out) {
    enum { ALLOWED = 0, IGNORED = 1, ERRORED = 2 };
    int32_t uid, operation = -1, device = 0, usage;
    struct name name, tag = {.length = -1}, message;
    if (code == OPS_COLLECT) {
        TRY(AParcel_readInt32(in, &operation));
        if (!END(in))
            return STATUS_BAD_VALUE;
        return answer(out, 0);
    }
    bool note = code == OPS_NOTE || code == OPS_NOTE_DEVICE;
    bool for_device = code == OPS_DEVICE || code == OPS_RAW_DEVICE || code == OPS_NOTE_DEVICE;
    if (code != OPS_PACKAGE && code != OPS_CHECK && code != OPS_RAW && code != OPS_AUDIO && !note &&
        !for_device)
        return STATUS_UNKNOWN_TRANSACTION;
    if (code != OPS_PACKAGE) {
        TRY(AParcel_readInt32(in, &operation));
        if (operation < 0)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    if (code == OPS_AUDIO)
        TRY(AParcel_readInt32(in, &usage));
    TRY(AParcel_readInt32(in, &uid));
    if (!read_name(in, &name, false) ||
        ((for_device || code == OPS_RAW || note) && !read_name(in, &tag, true)) ||
        (for_device && !OK(AParcel_readInt32(in, &device))))
        return STATUS_BAD_VALUE;
    bool collect, collect_message;
    if (note && (!OK(AParcel_readBool(in, &collect)) || !read_name(in, &message, true) ||
                 !OK(AParcel_readBool(in, &collect_message))))
        return STATUS_BAD_VALUE;
    if (!END(in))
        return STATUS_BAD_VALUE;

    bool self = uid == (int32_t)AIBinder_getCallingUid() && !strcmp(name.data, package);
    if (code == OPS_PACKAGE)
        return answer(out, self ? ALLOWED : ERRORED);
    // Identity is independent of operation authority. No app-op controlled
    // resource is enabled in this profile. Nothing starts or records access.
    int32_t mode = self && device == 0 ? IGNORED : ERRORED;
    if (!note)
        return answer(out, mode);
    // Android 16 SyncNotedAppOp stores tag/package presence in byte bits 2/3.
    TRY(answer(out, 1));
    TRY(AParcel_writeByte(out, tag.length > 0 ? 12 : 8));
    TRY(AParcel_writeInt32(out, mode));
    TRY(AParcel_writeInt32(out, operation));
    if (tag.length > 0)
        TRY(AParcel_writeString(out, tag.data, tag.length - 1));
    return AParcel_writeString(out, name.data, name.length - 1);
}

static binder_status_t legacy_access(transaction_code_t code, const AParcel *in, AParcel *out) {
    if (code != LEGACY_PHONE && code != LEGACY_IDENTIFIER)
        return STATUS_UNKNOWN_TRANSACTION;
    struct name field;
    int32_t pid, uid;
    if (!read_name(in, &field, true) || !read_name(in, &field, true) || !read_name(in, &field, true) ||
        !OK(AParcel_readInt32(in, &pid)) || !OK(AParcel_readInt32(in, &uid)) || !END(in))
        return STATUS_BAD_VALUE;
    return answer(out, -1);
}

static binder_status_t statistics(transaction_code_t code, const AParcel *in, AParcel *out) {
    int32_t uid;
    struct name iface;
    switch (code) {
    case STATS_CONFIG:
    case STATS_TOTAL:
    case STATS_MOBILE:
        break;
    case STATS_UID:
        TRY(AParcel_readInt32(in, &uid));
        if (uid != (int32_t)AIBinder_getCallingUid())
            return platform_status(out, EX_SECURITY);
        break;
    case STATS_IFACE:
        if (!read_name(in, &iface, false))
            return STATUS_BAD_VALUE;
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return STATUS_BAD_VALUE;
    // No radio interfaces. A null StatsResult means an unknown interface.
    if (code == STATS_MOBILE || code == STATS_IFACE)
        return answer(out, 0);
    TRY(answer(out, 1));
    // Each stable AIDL parcelable starts with its size including the size field.
    if (code == STATS_CONFIG) {
        TRY(AParcel_writeInt32(out, 16));
        TRY(AParcel_writeBool(out, false));
        TRY(AParcel_writeInt32(out, 0));
        return AParcel_writeInt32(out, 0);
    }
    TRY(AParcel_writeInt32(out, 36));
    for (int i = 0; i < 4; ++i)
        TRY(AParcel_writeInt64(out, 0));
    return STATUS_OK;
}

static void clear_tracker(struct network_tracker *t) {
    if (t->callback)
        AIBinder_decStrong(t->callback);
    if (t->owner)
        AIBinder_decStrong(t->owner);
    if (t->request)
        AParcel_delete(t->request);
    *t = (struct network_tracker){0};
}

static binder_status_t track_default(struct offline_services *s, const struct package *pkg,
                                     const AParcel *in, AParcel *out) {
    struct network_tracker t = {0};
    struct name name, tag;
    int32_t uid, flags, methods;
    // Only a passive TRACK_DEFAULT listener for the calling UID. A never-online
    // session produces no onAvailable/onLost transition. No active requests.
    if (!OK(AParcel_readInt32(in, &uid)) || (uid != -1 && uid != (int32_t)AIBinder_getCallingUid()) ||
        !integer(in, 0) || !integer(in, pkg->catalog.track_default) || !integer(in, 1) ||
        !OK(AParcel_readStrongBinder(in, &t.callback)) || !t.callback || !AIBinder_isRemote(t.callback) ||
        !integer(in, 0) || !OK(AParcel_readStrongBinder(in, &t.owner)) || !t.owner ||
        !AIBinder_isRemote(t.owner) || !integer(in, -1) || !OK(AParcel_readInt32(in, &flags)) ||
        (flags & ~1) || !read_name(in, &name, false) || strcmp(name.data, pkg->name) ||
        !read_name(in, &tag, true) || !OK(AParcel_readInt32(in, &methods)) || !END(in)) {
        clear_tracker(&t);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    struct network_tracker *slot = NULL;
    for (int i = 0; i < MAX_DEFAULT_TRACKERS; ++i) {
        if (!s->trackers[i].id) {
            slot = &s->trackers[i];
            break;
        }
    }
    if (!slot || s->last_id == INT32_MAX) {
        clear_tracker(&t);
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    t.request = AParcel_create();
    t.id = ++s->last_id;
    AParcel *body = pkg->catalog.network_request;
    int32_t size = AParcel_getDataSize(body), at = pkg->catalog.request_id_at;
    if (!t.request || !OK(AParcel_appendFrom(body, t.request, 0, at)) ||
        !OK(AParcel_writeInt32(t.request, t.id)) ||
        !OK(AParcel_appendFrom(body, t.request, at + 4, size - at - 4)) ||
        !OK(platform_status(out, EX_NONE)) || !OK(AParcel_appendFrom(t.request, out, 0, size))) {
        clear_tracker(&t);
        return STATUS_NO_MEMORY;
    }
    *slot = t;
    printf("APK_NETWORK_TRACK id=%d uid=%u\n", t.id, AIBinder_getCallingUid());
    return STATUS_OK;
}

static binder_status_t release_default(struct offline_services *s, const AParcel *in, AParcel *out) {
    int32_t at = AParcel_getDataPosition(in), size = AParcel_getDataSize(in) - at;
    if (at < 0 || size < 4 || size > 4096)
        return STATUS_BAD_VALUE;
    // Compare the complete flat NetworkRequest, including its unique ID. Do
    // not let an old unregister release a registration reusing the same slot.
    uint8_t *raw = malloc((size_t)size * 2);
    if (!raw)
        return STATUS_NO_MEMORY;
    struct network_tracker *found = NULL;
    AParcel *slice = AParcel_create();
    if (slice && OK(AParcel_appendFrom(in, slice, at, size)) && OK(AParcel_marshal(slice, raw, 0, size))) {
        for (int i = 0; i < MAX_DEFAULT_TRACKERS; ++i) {
            struct network_tracker *t = &s->trackers[i];
            if (t->request && AParcel_getDataSize(t->request) == size &&
                OK(AParcel_marshal(t->request, raw + size, 0, size)) && !memcmp(raw, raw + size, size)) {
                found = t;
                break;
            }
        }
    }
    free(raw);
    if (slice)
        AParcel_delete(slice);
    if (!found)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    printf("APK_NETWORK_RELEASE id=%d uid=%u\n", found->id, AIBinder_getCallingUid());
    clear_tracker(found);
    return platform_status(out, EX_NONE);
}

static binder_status_t connectivity(struct offline_services *s, const struct package *pkg,
                                    transaction_code_t code, const AParcel *in, AParcel *out) {
    int32_t result = 0, present, value;
    struct name name, tag;
    if (code == NET_FEATURES) {
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        // No declared-method callback filtering or optional network features.
        return AParcel_writeInt64(out, 0);
    }
    if (!pkg->catalog.network_state && code != NET_PROXY && code != NET_GLOBAL_PROXY)
        return platform_status(out, EX_SECURITY);
    switch (code) {
    case NET_REQUEST:
        return track_default(s, pkg, in, out);
    case NET_RELEASE:
        return release_default(s, in, out);
    case NET_ACTIVE:
    case NET_INFO:
    case NET_ALL:
    case NET_ALL_INFO:
    case NET_GLOBAL_PROXY:
        break; // null typed result or empty array
    case NET_RESTRICTION:
    case NET_METERED:
        result = 1; // Data Saver disabled. No unmetered link is available.
        break;
    case NET_TYPE:
    case NET_TYPE_INFO:
    case NET_SUPPORTED:
        TRY(AParcel_readInt32(in, &value));
        break;
    case NET_CAPABILITIES:
    case NET_LINK:
    case NET_PROXY:
        TRY(AParcel_readInt32(in, &present));
        if (present == 1)
            TRY(AParcel_readInt32(in, &value));
        else if (present != 0)
            return STATUS_BAD_VALUE;
        if (code == NET_CAPABILITIES &&
            (!read_name(in, &name, false) || strcmp(name.data, pkg->name) || !read_name(in, &tag, true)))
            return STATUS_BAD_VALUE;
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return STATUS_BAD_VALUE;
    return answer(out, result);
}

binder_status_t offline_query(struct offline_services *s, const struct package *pkg, AIBinder *binder,
                              transaction_code_t code, const AParcel *in, AParcel *out) {
    binder_status_t result;
    const char *name;
    if (binder == s->ops) {
        name = "APP_OPS";
        result = app_ops(pkg->name, code, in, out);
    } else if (binder == s->legacy) {
        name = "LEGACY_PERMISSION";
        result = legacy_access(code, in, out);
    } else if (binder == s->stats) {
        name = "NETSTATS";
        result = statistics(code, in, out);
    } else if (binder == s->connectivity) {
        name = "CONNECTIVITY";
        result = connectivity(s, pkg, code, in, out);
    } else
        return STATUS_UNKNOWN_TRANSACTION;
    if (result == STATUS_UNKNOWN_TRANSACTION)
        fprintf(stderr, "APK_%s_UNSUPPORTED code=%u\n", name, code);
    return result;
}

void offline_close(struct offline_services *s) {
    for (int i = 0; i < MAX_DEFAULT_TRACKERS; ++i)
        clear_tracker(&s->trackers[i]);
    if (s->connectivity)
        AIBinder_decStrong(s->connectivity);
    if (s->stats)
        AIBinder_decStrong(s->stats);
    if (s->ops)
        AIBinder_decStrong(s->ops);
    if (s->legacy)
        AIBinder_decStrong(s->legacy);
    *s = (struct offline_services){0};
}
