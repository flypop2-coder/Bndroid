// Read-only Android service views of a supervised session launched with -nic none.
#include "offline.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>

#define OK(expr) ((expr) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define TRY(expr)                                                                                          \
    do {                                                                                                   \
        binder_status_t result = (expr);                                                                   \
        if (result != STATUS_OK)                                                                           \
            return result;                                                                                 \
    } while (0)

// The VM is always externally powered. It has no battery and cannot
// report charge, current, capacity, serial numbers or time estimates.
static binder_status_t battery_query(bool properties, transaction_code_t code, const AParcel *in,
                                     AParcel *out) {
    if (properties) {
        int32_t id;
        if (code != BATTERY_PROPERTY)
            return STATUS_UNKNOWN_TRANSACTION;
        if (!OK(AParcel_readInt32(in, &id)) || !END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, -1));  // property unavailable
        return AParcel_writeInt32(out, 0); // no BatteryProperty
    }
    if (code != BATTERY_CHARGING && code != BATTERY_REMAINING && code != BATTERY_CHARGE_TIME)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!END(in))
        return STATUS_BAD_VALUE;
    TRY(platform_status(out, EX_NONE));
    if (code == BATTERY_CHARGING) {
        printf("APK_BATTERY_STATE present=0 charging=0\n");
        return AParcel_writeBool(out, false);
    }
    return AParcel_writeInt64(out, -1);
}

static binder_status_t answer(AParcel *out, int32_t value) {
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(out, value);
}

// User 0 has no accounts or authenticators. Check the operation package
// and user even when the result is empty. No names or tokens are stored.
static bool owner(const AParcel *in, const struct package *pkg) {
    struct name name;
    return read_name(in, &name, false) && !strcmp(name.data, pkg->name);
}

// The single-package session has no role controller or default handlers.
// Android passes the caller's package for isRoleHeldAsUser only.
static binder_status_t roles(const struct package *pkg, transaction_code_t code, const AParcel *in,
                             AParcel *out) {
    struct name role;
    if (code == ROLE_SMS) {
        if (!integer(in, 0) || !END(in))
            return platform_status(out, EX_SECURITY);
        printf("APK_ROLE_SMS user=0 installed=0\n");
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeString(out, NULL, -1);
    }
    if (code != ROLE_AVAILABLE && code != ROLE_HELD)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!read_name(in, &role, false))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if ((code == ROLE_HELD && !owner(in, pkg)) || !integer(in, 0) || !END(in))
        return platform_status(out, EX_SECURITY);
    printf("APK_ROLE_QUERY held_query=%d result=0\n", code == ROLE_HELD);
    return answer(out, 0);
}

// No installed spell checker. The wire encoding of a null typed object,
// an empty typed array and boolean false is the same single zero word.
static binder_status_t text_services(transaction_code_t code, const AParcel *in, AParcel *out) {
    struct name locale;
    if (code != SPELL_CURRENT && code != SPELL_SUBTYPE && code != SPELL_LIST && code != SPELL_ENABLED)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!integer(in, 0))
        return platform_status(out, EX_SECURITY);
    bool implicit;
    if ((code == SPELL_CURRENT && !read_name(in, &locale, true)) ||
        (code == SPELL_SUBTYPE && !OK(AParcel_readBool(in, &implicit))) || !END(in))
        return STATUS_BAD_VALUE;
    const char *query = code == SPELL_ENABLED ? "enabled" : code == SPELL_LIST ? "list"
                                         : code == SPELL_CURRENT ? "current" : "subtype";
    printf("APK_SPELL_QUERY type=%s result=0\n", query);
    return answer(out, 0);
}

// UserManager and RestrictionsManager describe the same unmanaged user.
// A non-null empty Bundle is a presence word followed by a zero byte count.
static binder_status_t empty_bundle(AParcel *out) {
    TRY(answer(out, 1));
    return AParcel_writeInt32(out, 0);
}

