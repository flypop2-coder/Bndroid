#ifndef BNDROID_OFFLINE_H
#define BNDROID_OFFLINE_H

#include "package.h"

#define MAX_DEFAULT_TRACKERS 16
struct network_tracker {
    AIBinder *callback, *owner;
    AParcel *request;
    int32_t id;
};
struct offline_services {
    AIBinder *connectivity, *stats, *ops, *legacy, *power, *jobs, *shortcuts;
    AIBinder *mount, *battery, *properties, *accounts, *profiles;
    AIBinder *restrictions, *ui_mode, *widgets, *roles, *text, *uri_grants;
    AIBinder_Class *response_type, *messenger_type;
    AIBinder *wake_locks[16], *thermal, *thermal_listeners[8];
    AIBinder_Class *thermal_type;
    struct network_tracker trackers[MAX_DEFAULT_TRACKERS];
    int32_t last_id;
};

binder_status_t process_query(const struct package *pkg, bool resumed, int64_t started,
                              transaction_code_t code, const AParcel *in, AParcel *out);
binder_status_t user_profile(const struct package *pkg, transaction_code_t code, const AParcel *in,
                             AParcel *out);
binder_status_t offline_query(struct offline_services *services, const struct package *pkg,
                              AIBinder *binder, transaction_code_t code, const AParcel *in, AParcel *out);
void offline_close(struct offline_services *services);

#endif
