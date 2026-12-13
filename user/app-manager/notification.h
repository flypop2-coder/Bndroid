#ifndef BNDROID_APP_NOTIFICATION_H
#define BNDROID_APP_NOTIFICATION_H
#include "protocol.h"
#include "channels.h"

#define MAX_TOASTS 5
#define MAX_ALERTS 8
struct alert;
struct toast {
    AIBinder *token, *callback;
    AParcel *text;
    int32_t id, duration;
    int64_t until;
    bool cancelled;
};
struct notification {
    AIBinder *service;
    AIBinder_Class *callback_type;
    struct toast queue[MAX_TOASTS];
    struct channel_list channels;
    int32_t count, generation;
    bool preview, enabled;
    struct alert *alerts[MAX_ALERTS];
    int32_t active;
};

bool bndroid_app_text(const uint8_t *data, size_t size);
binder_status_t notification_query(struct notification *s, const char *package, transaction_code_t code,
                                   const AParcel *in, AParcel *out, int64_t now);
binder_status_t notification_update(struct notification *s, transaction_code_t code, const AParcel *in,
                                    AParcel *out, int64_t now);
void notification_close(struct notification *s);
#endif
