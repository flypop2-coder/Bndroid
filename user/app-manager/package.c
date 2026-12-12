#include "package.h"
#include "activitythread-contract.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define OK(expr) ((expr) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define TRY(expr) do { binder_status_t status_ = (expr); if (status_ != STATUS_OK) return status_; } while (0)

struct string { char text[512]; int32_t length; };
static bool allocate_string(void *opaque, int32_t length, char **buffer) {
    struct string *value = opaque;
    if (length < 1 || length > (int32_t)sizeof(value->text)) return false;
    *buffer = value->text;
    value->length = length;
    return true;
}

static bool read_string(const AParcel *in, struct string *value) {
    return OK(AParcel_readString(in, value, allocate_string))
        && value->length > 1 && value->text[value->length - 1] == 0
        && !memchr(value->text, 0, value->length - 1);
}

static bool matches(const AParcel *in, const char *expected) {
    struct string value;
    return read_string(in, &value) && strcmp(value.text, expected) == 0;
}

static binder_status_t append(const AParcel *src, AParcel *dest) {
    return AParcel_appendFrom(src, dest, 0, AParcel_getDataSize(src));
}

bool package_load_splits(struct package *pkg) {
    // Encoded from the same image's permissions/platform.xml. It contains
    // compatibility metadata only and confers no permission on a caller.
    FILE *file = fopen("/system/etc/bndroid-splits.bin", "rb");
    if (!file) return false;
    uint8_t *data = malloc(65536);
    size_t size = data ? fread(data, 1, 65536, file) : 0;
    bool valid = size >= 4 && size < 65536 && !(size & 3) && !ferror(file);
    fclose(file);
    if (valid) {
        pkg->splits = AParcel_create();
        valid = pkg->splits && OK(AParcel_unmarshal(pkg->splits, data, size));
    }
    free(data);
    return valid;
}

void package_close(struct package *pkg) {
    if (pkg->splits) AParcel_delete(pkg->splits);
    if (pkg->application) AParcel_delete(pkg->application);
    if (pkg->activity) AParcel_delete(pkg->activity);
    if (pkg->info) AParcel_delete(pkg->info);
    if (pkg->bind) AParcel_delete(pkg->bind);
    *pkg = (struct package){0};
}

static bool take_item(const AParcel *in, AParcel **item) {
    int32_t length;
    if (!OK(AParcel_readInt32(in, &length)) || length < 4 || length > 262144 || (length & 3))
        return false;
    int32_t at = AParcel_getDataPosition(in);
    if (at < 0 || length > AParcel_getDataSize(in) - at) return false;
    *item = AParcel_create();
    // appendFrom duplicates descriptor ownership before the caller exits.
    return *item && OK(AParcel_appendFrom(in, *item, at, length))
        && OK(AParcel_setDataPosition(in, at + length));
}

binder_status_t package_publish(struct package *pkg, uint32_t pid, const AParcel *in, AParcel *out) {
    uint64_t state[5];
    if (pkg->bind || bndroid_app_snapshot(state) != 0 || state[0] != 1)
        return platform_status(out, EX_ILLEGAL_STATE);
    int32_t protocol, uid, target;
    int64_t version;
    if (!OK(AParcel_readInt32(in, &protocol)) || protocol != 1 || !matches(in, pkg->name)
            || !matches(in, pkg->launcher) || !matches(in, pkg->digest)
            || !OK(AParcel_readInt32(in, &uid)) || uid != (int32_t)state[2]
            || !OK(AParcel_readInt32(in, &target)) || target != pkg->target
            || !OK(AParcel_readInt64(in, &version)) || version != pkg->version)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    struct package next = {0};
    if (!take_item(in, &next.application) || !take_item(in, &next.info)
            || !take_item(in, &next.activity) || !take_item(in, &next.bind) || !END(in)) {
        package_close(&next);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    pkg->application = next.application;
    pkg->info = next.info;
    pkg->activity = next.activity;
    pkg->bind = next.bind;
    printf("APK_REGISTERED pid=%u package=%s launcher=%s target=%d version=%" PRId64
           " uid=%d sha256=%s\n", pid, pkg->name, pkg->launcher, target, version, uid, pkg->digest);
    return platform_status(out, EX_NONE);
}

binder_status_t package_bind(struct package *pkg, AIBinder *thread, int64_t elapsed, int64_t uptime) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t result = AIBinder_prepareTransaction(thread, &request);
    if (OK(result)) result = append(pkg->bind, request);
    if (OK(result)) result = AParcel_writeInt64(request, elapsed);
    if (OK(result)) result = AParcel_writeInt64(request, uptime);
    if (OK(result)) result = AIBinder_transact(thread, APPLICATION_BIND, &request, &reply, FLAG_ONEWAY);
    if (request) AParcel_delete(request);
    if (reply) AParcel_delete(reply);
    if (OK(result)) {
        AParcel_delete(pkg->bind);
        pkg->bind = NULL;
    }
    return result;
}

