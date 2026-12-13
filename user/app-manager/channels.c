// Session-local NotificationChannel metadata for the one admitted package.
// No POST_NOTIFICATIONS grant or delivery to a launcher or the host.
#include "channels.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>
#include <stdlib.h>

#define MAX_CHANNEL_BYTES (48 * 1024)
#define CLASS "android.app.NotificationChannel"
#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define TRY(x)                                                                                             \
    do {                                                                                                   \
        binder_status_t result_ = (x);                                                                     \
        if (!OK(result_))                                                                                  \
            return result_;                                                                                \
    } while (0)

struct channel {
    struct name id;
    AParcel *body;
};

struct record {
    uint32_t offset, size, bypass;
};

int32_t bndroid_channels(const uint8_t *bytes, size_t size, struct record *records, size_t capacity);

static int find(const struct channel_list *s, const char *id) {
    for (int i = 0; i < s->count; ++i)
        if (!strcmp(id, s->entries[i]->id.data))
            return i;
    return -1;
}

static void drop(struct channel *item) {
    if (item->body)
        AParcel_delete(item->body);
    free(item);
}

void channels_close(struct channel_list *s) {
    while (s->count)
        drop(s->entries[--s->count]);
}

static binder_status_t create_channels(struct channel_list *s, const AParcel *in, AParcel *out) {
    int32_t at = AParcel_getDataPosition(in), len = AParcel_getDataSize(in) - at;
    if (len < 8 || len > MAX_CHANNEL_BYTES)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    uint8_t *bytes = malloc(len);
    if (!bytes)
        return STATUS_NO_MEMORY;
    int32_t error = EX_ILLEGAL_ARGUMENT;
    struct record records[MAX_CHANNELS] = {0};
    struct channel_list fresh = {0};
    if (!flat_bytes(in, at, len, bytes))
        goto done;
    int32_t count = bndroid_channels(bytes, len, records, MAX_CHANNELS);
    if (count < 0)
        goto done;
    // Validate and allocate the entire batch before changing any slot.
    int total = 0, slots = s->count;
    for (int i = 0; i < s->count; ++i)
        total += AParcel_getDataSize(s->entries[i]->body);
    for (int i = 0; i < count; ++i) {
        struct record r = records[i];
        if (r.size < 4 || r.size > (uint32_t)len || r.offset > (uint32_t)len - r.size ||
            r.bypass > r.size - 4)
            goto done;
        memset(bytes + r.offset + r.bypass, 0, 4); // no DND bypass
        struct channel *item = calloc(1, sizeof(*item));
        if (!item) {
            error = EX_ILLEGAL_STATE;
            goto done;
        }
        fresh.entries[fresh.count++] = item;
        item->body = AParcel_create();
        if (!item->body || !OK(AParcel_unmarshal(item->body, bytes + r.offset, r.size)) ||
            !OK(AParcel_setDataPosition(item->body, 0)) || !integer(item->body, 1) ||
            !read_name(item->body, &item->id, false) || find(&fresh, item->id.data) != i)
            goto done;
        int index = find(s, item->id.data);
        if (index < 0)
            ++slots;
        else
            total -= AParcel_getDataSize(s->entries[index]->body);
        total += (int)r.size;
    }
    if (slots > MAX_CHANNELS || total > MAX_CHANNEL_BYTES) {
        error = EX_ILLEGAL_STATE;
        goto done;
    }
    for (int i = 0; i < count; ++i) {
        struct channel *item = fresh.entries[i];
        int index = find(s, item->id.data);
        if (index < 0)
            index = s->count++;
        else
            drop(s->entries[index]);
        s->entries[index] = item;
    }
    fresh.count = 0;
    error = EX_NONE;
    printf("APK_CHANNELS_SAVED count=%d total=%d\n", count, s->count);
done:
    if (error != EX_NONE)
        fprintf(stderr, "APK_CHANNELS_REJECTED bytes=%d\n", len);
    channels_close(&fresh);
    free(bytes);
    return platform_status(out, error);
}

static binder_status_t list(const struct channel_list *s, AParcel *out) {
    TRY(platform_status(out, EX_NONE));
    TRY(AParcel_writeInt32(out, 1));
    TRY(AParcel_writeInt32(out, s ? s->count : 0));
    if (!s || !s->count)
        return STATUS_OK;
    TRY(AParcel_writeString(out, CLASS, sizeof(CLASS) - 1));
    for (int i = 0; i < s->count; ++i) {
        AParcel *body = s->entries[i]->body;
        TRY(AParcel_writeInt32(out, 1));
        TRY(AParcel_appendFrom(body, out, 0, AParcel_getDataSize(body)));
    }
    return STATUS_OK;
}

binder_status_t channels_query(struct channel_list *s, const char *package, transaction_code_t code,
                               const AParcel *in, AParcel *out) {
    struct name name;
    if (!read_name(in, &name, false) || strcmp(name.data, package))
        return platform_status(out, EX_SECURITY);
    if (code == NOTIFY_CREATE)
        return create_channels(s, in, out);
    if (code == NOTIFY_GROUPS || code == NOTIFY_GROUPS_EMPTY)
        return END(in) ? list(NULL, out) : STATUS_BAD_VALUE;
    if (code == NOTIFY_CHANNEL && !integer(in, 0))
        return platform_status(out, EX_SECURITY);
    if (code != NOTIFY_DELETE && (!read_name(in, &name, false) || strcmp(name.data, package)))
        return platform_status(out, EX_SECURITY);
    if (code == NOTIFY_CHANNELS) {
        if (!integer(in, 0) || !END(in))
            return platform_status(out, EX_SECURITY);
        return list(s, out);
    }
    if (code == NOTIFY_POST) {
        int32_t id;
        if (!read_name(in, &name, true) || !OK(AParcel_readInt32(in, &id)) || !integer(in, 1) ||
            AParcel_getDataSize(in) - AParcel_getDataPosition(in) < 8 ||
            !OK(AParcel_setDataPosition(in, AParcel_getDataSize(in) - 4)) || !integer(in, 0))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        // Like a package with notifications disabled, discard the content.
        printf("APK_NOTIFICATION_BLOCKED id=%d\n", id);
        return platform_status(out, EX_NONE);
    }
    if (!read_name(in, &name, false) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    int index = find(s, name.data);
    if (code == NOTIFY_DELETE) {
        if (index >= 0) {
            drop(s->entries[index]);
            --s->count;
            memmove(&s->entries[index], &s->entries[index + 1],
                    (size_t)(s->count - index) * sizeof(s->entries[0]));
            s->entries[s->count] = NULL;
            printf("APK_CHANNELS_REMOVED total=%d\n", s->count);
        }
        return platform_status(out, EX_NONE);
    }
    if (code != NOTIFY_CHANNEL)
        return STATUS_UNKNOWN_TRANSACTION;
    TRY(platform_status(out, EX_NONE));
    TRY(AParcel_writeInt32(out, index >= 0));
    if (index < 0)
        return STATUS_OK;
    AParcel *body = s->entries[index]->body;
    return AParcel_appendFrom(body, out, 0, AParcel_getDataSize(body));
}
