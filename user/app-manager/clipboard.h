#ifndef BNDROID_APP_CLIPBOARD_H
#define BNDROID_APP_CLIPBOARD_H
#include "protocol.h"

#define MAX_CLIP_LISTENERS 8
struct clip_layout {
    int32_t description, clip;
    bool has_text;
};
struct clipboard {
    AIBinder *service;
    AIBinder_Class *listener_type;
    AIBinder *listeners[MAX_CLIP_LISTENERS];
    AParcel *value;
    struct clip_layout layout;
    int version;
    bool cached;
};

bool bndroid_app_clip(const uint8_t *data, size_t size, struct clip_layout *output);
binder_status_t clipboard_query(struct clipboard *s, const char *package, transaction_code_t code,
                                const AParcel *in, AParcel *out, int64_t timestamp);
void clipboard_resume(struct clipboard *s);
void clipboard_close(struct clipboard *s);
#endif
