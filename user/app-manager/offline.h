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
    AIBinder *connectivity, *stats, *ops, *legacy;
    struct network_tracker trackers[MAX_DEFAULT_TRACKERS];
    int32_t last_id;
};

binder_status_t offline_query(struct offline_services *services, const struct package *pkg,
                              AIBinder *binder, transaction_code_t code, const AParcel *in, AParcel *out);
void offline_close(struct offline_services *services);

#endif
