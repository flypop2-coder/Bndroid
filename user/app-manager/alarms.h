#ifndef BNDROID_APP_ALARMS_H
#define BNDROID_APP_ALARMS_H
#include "protocol.h"

struct senders;
#define MAX_SESSION_ALARMS 32
struct session_alarm {
    AIBinder *target;
    int64_t deadline;
    bool elapsed, firing;
};
struct alarms {
    AIBinder *service, *completion;
    AIBinder_Class *listener_type;
    int live;
    struct session_alarm slots[MAX_SESSION_ALARMS];
};

binder_status_t alarm_query(struct alarms *s, struct senders *senders, AIBinder *binder,
                            const char *package, transaction_code_t code, const AParcel *in, AParcel *out);
int alarms_dispatch(struct alarms *s, int64_t wall, int64_t elapsed);
void alarms_close(struct alarms *s);
#endif
