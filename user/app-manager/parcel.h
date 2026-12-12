#ifndef BNDROID_APP_PARCEL_H
#define BNDROID_APP_PARCEL_H
#include "protocol.h"
#include <string.h>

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

static inline bool read_name(const AParcel *in, struct name *s, bool optional) {
    if (AParcel_readString(in, s, allocate_name) != STATUS_OK)
        return false;
    if (s->length == -1)
        return optional;
    return s->length >= (optional ? 1 : 2) && !s->data[s->length - 1] &&
           !memchr(s->data, 0, (size_t)s->length - 1);
}

static inline bool integer(const AParcel *in, int32_t expected) {
    int32_t value;
    return AParcel_readInt32(in, &value) == STATUS_OK && value == expected;
}

// Copy a flat subrange, refusing Binder objects or file descriptors. In
// particular, never reinterpret the bytes of a Binder as a Bundle value.
static inline bool flat_bytes(const AParcel *in, int32_t at, int32_t len, uint8_t *bytes) {
    if (at < 0 || len <= 0 || at > AParcel_getDataSize(in) - len)
        return false;
    AParcel *slice = AParcel_create();
    bool ok = slice && AParcel_appendFrom(in, slice, at, len) == STATUS_OK &&
              AParcel_marshal(slice, bytes, 0, len) == STATUS_OK;
    if (slice)
        AParcel_delete(slice);
    return ok;
}

#endif
