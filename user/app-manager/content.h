#ifndef BNDROID_APP_CONTENT_H
#define BNDROID_APP_CONTENT_H
#include "package.h"

struct content_key {
    char authority[256];
    uint8_t path[1024];
};
struct listener {
    AIBinder *target;
    struct content_key key;
    bool descendants;
};
struct content {
    AIBinder *service;
    AIBinder_Class *observer_type;
    struct listener *slots;
};

bool bndroid_activity_data(const uint8_t *data, size_t size, struct content_key *output);
bool bndroid_content_key(const uint8_t *data, size_t size, struct content_key *output);
bool bndroid_content_matches(const struct content_key *registered, const struct content_key *event,
                             bool descendants, bool skip);
binder_status_t content_query(struct content *s, const struct package *pkg, transaction_code_t code,
                              const AParcel *in, AParcel *out);
void content_close(struct content *s);
#endif
