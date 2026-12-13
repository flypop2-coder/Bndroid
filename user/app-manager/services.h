#ifndef BNDROID_APP_SERVICES_H
#define BNDROID_APP_SERVICES_H
#include "package.h"

#define MAX_SERVICES 8
#define MAX_SERVICE_CLIENTS 8
// Exact storage of android_service::Service. Only Rust updates it.
struct service_state {
    uint32_t words[7];
};
enum service_action { REJECT, ACCEPT, BIND, CONNECT, UNBIND, REBIND, DESTROY, DESTROYED };
struct service_client {
    AIBinder *connection;
    bool notified;
};
struct service_instance {
    const struct named_item *target;
    AIBinder *token, *binding, *published;
    AParcel *intent;
    struct service_client clients[MAX_SERVICE_CLIENTS];
    struct service_state state;
    bool stopping;
};
struct service_book {
    const struct package *pkg;
    AIBinder *app;
    AIBinder_Class *token_type, *connection_type;
    struct service_instance slots[MAX_SERVICES];
    bool ending, failed;
};

bool services_handles(transaction_code_t code);
binder_status_t services_query(struct service_book *book, AIBinder *const *activities, uint32_t count,
                               transaction_code_t code, const AParcel *in, AParcel *out);
bool services_finish(struct service_book *book);
bool services_empty(const struct service_book *book);
void services_close(struct service_book *book);
#endif
