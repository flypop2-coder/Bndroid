#ifndef BNDROID_APP_SENDERS_H
#define BNDROID_APP_SENDERS_H
#include "receivers.h"

#define MAX_SENDERS 32
struct pending_broadcast {
    AIBinder *token;
    AParcel *intent;
    struct broadcast_route route;
    int32_t request;
    bool once;
    bool scheduled, elapsed;
    int64_t deadline;
};

struct senders {
    AIBinder_Class *type;
    int live, scheduled;
    struct pending_broadcast slots[MAX_SENDERS];
};

bool senders_handle(transaction_code_t code);
binder_status_t senders_query(struct senders *s, struct receivers *receivers, const struct package *pkg,
                              AIBinder *app, transaction_code_t code, const AParcel *in, AParcel *out);
binder_status_t senders_alarm(struct senders *s, const AParcel *in, AParcel *out, int type,
                              int64_t deadline);
int senders_dispatch(struct senders *s, struct receivers *receivers, AIBinder *app, int64_t wall,
                     int64_t elapsed);
void senders_unschedule_all(struct senders *s);
void senders_close(struct senders *s);
#endif
