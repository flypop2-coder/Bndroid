#ifndef BNDROID_APP_RECEIVERS_H
#define BNDROID_APP_RECEIVERS_H
#include "package.h"

#define MAX_RECEIVERS 32
struct receivers {
    struct {
        AIBinder *target;
        struct receiver_actions *actions;
        bool tick, battery;
    } slots[MAX_RECEIVERS];
    int32_t ticking;
    int64_t next_minute;
};

binder_status_t receivers_update(struct receivers *s, const struct package *pkg, AIBinder *app,
                                 transaction_code_t code, const AParcel *in, AParcel *out);
int receivers_send(struct receivers *s, AIBinder *app, const struct broadcast_route *route,
                   const AParcel *intent, int32_t result);
int receivers_tick(struct receivers *s, const struct package *pkg, AIBinder *app, int64_t now);
void receivers_close(struct receivers *s);
#endif