static binder_status_t restrictions(const struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out) {
    switch (code) {
    case RESTRICTIONS_PROVIDER:
    case RESTRICTIONS_APPROVAL:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case RESTRICTIONS_ADMINS:
        return integer(in, 0) && owner(in, pkg) && END(in) ? answer(out, 0)
                                                           : platform_status(out, EX_SECURITY);
    case RESTRICTIONS_APP:
        if (!owner(in, pkg) || !END(in))
            return platform_status(out, EX_SECURITY);
        printf("APK_RESTRICTIONS_APP managed=0\n");
        return empty_bundle(out);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

binder_status_t user_profile(const struct package *pkg, transaction_code_t code, const AParcel *in,
                             AParcel *out) {
    struct name key;
    int32_t user;
    bool enabled;
    switch (code) {
    case USER_PROFILES:
    case USER_VISIBLE_PROFILES:
        if (!integer(in, 0) || !OK(AParcel_readBool(in, &enabled)) || !END(in))
            return platform_status(out, EX_SECURITY);
        printf("APK_USER_PROFILES count=1\n");
        TRY(answer(out, 1));
        return AParcel_writeInt32(out, 0);
    case USER_SERIAL:
    case USER_HANDLE:
        if (!OK(AParcel_readInt32(in, &user)) || !END(in))
            return STATUS_BAD_VALUE;
        return answer(out, user == 0 ? 0 : -1);
    case USER_SAME_GROUP:
        if (!integer(in, 0) || !OK(AParcel_readInt32(in, &user)) || !END(in))
            return platform_status(out, EX_SECURITY);
        return answer(out, user == 0);
    case USER_HEADLESS:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case USER_RESTRICTED:
        return read_name(in, &key, false) && integer(in, 0) && END(in) ? answer(out, 0)
                                                                       : platform_status(out, EX_SECURITY);
    case USER_RESTRICTIONS:
    case USER_APP_RESTRICTIONS:
    case USER_APP_RESTRICTIONS_FOR:
        if ((code != USER_RESTRICTIONS && !owner(in, pkg)) ||
            (code != USER_APP_RESTRICTIONS && !integer(in, 0)) || !END(in))
            return platform_status(out, EX_SECURITY);
        return empty_bundle(out);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

// The original Android 16 manager uses USER_NULL for the process-wide
// contrast callback. The guest has only display 0 and no mutable mode.
static bool ui_user(const AParcel *in) {
    int32_t value;
    return OK(AParcel_readInt32(in, &value)) && (value == 0 || value == -10000);
}

static binder_status_t ui_mode(const struct package *pkg, transaction_code_t code, const AParcel *in,
                               AParcel *out) {
    int32_t types;
    switch (code) {
    case UI_CALLBACK_ADD:
    case UI_CALLBACK_REMOVE: {
        AIBinder *callback = NULL;
        bool valid = OK(AParcel_readStrongBinder(in, &callback)) && callback &&
                     AIBinder_isRemote(callback) && ui_user(in) && END(in);
        if (callback)
            AIBinder_decStrong(callback);
        return platform_status(out, valid ? EX_NONE : EX_SECURITY);
    }
    case UI_APPLICATION_NIGHT:
        if (!OK(AParcel_readInt32(in, &types)) || !END(in) || types < 0 || types > 3)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        // The session has a fixed daytime configuration. Automatic/custom
        // requests follow it. A forced dark change needs Activity recreation.
        if (types == 2)
            return platform_status(out, EX_UNSUPPORTED_OPERATION);
        printf("APK_APPLICATION_NIGHT requested=%d night=0\n", types);
        return platform_status(out, EX_NONE);
    case UI_CURRENT_MODE:
    case UI_NIGHT_MODE:
        if (!integer(in, 0) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (code == UI_CURRENT_MODE)
            printf("APK_UI_MODE normal=1 night=0\n");
        return answer(out, 1); // UI_MODE_TYPE_NORMAL and MODE_NIGHT_NO
    case UI_CONTRAST:
    case UI_INVERT:
    case UI_INVERT_OVERRIDE:
        if (!ui_user(in) || (code == UI_INVERT_OVERRIDE && !owner(in, pkg)) || !END(in))
            return platform_status(out, EX_SECURITY);
        TRY(platform_status(out, EX_NONE));
        return code == UI_CONTRAST ? AParcel_writeFloat(out, 0.0f) : AParcel_writeInt32(out, 0);
    case UI_LOCKED:
    case UI_NIGHT_LOCKED:
        return END(in) ? answer(out, 1) : STATUS_BAD_VALUE;
    case UI_PROJECTIONS:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case UI_PROJECTORS:
        return OK(AParcel_readInt32(in, &types)) && END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

static bool string_list(const AParcel *in) {
    int32_t count;
    struct name name;
    if (!OK(AParcel_readInt32(in, &count)) || count < -1 || count > 64)
        return false;
    for (int32_t i = 0; i < count; ++i)
        if (!read_name(in, &name, false))
            return false;
    return true;
}

static binder_status_t account_features(struct offline_services *s, const struct package *pkg,
                                        const AParcel *in, AParcel *out) {
    AIBinder *target = NULL;
    struct name type;
    if (!OK(AParcel_readStrongBinder(in, &target)) || !target || !AIBinder_isRemote(target) ||
        !read_name(in, &type, false) || !string_list(in) || !owner(in, pkg) || !END(in) ||
        !AIBinder_associateClass(target, s->response_type)) {
        if (target)
            AIBinder_decStrong(target);
        return platform_status(out, EX_SECURITY);
    }
    AParcel *request = NULL, *reply = NULL;
    const AParcel *empty = pkg->catalog.empty_accounts;
    binder_status_t status = AIBinder_prepareTransaction(target, &request);
    if (OK(status))
        status = AParcel_appendFrom(empty, request, 0, AParcel_getDataSize(empty));
    if (OK(status))
        status = AIBinder_transact(target, ACCOUNT_RESULT, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    AIBinder_decStrong(target);
    if (OK(status))
        printf("APK_ACCOUNT_FEATURES accounts=0\n");
    return platform_status(out, OK(status) ? EX_NONE : EX_ILLEGAL_STATE);
}

static binder_status_t accounts(struct offline_services *s, const struct package *pkg,
                                transaction_code_t code, const AParcel *in, AParcel *out) {
    struct name type;
    bool valid;
    switch (code) {
    case ACCOUNT_FEATURES:
        return account_features(s, pkg, in, out);
    case ACCOUNT_AUTHENTICATORS:
        valid = integer(in, 0);
        break;
    case ACCOUNT_FOR_PACKAGE:
        valid = owner(in, pkg) && integer(in, (int32_t)AIBinder_getCallingUid()) && owner(in, pkg);
        break;
    case ACCOUNT_FOR_TYPE:
        valid = read_name(in, &type, true) && owner(in, pkg) && owner(in, pkg);
        break;
    case ACCOUNT_LIST:
        valid = read_name(in, &type, true) && integer(in, 0) && owner(in, pkg);
        break;
    case ACCOUNT_REGISTER:
    case ACCOUNT_UNREGISTER:
        // AccountManager retains listeners and posts the initial update.
        // The account database cannot change in this session.
        if (!string_list(in) || !owner(in, pkg) || !END(in))
            return platform_status(out, EX_SECURITY);
        return platform_status(out, EX_NONE);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!valid || !END(in))
        return platform_status(out, EX_SECURITY);
    printf("APK_ACCOUNT_LIST authenticators=%d count=0\n", code == ACCOUNT_AUTHENTICATORS);
    return answer(out, 0); // present, zero-length typed array
}

static binder_status_t profiles(const struct package *pkg, transaction_code_t code, const AParcel *in,
                                AParcel *out) {
    if (code != CROSS_TARGETS && code != CROSS_ALLOWED && code != CROSS_REQUEST)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!owner(in, pkg) || !END(in))
        return platform_status(out, EX_SECURITY);
    if (code == CROSS_TARGETS)
        printf("APK_PROFILES_TARGETS count=0\n");
    return answer(out, 0); // empty user handle list or false
}

// The kernel creates the admitted package trees. This read-only endpoint
// cannot create directories or bypass file permissions on an app's behalf.
static binder_status_t storage_query(const struct package *pkg, transaction_code_t code, const AParcel *in,
                                     AParcel *out) {
    const AParcel *item = NULL;
    struct name owner;
    int32_t flags;
    switch (code) {
    case STORAGE_LIST:
        if (!integer(in, 0) || !read_name(in, &owner, false) || strcmp(owner.data, pkg->name))
            return platform_status(out, EX_SECURITY);
        item = pkg->catalog.storage;
        break;
    case STORAGE_VOLUMES:
        item = pkg->catalog.volume;
        break;
    case STORAGE_RECORDS:
        break;
    case STORAGE_DISKS:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case STORAGE_UNLOCKED:
        return integer(in, 0) && END(in) ? answer(out, 1) : platform_status(out, EX_SECURITY);
    case STORAGE_REGISTER:
    case STORAGE_UNREGISTER: {
        // The primary volume stays mounted throughout this process.
        AIBinder *listener = NULL;
        bool ok = OK(AParcel_readStrongBinder(in, &listener)) && listener && AIBinder_isRemote(listener) &&
                  END(in);
        if (listener)
            AIBinder_decStrong(listener);
        return ok ? platform_status(out, EX_NONE) : STATUS_BAD_VALUE;
    }
    case STORAGE_FIXUP: {
        // ContextImpl calls fixupAppDir on an existing directory when it
        // cannot write there. The immutable expansion mount already has the
        // intended permissions. Accept this one canonical owner path only.
        char path[128];
        int n = snprintf(path, sizeof(path), "/storage/emulated/0/Android/obb/%s", pkg->name);
        if (n <= 0 || (size_t)n >= sizeof(path) || !read_name(in, &owner, false) || !END(in) ||
            strcmp(owner.data, path))
            return platform_status(out, EX_SECURITY);
        return platform_status(out, EX_NONE);
    }
    case STORAGE_MKDIRS:
        return platform_status(out, EX_SECURITY);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!OK(AParcel_readInt32(in, &flags)) || (flags & ~0x1f00) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (!item)
        return answer(out, 0);
    TRY(answer(out, 1)); // singleton typed array
    printf("APK_STORAGE_VOLUME primary=1 info=%d\n", code == STORAGE_VOLUMES);
    return AParcel_appendFrom(item, out, 0, AParcel_getDataSize(item));
}

// The preview has neither an independent JobService host nor a launcher
// shortcut store. Never retain, dispatch or decode denied parcelables.
static binder_status_t empty_slice(AParcel *out) {
    TRY(answer(out, 1));
    return AParcel_writeInt32(out, 0);
}

// The snapshot belongs to a process-local provider. It creates no incoming,
// outgoing or persistable URI grants, even when the user saves an app profile.
static binder_status_t uri_grants(const struct package *pkg, transaction_code_t code,
                                  const AParcel *in, AParcel *out) {
    if (code != URI_PERMISSIONS)
        return STATUS_UNKNOWN_TRANSACTION;
    if (!owner(in, pkg))
        return platform_status(out, EX_SECURITY);
    int32_t incoming, persisted;
    if (!OK(AParcel_readInt32(in, &incoming)) || (incoming != 0 && incoming != 1) ||
        !OK(AParcel_readInt32(in, &persisted)) || (persisted != 0 && persisted != 1) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    printf("APK_URI_PERMISSIONS incoming=%d persisted=%d count=0\n", incoming, persisted);
    return empty_slice(out);
}

// No launcher widget host or enabled provider registry is installed. The
// framework also makes a background inheritance notification on construction.
static binder_status_t widgets(const struct package *pkg, transaction_code_t code, const AParcel *in,
                               AParcel *out) {
    struct name name;
    int32_t value;
    switch (code) {
    case WIDGET_METADATA: {
        struct name key;
        if (!integer(in, 1) || !owner(in, pkg))
            return platform_status(out, EX_SECURITY);
        if (!read_name(in, &name, false) || !read_name(in, &key, true) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        for (int i = 0; i < pkg->catalog.widget_count; ++i) {
            struct widget_metadata *entry = &pkg->catalog.widgets[i];
            if (strcmp(name.data, entry->component->name) || entry->component->state == 2)
                continue;
            for (int k = 0; k < entry->count; ++k) {
                if (key.length == -1 ? k != 0 : strcmp(key.data, entry->keys[k]) != 0)
                    continue;
                entry->selected = k;
                printf("APK_PROVIDER_METADATA default=%d hosts=0\n", entry->selected == 0);
                return platform_status(out, EX_NONE);
            }
        }
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    case WIDGET_BITMAP_LIMIT:
        // No bitmap cache or rendered RemoteViews in this session.
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case WIDGET_PIN_SUPPORTED:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case WIDGET_PROVIDERS:
        if (!OK(AParcel_readInt32(in, &value)) || !integer(in, 0) || !read_name(in, &name, true) ||
            !END(in))
            return platform_status(out, EX_SECURITY);
        // Both all-visible and package-filtered searches have no matches.
        return empty_slice(out);
    case WIDGET_INHERITANCE:
        return integer(in, 0) && END(in) ? platform_status(out, EX_NONE)
                                         : platform_status(out, EX_SECURITY);
    case WIDGET_IDS:
        if (!integer(in, 1) || !owner(in, pkg) || !read_name(in, &name, false) || !END(in))
            return platform_status(out, EX_SECURITY);
        printf("APK_WIDGET_IDS count=0\n");
        return answer(out, 0);
    case WIDGET_BIND_PERMISSION:
    case WIDGET_BOUND:
        return owner(in, pkg) && integer(in, 0) && END(in) ? answer(out, 0)
                                                           : platform_status(out, EX_SECURITY);
    case WIDGET_HOST_IDS:
    case WIDGET_INFO:
    case WIDGET_CONFIG_PENDING:
    case WIDGET_OPTIONS:
        if (!owner(in, pkg) || !OK(AParcel_readInt32(in, &value)) || !END(in))
            return platform_status(out, EX_SECURITY);
        return code == WIDGET_OPTIONS ? empty_bundle(out) : answer(out, 0);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
}

static binder_status_t jobs(const struct package *pkg, transaction_code_t code, const AParcel *in,
                            AParcel *out) {
    struct name name;
    int32_t id;
    switch (code) {
    case JOB_CANCEL_ALL:
        return END(in) ? platform_status(out, EX_NONE) : STATUS_BAD_VALUE;
    case JOB_ALL:
        return END(in) ? answer(out, 0) : STATUS_BAD_VALUE;
    case JOB_CAN_RUN:
    case JOB_PERMISSION:
        if (!read_name(in, &name, false) || strcmp(name.data, pkg->name) ||
            (code == JOB_PERMISSION && !integer(in, 0)) || !END(in))
            return platform_status(out, EX_SECURITY);
        return answer(out, 0);
    case JOB_SCHEDULE:
    case JOB_ENQUEUE:
    case JOB_CLEAR:
    case JOB_LIST:
    case JOB_PENDING:
    case JOB_REASON:
    case JOB_REASONS:
    case JOB_HISTORY:
    case JOB_CANCEL:
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!read_name(in, &name, true))
        return STATUS_BAD_VALUE;
    if (code == JOB_SCHEDULE || code == JOB_ENQUEUE) {
        if (!integer(in, 1) || !OK(AParcel_readInt32(in, &id)) || END(in))
            return STATUS_BAD_VALUE;
        printf("APK_JOB_DECLINED id=%d enqueue=%d\n", id, code == JOB_ENQUEUE);
        return answer(out, 0); // JobScheduler.RESULT_FAILURE
    }
    if (code != JOB_CLEAR && code != JOB_LIST)
        TRY(AParcel_readInt32(in, &id));
    if (!END(in))
        return STATUS_BAD_VALUE;
    switch (code) {
    case JOB_CLEAR:
    case JOB_CANCEL:
        return platform_status(out, EX_NONE);
    case JOB_LIST:
        return empty_slice(out);
    case JOB_REASON:
        return answer(out, -2); // PENDING_JOB_REASON_INVALID_JOB_ID
    case JOB_REASONS:
        TRY(answer(out, 1));
        return AParcel_writeInt32(out, -2);
    default:
        return answer(out, 0); // Absent JobInfo or empty history
    }
}

static binder_status_t shortcuts(const struct package *pkg, transaction_code_t code, const AParcel *in,
                                 AParcel *out) {
    int32_t count, flags;
    struct name name;
    if (code == SHORTCUT_PIN_ENABLED) {
        if (!integer(in, 0) || !OK(AParcel_readInt32(in, &flags)) || !END(in))
            return platform_status(out, EX_SECURITY);
        return answer(out, 0);
    }
    if (!read_name(in, &name, false) || strcmp(name.data, pkg->name))
        return platform_status(out, EX_SECURITY);
    switch (code) {
    case SHORTCUT_SET:
    case SHORTCUT_UPDATE:
    case SHORTCUT_ADD:
        // No cross-user request can publish anything. Drop the entire list
        // including any remote list retriever without following its Binder.
        if (!integer(in, 1) || !OK(AParcel_readInt32(in, &count)) || count < 0 || END(in))
            return STATUS_BAD_VALUE;
        return answer(out, 0);
    case SHORTCUT_MAX:
    case SHORTCUT_CALLS:
    case SHORTCUT_CLEAR:
        break;
    case SHORTCUT_LIST:
        TRY(AParcel_readInt32(in, &flags));
        break;
    case SHORTCUT_USED:
        if (!read_name(in, &name, false))
            return STATUS_BAD_VALUE;
        break;
    case SHORTCUT_ENABLE:
    case SHORTCUT_DISABLE:
    case SHORTCUT_REMOVE:
    case SHORTCUT_REMOVE_LONG:
        TRY(AParcel_readInt32(in, &count));
        if (count < 0 || count > 256)
            return STATUS_BAD_VALUE;
        for (int32_t i = 0; i < count; ++i)
            if (!read_name(in, &name, false))
                return STATUS_BAD_VALUE;
        if (code == SHORTCUT_DISABLE) {
            // Empty shortcut store. Validate the optional plain TextUtils
            // message and resource ID without interpreting application spans.
            int32_t message, resource;
            TRY(AParcel_readInt32(in, &message));
            if (message == 1) {
                int32_t size;
                uint8_t bytes[1028];
                if (!integer(in, 1) || !OK(AParcel_readInt32(in, &size)) || size < 0 || size > 1024)
                    return STATUS_BAD_VALUE;
                int32_t at = AParcel_getDataPosition(in), length = (size + 4) & ~3;
                if (!flat_bytes(in, at, length, bytes) || bytes[size] ||
                    !OK(AParcel_setDataPosition(in, at + length)))
                    return STATUS_BAD_VALUE;
            } else if (message != 0) {
                return STATUS_BAD_VALUE;
            }
            TRY(AParcel_readInt32(in, &resource));
            if (message && resource)
                return STATUS_BAD_VALUE;
        }
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!integer(in, 0) || !END(in))
        return platform_status(out, EX_SECURITY);
    if (code == SHORTCUT_LIST)
        return empty_slice(out);
    if (code == SHORTCUT_MAX || code == SHORTCUT_CALLS)
        return answer(out, 0);
    return platform_status(out, EX_NONE);
}

static binder_status_t app_ops(const struct package *pkg, transaction_code_t code, const AParcel *in,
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

    bool self = uid == (int32_t)AIBinder_getCallingUid() && !strcmp(name.data, pkg->name);
    if (code == OPS_PACKAGE)
        return answer(out, self ? ALLOWED : ERRORED);
    // Frozen AppOpsManager IDs for the session-local capabilities.
    int32_t mode = self && device == 0 ? IGNORED : ERRORED;
    int contacts = pkg->catalog.contact_grants;
    if (mode == IGNORED && ((operation == 40 && pkg->catalog.wake_lock) ||
                            (operation == 4 && (contacts & CONTACTS_READ)) ||
                            (operation == 5 && (contacts & CONTACTS_WRITE)) ||
                            (operation == 62 && (contacts & CONTACTS_ACCOUNTS))))
        mode = ALLOWED;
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
    // One app per boot. UID and total stats both exclude private loopback.
    // The transport counts stream bytes, including TLS framing. IP packet
    // counts are unsupported once a stream has carried bytes.
    const int get_app_traffic = 0x424e5453;
    int64_t bytes[2] = {0, 0};
    if (prctl(get_app_traffic, (unsigned long)bytes, 0UL, 0UL, 0UL))
        return STATUS_FAILED_TRANSACTION;
    TRY(AParcel_writeInt32(out, 36));
    for (int i = 0; i < 2; ++i) {
        TRY(AParcel_writeInt64(out, bytes[i]));
        TRY(AParcel_writeInt64(out, bytes[i] ? -1 : 0));
    }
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

static bool append_request_id(AParcel *out, const AParcel *body, int32_t at, int32_t id) {
    int32_t size = AParcel_getDataSize(body);
    return OK(AParcel_appendFrom(body, out, 0, at)) && OK(AParcel_writeInt32(out, id)) &&
           (size == at + 4 || OK(AParcel_appendFrom(body, out, at + 4, size - at - 4)));
}

static bool send_available(const struct session_catalog *c, const struct network_tracker *t) {
    AParcel *request = NULL, *reply = NULL;
    bool sent = OK(AIBinder_prepareTransaction(t->callback, &request)) &&
                append_request_id(request, c->available_message, c->available_id_at, t->id) &&
                OK(AIBinder_transact(t->callback, MESSENGER_SEND, &request, &reply, FLAG_ONEWAY));
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return sent;
}

static binder_status_t track_default(struct offline_services *s, const struct package *pkg,
                                     const AParcel *in, AParcel *out) {
    struct network_tracker t = {0};
    struct name name, tag;
    int32_t uid, flags, methods;
    // TRACK_DEFAULT is passive. Registration cannot activate a network.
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
    const struct session_catalog *c = &pkg->catalog;
    if (c->network_id && !AIBinder_associateClass(t.callback, s->messenger_type)) {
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
    int32_t size = AParcel_getDataSize(c->network_request);
    if (!t.request || !append_request_id(t.request, c->network_request, c->request_id_at, t.id) ||
        !OK(platform_status(out, EX_NONE)) || !OK(AParcel_appendFrom(t.request, out, 0, size))) {
        clear_tracker(&t);
        return STATUS_NO_MEMORY;
    }
    // The Framework holds its callback lock until requestNetwork returns.
    // IMessenger delivery is one-way, with the very same request ID.
    if (c->network_id && !send_available(c, &t)) {
        clear_tracker(&t);
        return STATUS_FAILED_TRANSACTION;
    }
    *slot = t;
    printf("APK_NETWORK_TRACK id=%d uid=%u\n", t.id, AIBinder_getCallingUid());
    if (c->network_id)
        printf("APK_NETWORK_AVAILABLE id=%d network=%d uid=%u\n", t.id, c->network_id, AIBinder_getCallingUid());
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
    const struct session_catalog *c = &pkg->catalog;
    const AParcel *item = NULL;
    bool array = false;
    switch (code) {
    case NET_REQUEST:
        return track_default(s, pkg, in, out);
    case NET_RELEASE:
        return release_default(s, in, out);
    case NET_ACTIVE:
    case NET_ALL:
        item = c->network;
        array = code == NET_ALL;
        break;
    case NET_INFO:
    case NET_ALL_INFO:
        item = c->network_info;
        array = code == NET_ALL_INFO;
        break;
    case NET_ACTIVE_LINK:
        item = c->link_properties;
        break;
    case NET_GLOBAL_PROXY:
        break;
    case NET_RESTRICTION:
    case NET_METERED:
        result = 1; // Data Saver disabled. No unmetered link is available.
        break;
    case NET_TYPE:
    case NET_TYPE_INFO:
    case NET_TYPE_LINK:
    case NET_SUPPORTED:
        TRY(AParcel_readInt32(in, &value));
        if (c->network_id && value == c->network_type) {
            if (code == NET_SUPPORTED)
                result = 1;
            else if (code == NET_TYPE)
                item = c->network;
            else
                item = code == NET_TYPE_INFO ? c->network_info : c->link_properties;
        }
        break;
    case NET_UID_INFO:
    case NET_CAPABILITIES:
    case NET_LINK:
    case NET_PROXY:
        TRY(AParcel_readInt32(in, &present));
        if (present == 1) {
            // The factory Network parcel includes the private DNS bypass
            // bit after netId. This profile never issues a bypass handle.
            TRY(AParcel_readInt32(in, &value));
            if (!integer(in, 0))
                return STATUS_BAD_VALUE;
        } else if (present != 0) {
            return STATUS_BAD_VALUE;
        }
        if (code == NET_CAPABILITIES &&
            (!read_name(in, &name, false) || strcmp(name.data, pkg->name) || !read_name(in, &tag, true)))
            return STATUS_BAD_VALUE;
        if (code == NET_UID_INFO && (!integer(in, (int32_t)AIBinder_getCallingUid()) || !integer(in, 0)))
            return platform_status(out, EX_SECURITY);
        if (present && c->network_id && value == c->network_id) {
            if (code == NET_UID_INFO)
                item = c->network_info;
            if (code == NET_CAPABILITIES)
                item = c->capabilities;
            if (code == NET_LINK)
                item = c->link_properties;
        }
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    if (!END(in))
        return STATUS_BAD_VALUE;
    if (!item)
        return answer(out, result);
    TRY(platform_status(out, EX_NONE));
    if (array)
        TRY(AParcel_writeInt32(out, 1));
    return AParcel_appendFrom(item, out, 0, AParcel_getDataSize(item));
}

// There is no suspend state or physical device. Keep the application's
// partial wake tokens for this session only. Never grant a display or
// network capability, delegate attribution, or outlive the process.
static binder_status_t wake_lock(struct offline_services *s, const struct package *pkg, const AParcel *in,
                                 AParcel *out, bool acquire) {
    if (!pkg->catalog.wake_lock)
        return platform_status(out, EX_SECURITY);
    AIBinder *token = NULL, *callback = NULL;
    int32_t flags, display, error = EX_ILLEGAL_ARGUMENT;
    struct name value;
    if (!OK(AParcel_readStrongBinder(in, &token)) || !token || !AIBinder_isRemote(token) ||
        !OK(AParcel_readInt32(in, &flags)))
        goto done;
    if (acquire) {
        if (flags != 1 || !read_name(in, &value, false) || !read_name(in, &value, false) ||
            strcmp(value.data, pkg->name) || !integer(in, 0) || !read_name(in, &value, true) ||
            !OK(AParcel_readInt32(in, &display)) || (display != 0 && display != -1) ||
            !OK(AParcel_readStrongBinder(in, &callback)) || callback || !END(in)) {
            error = EX_SECURITY;
            goto done;
        }
    } else if ((flags & ~0x10001) || !END(in)) {
        goto done;
    }
    AIBinder **empty = NULL;
    for (size_t i = 0; i < sizeof(s->wake_locks) / sizeof(s->wake_locks[0]); ++i) {
        AIBinder **slot = &s->wake_locks[i];
        if (!*slot) {
            if (!empty)
                empty = slot;
        } else if (!AIBinder_lt(*slot, token) && !AIBinder_lt(token, *slot)) {
            if (!acquire) {
                AIBinder_decStrong(*slot);
                *slot = NULL;
                printf("APK_POWER_RELEASE timeout=%d\n", !!(flags & 0x10000));
            }
            error = EX_NONE;
            goto done;
        }
    }
    error = EX_NONE;
    if (acquire) {
        if (!empty) {
            error = EX_ILLEGAL_STATE;
            goto done;
        }
        *empty = token;
        token = NULL;
        printf("APK_POWER_ACQUIRE level=1\n");
    }
done:
    if (callback)
        AIBinder_decStrong(callback);
    if (token)
        AIBinder_decStrong(token);
    return platform_status(out, error);
}

// The VM has no hardware sensors or thermal throttling. Report the current
// policy once per listener. An unsupported temperature forecast is NaN.
static bool send_thermal_status(AIBinder *target) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t status = AIBinder_prepareTransaction(target, &request);
    if (OK(status))
        status = AParcel_writeInt32(request, 0); // THERMAL_STATUS_NONE
    if (OK(status))
        status = AIBinder_transact(target, THERMAL_CHANGED, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return OK(status);
}

static binder_status_t thermal_query(struct offline_services *s, transaction_code_t code, const AParcel *in,
                                     AParcel *out) {
    if (code == THERMAL_STATUS || code == THERMAL_THRESHOLDS)
        return END(in) ? answer(out, 0) : platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (code == THERMAL_HEADROOM) {
        int32_t seconds;
        if (!OK(AParcel_readInt32(in, &seconds)) || !END(in) || seconds < 0 || seconds > 60)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeFloat(out, NAN);
    }
    if (code != THERMAL_REGISTER && code != THERMAL_UNREGISTER)
        return STATUS_UNKNOWN_TRANSACTION;
    AIBinder *target = NULL, **empty = NULL;
    if (!OK(AParcel_readStrongBinder(in, &target)) || !target || !AIBinder_isRemote(target) || !END(in) ||
        !AIBinder_associateClass(target, s->thermal_type)) {
        if (target)
            AIBinder_decStrong(target);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    bool add = code == THERMAL_REGISTER;
    for (size_t i = 0; i < sizeof(s->thermal_listeners) / sizeof(s->thermal_listeners[0]); ++i) {
        AIBinder **slot = &s->thermal_listeners[i];
        if (!*slot) {
            if (!empty)
                empty = slot;
        } else if (!AIBinder_lt(*slot, target) && !AIBinder_lt(target, *slot)) {
            if (!add) {
                AIBinder_decStrong(*slot);
                *slot = NULL;
            }
            AIBinder_decStrong(target);
            return answer(out, !add);
        }
    }
    if (add && empty && send_thermal_status(target)) {
        *empty = target;
        return answer(out, 1);
    }
    AIBinder_decStrong(target);
    return answer(out, 0);
}

static binder_status_t power_query(struct offline_services *s, const struct package *pkg,
                                   transaction_code_t code, const AParcel *in, AParcel *out) {
    int32_t display = 0, level;
    bool result = false;
    switch (code) {
    case POWER_ACQUIRE:
    case POWER_RELEASE:
        return wake_lock(s, pkg, in, out, code == POWER_ACQUIRE);
    case POWER_DISPLAY:
    case POWER_INTERACTIVE:
        if (code == POWER_DISPLAY)
            TRY(AParcel_readInt32(in, &display));
        result = pkg->screen && display == 0;
        break;
    case POWER_LEVEL:
    case POWER_LEVEL_DISPLAY:
        TRY(AParcel_readInt32(in, &level));
        if (code == POWER_LEVEL_DISPLAY)
            TRY(AParcel_readInt32(in, &display));
        result = (display == 0 || display == -1) && level == 1;
        break;
    case POWER_IDLE:
    case POWER_LIGHT_IDLE:
    case POWER_SAVER:
    case POWER_TRIGGER:
    case POWER_AMBIENT:
    case POWER_BATTERY_SAVER:
        break;
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    return END(in) ? answer(out, result) : platform_status(out, EX_ILLEGAL_ARGUMENT);
}

// Android 16's RunningAppProcessInfo is a size-prefixed AIDL parcelable.
// The admitted app sees only its own process, never the manager or parser.
binder_status_t process_query(const struct package *pkg, bool resumed, int64_t started,
                              transaction_code_t code, const AParcel *in, AParcel *out) {
    if (code == ACTIVITY_HISTORY) {
        struct name name;
        int32_t pid, limit;
        if (!read_name(in, &name, true) || (name.length != -1 && strcmp(name.data, pkg->name)) ||
            !OK(AParcel_readInt32(in, &pid)) || pid < 0 || !OK(AParcel_readInt32(in, &limit)) ||
            limit < 0 || !integer(in, 0) || !END(in))
            return platform_status(out, EX_SECURITY);
        TRY(answer(out, 1));
        return AParcel_writeInt32(out, 0); // No prior exits in this fresh session.
    }
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    TRY(platform_status(out, EX_NONE));
    if (code == ACTIVITY_PROCESSES)
        TRY(AParcel_writeInt32(out, 1)); // singleton typed list
    TRY(AParcel_writeInt32(out, 1));
    int32_t at = AParcel_getDataPosition(out);
    int32_t length = (int32_t)strlen(pkg->name);
    TRY(AParcel_writeInt32(out, 0));
    TRY(AParcel_writeString(out, pkg->name, length));
    TRY(AParcel_writeInt32(out, AIBinder_getCallingPid()));
    TRY(AParcel_writeInt32(out, AIBinder_getCallingUid()));
    TRY(AParcel_writeInt32(out, 1));
    TRY(AParcel_writeString(out, pkg->name, length));
    // Dependencies, flags, trim, importance, LRU, reason, source PID,
    // null source component, reason importance, process state and focus.
    const int32_t fields[] = {
        -1, 0, 0, pkg->screen ? 100 : 400, 0, 0, 0, -1, 0, pkg->screen ? 2 : 14, resumed ? 1 : 0};
    for (size_t i = 0; i < sizeof(fields) / sizeof(fields[0]); ++i)
        TRY(AParcel_writeInt32(out, fields[i]));
    TRY(AParcel_writeInt64(out, started));
    int32_t end = AParcel_getDataPosition(out);
    TRY(AParcel_setDataPosition(out, at));
    TRY(AParcel_writeInt32(out, end - at));
    return AParcel_setDataPosition(out, end);
}

binder_status_t offline_query(struct offline_services *s, const struct package *pkg, AIBinder *binder,
                              transaction_code_t code, const AParcel *in, AParcel *out) {
    binder_status_t result;
    const char *name;
    if (binder == s->accounts) {
        name = "ACCOUNT";
        result = accounts(s, pkg, code, in, out);
    } else if (binder == s->profiles) {
        name = "PROFILES";
        result = profiles(pkg, code, in, out);
    } else if (binder == s->restrictions) {
        name = "RESTRICTIONS";
        result = restrictions(pkg, code, in, out);
    } else if (binder == s->ui_mode) {
        name = "UI_MODE";
        result = ui_mode(pkg, code, in, out);
    } else if (binder == s->roles) {
        name = "ROLE";
        result = roles(pkg, code, in, out);
    } else if (binder == s->text) {
        name = "SPELL";
        result = text_services(code, in, out);
    } else if (binder == s->uri_grants) {
        name = "URI_GRANTS";
        result = uri_grants(pkg, code, in, out);
    } else if (binder == s->widgets) {
        name = "WIDGET";
        result = widgets(pkg, code, in, out);
    } else if (binder == s->ops) {
        name = "APP_OPS";
        result = app_ops(pkg, code, in, out);
    } else if (binder == s->jobs) {
        name = "JOB";
        result = jobs(pkg, code, in, out);
    } else if (binder == s->shortcuts) {
        name = "SHORTCUT";
        result = shortcuts(pkg, code, in, out);
    } else if (binder == s->mount) {
        name = "STORAGE";
        result = storage_query(pkg, code, in, out);
    } else if (binder == s->battery || binder == s->properties) {
        name = "BATTERY";
        result = battery_query(binder == s->properties, code, in, out);
    } else if (binder == s->thermal) {
        name = "THERMAL";
        result = thermal_query(s, code, in, out);
    } else if (binder == s->power) {
        name = "POWER";
        result = power_query(s, pkg, code, in, out);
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
    if (s->power)
        AIBinder_decStrong(s->power);
    if (s->jobs)
        AIBinder_decStrong(s->jobs);
    if (s->shortcuts)
        AIBinder_decStrong(s->shortcuts);
    if (s->accounts)
        AIBinder_decStrong(s->accounts);
    if (s->profiles)
        AIBinder_decStrong(s->profiles);
    if (s->restrictions)
        AIBinder_decStrong(s->restrictions);
    if (s->ui_mode)
        AIBinder_decStrong(s->ui_mode);
    if (s->roles)
        AIBinder_decStrong(s->roles);
    if (s->text)
        AIBinder_decStrong(s->text);
    if (s->uri_grants)
        AIBinder_decStrong(s->uri_grants);
    if (s->widgets)
        AIBinder_decStrong(s->widgets);
    if (s->mount)
        AIBinder_decStrong(s->mount);
    if (s->battery)
        AIBinder_decStrong(s->battery);
    if (s->properties)
        AIBinder_decStrong(s->properties);
    if (s->thermal)
        AIBinder_decStrong(s->thermal);
    for (size_t i = 0; i < sizeof(s->thermal_listeners) / sizeof(s->thermal_listeners[0]); ++i)
        if (s->thermal_listeners[i])
            AIBinder_decStrong(s->thermal_listeners[i]);
    for (size_t i = 0; i < sizeof(s->wake_locks) / sizeof(s->wake_locks[0]); ++i)
        if (s->wake_locks[i])
            AIBinder_decStrong(s->wake_locks[i]);
    *s = (struct offline_services){0};
}
