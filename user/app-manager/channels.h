#ifndef BNDROID_APP_CHANNELS_H
#define BNDROID_APP_CHANNELS_H
#include "protocol.h"

#define MAX_CHANNELS 16
struct channel;
struct channel_list {
    struct channel *entries[MAX_CHANNELS];
    int32_t count;
};
binder_status_t channels_query(struct channel_list *s, const char *package, transaction_code_t code,
                               const AParcel *in, AParcel *out);
void channels_close(struct channel_list *s);
#endif