binder_status_t package_permissions(struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out) {
    if (code != PERMISSION_SPLITS) return STATUS_UNKNOWN_TRANSACTION;
    if (!END(in)) return platform_status(out, EX_ILLEGAL_ARGUMENT);
    TRY(platform_status(out, EX_NONE));
    return append(pkg->splits, out);
}

// Only the current installed package for user 0 is visible to this profile.
// No permission, installation or component mutations are exposed over Binder.
binder_status_t package_query(struct package *pkg, transaction_code_t code, const AParcel *in,
                              AParcel *out, int32_t uid) {
    struct string name, component;
    int32_t value;
    int64_t flags;
    switch (code) {
        case PM_PACKAGES_FOR_UID:
            TRY(AParcel_readInt32(in, &value));
            if (!END(in)) return STATUS_BAD_VALUE;
            TRY(platform_status(out, EX_NONE));
            if (value != uid) return AParcel_writeInt32(out, -1);
            TRY(AParcel_writeInt32(out, 1));
            return AParcel_writeString(out, pkg->name, (int32_t)strlen(pkg->name));
        case PM_HAS_FEATURE:
        case PM_IS_INSTANT:
        case PM_NOTIFY_USE:
            if (!read_string(in, &name) || !OK(AParcel_readInt32(in, &value)) || !END(in))
                return STATUS_BAD_VALUE;
            if (code == PM_NOTIFY_USE) {
                if (strcmp(name.text, pkg->name) != 0 || value < 0) return STATUS_PERMISSION_DENIED;
                printf("APK_USE package=%s reason=%d\n", pkg->name, value);
                return STATUS_OK;
            }
            // The product currently registers no optional system features and
            // admits installed (non-instant) packages only.
            TRY(platform_status(out, EX_NONE));
            return AParcel_writeBool(out, false);
        case PM_ACTIVITY_INFO:
            TRY(AParcel_readInt32(in, &value));
            if (value != 1) return platform_status(out, EX_ILLEGAL_ARGUMENT);
            break;
        case PM_APPLICATION_INFO:
        case PM_PACKAGE_INFO:
        case PM_PACKAGE_UID:
            break;
        default:
            fprintf(stderr, "APK_PM_UNSUPPORTED code=%u\n", code);
            return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!read_string(in, &name) || (code == PM_ACTIVITY_INFO && !read_string(in, &component))
            || !OK(AParcel_readInt64(in, &flags)) || !OK(AParcel_readInt32(in, &value)) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    bool found = value == 0 && strcmp(name.text, pkg->name) == 0
        && (code != PM_ACTIVITY_INFO || strcmp(component.text, pkg->launcher) == 0);
    TRY(platform_status(out, EX_NONE));
    if (code == PM_PACKAGE_UID) return AParcel_writeInt32(out, found ? uid : -1);
    if (!found) return AParcel_writeInt32(out, 0);
    printf("APK_QUERY package=%s code=%u flags=%" PRId64 "\n", pkg->name, code, flags);
    return append(code == PM_ACTIVITY_INFO ? pkg->activity :
                  code == PM_APPLICATION_INFO ? pkg->application : pkg->info, out);
}
