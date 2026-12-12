// One private clipboard per supervised application. Only flat text crosses
// this endpoint. The host and other sessions never participate.
#include "clipboard.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdlib.h>

static bool identity(const AParcel *in, const char *package) {
    struct name app, tag;
    return read_name(in, &app, false) && !strcmp(app.data, package) && read_name(in, &tag, true) &&
           integer(in, 0) && integer(in, 0) && AParcel_getDataPosition(in) == AParcel_getDataSize(in);
}

static void drop_listener(AIBinder **slot) {
    if (*slot)
        AIBinder_decStrong(*slot);
    *slot = NULL;
}

static binder_status_t listen(struct clipboard *s, const char *package, const AParcel *in, AParcel *out,
                              bool add) {
    AIBinder *target = NULL;
    if (AParcel_readStrongBinder(in, &target) != STATUS_OK || !target || !AIBinder_isRemote(target) ||
        !identity(in, package) || !AIBinder_associateClass(target, s->listener_type)) {
        drop_listener(&target);
        return platform_status(out, EX_SECURITY);
    }
    AIBinder **free_slot = NULL;
    for (size_t i = 0; i < MAX_CLIP_LISTENERS; ++i) {
        AIBinder **slot = &s->listeners[i];
        if (!*slot) {
            if (!free_slot)
                free_slot = slot;
        } else if (!AIBinder_lt(*slot, target) && !AIBinder_lt(target, *slot)) {
            if (!add)
                drop_listener(slot);
            drop_listener(&target);
            return platform_status(out, EX_NONE);
        }
    }
    if (add && free_slot)
        *free_slot = target;
    else
        drop_listener(&target);
    return platform_status(out, add && !free_slot ? EX_ILLEGAL_STATE : EX_NONE);
}

static void replace(struct clipboard *s, AParcel *value, struct clip_layout layout) {
    if (s->value)
        AParcel_delete(s->value);
    s->value = value;
    s->layout = layout;
    for (size_t i = 0; i < MAX_CLIP_LISTENERS; ++i) {
        AIBinder *target = s->listeners[i];
        if (!target)
            continue;
        AParcel *request = NULL, *reply = NULL;
        binder_status_t status = AIBinder_prepareTransaction(target, &request);
        if (status == STATUS_OK)
            status = AIBinder_transact(target, CLIP_CHANGED, &request, &reply, FLAG_ONEWAY);
        if (request)
            AParcel_delete(request);
        if (reply)
            AParcel_delete(reply);
        if (status == STATUS_DEAD_OBJECT)
            drop_listener(&s->listeners[i]);
    }
}

static binder_status_t set_clip(struct clipboard *s, const char *package, const AParcel *in, AParcel *out,
                                int64_t timestamp) {
    int32_t at = AParcel_getDataPosition(in), size = AParcel_getDataSize(in) - at;
    if (at < 0 || size <= 0 || size > 64 * 1024)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    uint8_t *data = malloc((size_t)size);
    if (!data)
        return STATUS_NO_MEMORY;
    struct clip_layout layout;
    bool valid = flat_bytes(in, at, size, data) && bndroid_app_clip(data, (size_t)size, &layout);
    free(data);
    if (!valid)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (AParcel_setDataPosition(in, at + layout.clip) != STATUS_OK || !identity(in, package))
        return platform_status(out, EX_SECURITY);

    // ClipData begins with an unwrapped ClipDescription. A typed prefix
    // thus serves both getters. Stamp it locally and skip classification.
    AParcel *value = AParcel_create();
    int32_t stamp = layout.description - 20;
    if (!value || timestamp < 0 || AParcel_appendFrom(in, value, at, stamp) != STATUS_OK ||
        AParcel_writeInt64(value, timestamp) != STATUS_OK || AParcel_writeInt32(value, 0) != STATUS_OK ||
        AParcel_writeInt32(value, 2) != STATUS_OK ||
        AParcel_appendFrom(in, value, at + stamp + 16, layout.clip - stamp - 16) != STATUS_OK) {
        if (value)
            AParcel_delete(value);
        return STATUS_NO_MEMORY;
    }
    replace(s, value, layout);
    return platform_status(out, EX_NONE);
}

binder_status_t clipboard_query(struct clipboard *s, const char *package, transaction_code_t code,
                                const AParcel *in, AParcel *out, int64_t timestamp) {
    switch (code) {
    case CLIP_ADD:
    case CLIP_REMOVE:
        return listen(s, package, in, out, code == CLIP_ADD);
    case CLIP_SET:
        return set_clip(s, package, in, out, timestamp);
    case CLIP_CLEAR:
    case CLIP_HAS:
    case CLIP_TEXT:
    case CLIP_GET:
    case CLIP_DESCRIPTION:
        break;
    default:
        // Source attribution and notification policy are privileged.
        return platform_status(out, EX_SECURITY);
    }
    if (!identity(in, package))
        return platform_status(out, EX_SECURITY);
    binder_status_t status = platform_status(out, EX_NONE);
    if (status != STATUS_OK)
        return status;
    if (code == CLIP_CLEAR) {
        if (s->value)
            replace(s, NULL, (struct clip_layout){0});
        return STATUS_OK;
    }
    if (!s->value || code == CLIP_HAS || code == CLIP_TEXT)
        return AParcel_writeInt32(out, s->value && (code != CLIP_TEXT || s->layout.has_text));
    return AParcel_appendFrom(s->value, out, 0,
                              code == CLIP_DESCRIPTION ? s->layout.description : s->layout.clip);
}

void clipboard_close(struct clipboard *s) {
    for (size_t i = 0; i < MAX_CLIP_LISTENERS; ++i)
        drop_listener(&s->listeners[i]);
    if (s->value)
        AParcel_delete(s->value);
    if (s->service)
        AIBinder_decStrong(s->service);
    *s = (struct clipboard){0};
}
