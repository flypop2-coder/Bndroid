#ifndef BNDROID_PACKAGE_H
#define BNDROID_PACKAGE_H
#include "protocol.h"

#define PACKAGE_DESCRIPTOR "android.content.pm.IPackageManager"
#define PERMISSION_DESCRIPTOR "android.permission.IPermissionManager"

struct package {
    const char *name, *launcher, *digest;
    int32_t target;
    int64_t version;
    AParcel *splits, *application, *info, *activity, *bind;
};
bool package_load_splits(struct package *pkg);
void package_close(struct package *pkg);
binder_status_t package_publish(struct package *pkg, uint32_t pid, const AParcel *in, AParcel *out);
binder_status_t package_query(struct package *pkg, transaction_code_t code, const AParcel *in,
                              AParcel *out, int32_t uid);
binder_status_t package_permissions(struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out);
binder_status_t package_bind(struct package *pkg, AIBinder *thread, int64_t elapsed, int64_t uptime);
#endif
