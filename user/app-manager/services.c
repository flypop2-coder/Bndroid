// Explicit in-process started and bound services. The session catalog owns
// the verified ServiceInfo, compatibility parcel and Intent templates.
#include "services.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <stdio.h>

#define OK(x) ((x) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))

int32_t bndroid_service_start(struct service_state *state);
int32_t bndroid_service_stop(struct service_state *state, int32_t id);
int32_t bndroid_service_bind(struct service_state *state, bool auto_create);
int32_t bndroid_service_unbind(struct service_state *state);
int32_t bndroid_service_publish(struct service_state *state);
int32_t bndroid_service_unbound(struct service_state *state);
int32_t bndroid_service_finish(struct service_state *state);
int32_t bndroid_service_done(struct service_state *state, int32_t kind, int32_t id, int32_t result);

static bool same(AIBinder *a, AIBinder *b) { return a && b && !AIBinder_lt(a, b) && !AIBinder_lt(b, a); }

static void drop_client(struct service_client *client) {
    if (client->connection)
        AIBinder_decStrong(client->connection);
    *client = (struct service_client){0};
}

static void release(struct service_instance *s) {
    for (int i = 0; i < MAX_SERVICE_CLIENTS; ++i)
        drop_client(&s->clients[i]);
    if (s->published)
        AIBinder_decStrong(s->published);
    if (s->binding)
        AIBinder_decStrong(s->binding);
    if (s->token)
        AIBinder_decStrong(s->token);
    if (s->intent)
        AParcel_delete(s->intent);
    *s = (struct service_instance){0};
}

static int read_slot(const struct service_book *book, const AParcel *in) {
    AIBinder *token = NULL;
    if (!OK(AParcel_readStrongBinder(in, &token)) || !token)
        return -1;
    int index = -1;
    for (int i = 0; i < MAX_SERVICES; ++i)
        if (same(book->slots[i].token, token)) {
            index = i;
            break;
        }
    AIBinder_decStrong(token);
    return index;
}

static bool read_activity(const AParcel *in, AIBinder *const *activities, uint32_t count) {
    AIBinder *token = NULL;
    if (!OK(AParcel_readStrongBinder(in, &token)))
        return false;
    if (!token)
        return true; // application context
    bool valid = false;
    for (uint32_t i = 0; i < count; ++i)
        valid |= same(token, activities[i]);
    AIBinder_decStrong(token);
    return valid;
}

static bool append_item(AParcel *request, const AParcel *item) {
    return item && OK(AParcel_appendFrom(item, request, 0, AParcel_getDataSize(item)));
}

static bool send_oneway(AIBinder *target, transaction_code_t code, AParcel *request, bool valid) {
    AParcel *response = NULL;
    bool ok = valid && OK(AIBinder_transact(target, code, &request, &response, FLAG_ONEWAY));
    if (request)
        AParcel_delete(request);
    if (response)
        AParcel_delete(response);
    return ok;
}

// The transactions share the same one-way IApplicationThread queue.
// Each start carries one ServiceStartArgs inline in a typed ParceledListSlice.
static bool schedule(struct service_book *book, int slot, transaction_code_t code, int32_t id,
                     const AParcel *payload) {
    struct service_instance *s = &book->slots[slot];
    AParcel *request = NULL;
    bool ok = OK(AIBinder_prepareTransaction(book->app, &request)) &&
              OK(AParcel_writeStrongBinder(request, s->token));
    if (code == APPLICATION_CREATE_SERVICE) {
        ok = ok && append_item(request, s->target->info) &&
             append_item(request, book->pkg->catalog.compatibility) &&
             OK(AParcel_writeInt32(request, 2)); // PROCESS_STATE_TOP
    } else if (code == APPLICATION_SERVICE_ARGS) {
        static const char creator[] = "android.app.ServiceStartArgs";
        ok = ok && OK(AParcel_writeInt32(request, 1)) && OK(AParcel_writeInt32(request, 1)) &&
             OK(AParcel_writeString(request, creator, sizeof(creator) - 1)) &&
             OK(AParcel_writeInt32(request, 1)) && OK(AParcel_writeInt32(request, 0)) &&
             OK(AParcel_writeInt32(request, id)) && OK(AParcel_writeInt32(request, 0)) &&
             append_item(request, payload);
    } else if (code == APPLICATION_BIND_SERVICE || code == APPLICATION_UNBIND_SERVICE) {
        ok = ok && OK(AParcel_writeStrongBinder(request, s->binding)) && append_item(request, s->intent);
        if (code == APPLICATION_BIND_SERVICE)
            ok = ok && OK(AParcel_writeBool(request, id == REBIND)) && OK(AParcel_writeInt32(request, 2)) &&
                 OK(AParcel_writeInt64(request, 0));
    }
    if (!send_oneway(book->app, code, request, ok))
        book->failed = true;
    return !book->failed;
}

static bool component(AParcel *out, const char *owner, const char *name) {
    return OK(AParcel_writeString(out, owner, (int32_t)strlen(owner))) &&
           OK(AParcel_writeString(out, name, (int32_t)strlen(name)));
}

static bool connect_clients(struct service_book *book, int slot) {
    struct service_instance *s = &book->slots[slot];
    for (int i = 0; i < MAX_SERVICE_CLIENTS; ++i) {
        struct service_client *c = &s->clients[i];
        if (!c->connection || c->notified)
            continue;
        AParcel *request = NULL;
        bool ok = OK(AIBinder_prepareTransaction(c->connection, &request)) &&
                  OK(AParcel_writeInt32(request, 1)) &&
                  component(request, book->pkg->name, s->target->name) &&
                  OK(AParcel_writeStrongBinder(request, s->published)) &&
                  OK(AParcel_writeStrongBinder(request, NULL)) && OK(AParcel_writeBool(request, false));
        if (!send_oneway(c->connection, CONNECTION_CONNECTED, request, ok)) {
            book->failed = true;
            return false;
        }
        c->notified = true;
        printf("APK_BINDING_CONNECTED slot=%d client=%d null=%d\n", slot, i, !s->published);
    }
    return true;
}

static bool apply(struct service_book *book, int slot, int32_t action, int32_t id) {
    struct service_instance *s = &book->slots[slot];
    switch (action) {
    case ACCEPT:
        return true;
    case BIND:
    case REBIND:
        printf("APK_BINDING_BIND slot=%d rebind=%d\n", slot, action == REBIND);
        return schedule(book, slot, APPLICATION_BIND_SERVICE, action, NULL);
    case CONNECT:
        return connect_clients(book, slot);
    case UNBIND:
        printf("APK_BINDING_UNBIND slot=%d\n", slot);
        return schedule(book, slot, APPLICATION_UNBIND_SERVICE, 0, NULL);
    case DESTROY:
        s->stopping = true;
        printf("APK_SERVICE_STOP slot=%d id=%d\n", slot, id);
        return schedule(book, slot, APPLICATION_STOP_SERVICE, 0, NULL);
    case DESTROYED:
        release(s);
        return true;
    default:
        return false;
    }
}

// Retain a stopping instance until onDestroy returns. An immediate restart
// uses a new token so an old stopSelf cannot affect it.
static int lookup(struct service_book *book, const struct named_item *target, bool create) {
    int slot = -1;
    if (!target)
        return -1;
    for (int i = 0; i < MAX_SERVICES; ++i) {
        const struct service_instance *s = &book->slots[i];
        if (s->target == target && !s->stopping)
            return i;
        if (!s->token && slot < 0)
            slot = i;
    }
    if (!create || slot < 0 || book->ending)
        return -1;
    struct service_instance *s = &book->slots[slot];
    s->token = AIBinder_new(book->token_type, book);
    if (!s->token)
        return -1;
    s->target = target;
    if (!schedule(book, slot, APPLICATION_CREATE_SERVICE, 0, NULL))
        return -1;
    printf("APK_SERVICE_CREATE slot=%d name=%s\n", slot, target->name);
    return slot;
}

static bool request_service(struct service_book *book, const struct named_item *target, bool start,
                            const AParcel *intent) {
    if (book->ending)
        return false;
    int slot = lookup(book, target, start);
    if (slot < 0)
        return false;
    struct service_instance *s = &book->slots[slot];
    if (!start)
        return apply(book, slot, bndroid_service_stop(&s->state, -1), -1);
    int32_t id = bndroid_service_start(&s->state);
    if (!id || !schedule(book, slot, APPLICATION_SERVICE_ARGS, id, intent))
        return false;
    printf("APK_SERVICE_START slot=%d id=%d\n", slot, id);
    return true;
}

static binder_status_t acknowledge(struct service_book *book, const AParcel *in) {
    int slot = read_slot(book, in);
    int32_t kind, id, result;
    if (slot < 0 || !OK(AParcel_readInt32(in, &kind)) || !OK(AParcel_readInt32(in, &id)) ||
        !OK(AParcel_readInt32(in, &result)) || !END(in))
        return STATUS_BAD_VALUE;
    int32_t action = bndroid_service_done(&book->slots[slot].state, kind, id, result);
    if (action == REJECT) {
        fprintf(stderr, "APK_SERVICE_REJECTED slot=%d kind=%d id=%d result=%d\n", slot, kind, id, result);
        return STATUS_BAD_VALUE;
    }
    printf("APK_SERVICE_DONE slot=%d kind=%d id=%d result=%d\n", slot, kind, id, result);
    return apply(book, slot, action, -1) ? STATUS_OK : STATUS_FAILED_TRANSACTION;
}

static binder_status_t reply(AParcel *out, bool accepted) {
    binder_status_t status = platform_status(out, EX_NONE);
    return OK(status) ? AParcel_writeInt32(out, accepted ? 1 : 0) : status;
}

static bool subscribe(struct service_book *book, const struct named_item *target, AParcel **intent,
                      AIBinder *connection, bool create) {
    if (book->ending || !AIBinder_associateClass(connection, book->connection_type))
        return false;
    int slot = lookup(book, target, create);
    if (slot < 0)
        return false;
    struct service_instance *s = &book->slots[slot];
    struct service_client *client = NULL;
    for (int i = 0; i < MAX_SERVICE_CLIENTS; ++i) {
        if (same(s->clients[i].connection, connection))
            return true;
        if (!client && !s->clients[i].connection)
            client = &s->clients[i];
    }
    if (!client)
        return false;
    int32_t action = bndroid_service_bind(&s->state, create);
    if (action == REJECT)
        return false;
    if (action == BIND) {
        s->binding = AIBinder_new(book->token_type, book);
        if (!s->binding) {
            book->failed = true;
            return false;
        }
        s->intent = *intent;
        *intent = NULL;
    }
    AIBinder_incStrong(connection);
    client->connection = connection;
    return apply(book, slot, action, -1);
}

static binder_status_t bind_client(struct service_book *book, AIBinder *const *activities, uint32_t count,
                                   bool instance, const AParcel *in, AParcel *out) {
    if (!package_application_thread(book->app, in) || !read_activity(in, activities, count))
        return platform_status(out, EX_SECURITY);
    struct name owner;
    AParcel *intent = NULL;
    AIBinder *connection = NULL;
    int64_t flags;
    const struct named_item *target = package_service_intent(&book->pkg->catalog, in, &intent, false);
    // BIND_AUTO_CREATE and BIND_DEBUG_UNBIND only. No isolated instances.
    bool accepted = target && integer(in, -1) && OK(AParcel_readStrongBinder(in, &connection)) &&
                    connection && AIBinder_isRemote(connection) && OK(AParcel_readInt64(in, &flags)) &&
                    !(flags & ~INT64_C(3)) && (!instance || integer(in, -1)) &&
                    read_name(in, &owner, false) && !strcmp(owner.data, book->pkg->name) &&
                    integer(in, 0) && END(in) && subscribe(book, target, &intent, connection, flags & 1);
    if (intent)
        AParcel_delete(intent);
    if (connection)
        AIBinder_decStrong(connection);
    return reply(out, accepted);
}

static binder_status_t unbind_client(struct service_book *book, const AParcel *in, AParcel *out) {
    AIBinder *connection = NULL;
    bool accepted = false;
    if (OK(AParcel_readStrongBinder(in, &connection)) && connection && END(in)) {
        // Android unbinds all registrations for this ServiceConnection.
        for (int slot = 0; slot < MAX_SERVICES; ++slot) {
            struct service_instance *s = &book->slots[slot];
            for (int i = 0; i < MAX_SERVICE_CLIENTS; ++i) {
                if (!same(s->clients[i].connection, connection))
                    continue;
                drop_client(&s->clients[i]);
                accepted |= apply(book, slot, bndroid_service_unbind(&s->state), -1);
            }
        }
    }
    if (connection)
        AIBinder_decStrong(connection);
    return reply(out, accepted);
}

static binder_status_t publication(struct service_book *book, bool publish, const AParcel *in,
                                   AParcel *out) {
    int slot = read_slot(book, in);
    if (slot < 0)
        return platform_status(out, EX_SECURITY);
    struct service_instance *s = &book->slots[slot];
    AIBinder *binding = NULL, *endpoint = NULL;
    bool valid = OK(AParcel_readStrongBinder(in, &binding)) && same(binding, s->binding) &&
                 (!publish || (OK(AParcel_readStrongBinder(in, &endpoint)) &&
                               (!endpoint || AIBinder_isRemote(endpoint)))) &&
                 END(in);
    if (binding)
        AIBinder_decStrong(binding);
    int32_t action = !valid    ? REJECT
                     : publish ? bndroid_service_publish(&s->state)
                               : bndroid_service_unbound(&s->state);
    if (action == REJECT) {
        if (endpoint)
            AIBinder_decStrong(endpoint);
        return platform_status(out, EX_SECURITY);
    }
    if (publish)
        s->published = endpoint; // null represents onNullBinding
    printf("APK_BINDING_%s slot=%d\n", publish ? "PUBLISHED" : "FINISHED", slot);
    return platform_status(out, apply(book, slot, action, -1) ? EX_NONE : EX_ILLEGAL_STATE);
}

static binder_status_t peek(struct service_book *book, const AParcel *in, AParcel *out) {
    struct name owner;
    AParcel *intent = NULL;
    const struct named_item *target = package_service_intent(&book->pkg->catalog, in, &intent, false);
    if (intent)
        AParcel_delete(intent);
    int slot = target && integer(in, -1) && read_name(in, &owner, false) &&
                       !strcmp(owner.data, book->pkg->name) && END(in)
                   ? lookup(book, target, false)
                   : -1;
    binder_status_t status = platform_status(out, EX_NONE);
    return OK(status) ? AParcel_writeStrongBinder(out, slot >= 0 ? book->slots[slot].published : NULL)
                      : status;
}

bool services_handles(transaction_code_t code) {
    return code == ACTIVITY_START_SERVICE || code == ACTIVITY_STOP_SERVICE || code == ACTIVITY_STOP_TOKEN ||
           code == ACTIVITY_SERVICE_DONE || code == ACTIVITY_BIND_SERVICE ||
           code == ACTIVITY_BIND_INSTANCE || code == ACTIVITY_UNBIND_SERVICE ||
           code == ACTIVITY_PUBLISH_SERVICE || code == ACTIVITY_UNBIND_FINISHED ||
           code == ACTIVITY_PEEK_SERVICE;
}

binder_status_t services_query(struct service_book *book, AIBinder *const *activities, uint32_t count,
                               transaction_code_t code, const AParcel *in, AParcel *out) {
    if (code == ACTIVITY_SERVICE_DONE)
        return acknowledge(book, in);
    if (code == ACTIVITY_BIND_SERVICE || code == ACTIVITY_BIND_INSTANCE)
        return bind_client(book, activities, count, code == ACTIVITY_BIND_INSTANCE, in, out);
    if (code == ACTIVITY_UNBIND_SERVICE)
        return unbind_client(book, in, out);
    if (code == ACTIVITY_PUBLISH_SERVICE || code == ACTIVITY_UNBIND_FINISHED)
        return publication(book, code == ACTIVITY_PUBLISH_SERVICE, in, out);
    if (code == ACTIVITY_PEEK_SERVICE)
        return peek(book, in, out);
    struct name owner, name;
    if (code == ACTIVITY_STOP_TOKEN) {
        int32_t id;
        if (!integer(in, 1) || !read_name(in, &owner, false) || strcmp(owner.data, book->pkg->name) ||
            !read_name(in, &name, false))
            return reply(out, false);
        int slot = read_slot(book, in);
        return reply(out, slot >= 0 && !strcmp(name.data, book->slots[slot].target->name) &&
                              OK(AParcel_readInt32(in, &id)) && END(in) &&
                              apply(book, slot, bndroid_service_stop(&book->slots[slot].state, id), id));
    }
    bool start = code == ACTIVITY_START_SERVICE;
    if (!package_application_thread(book->app, in))
        return platform_status(out, EX_SECURITY);
    AParcel *intent = NULL;
    const struct named_item *target = package_service_intent(&book->pkg->catalog, in, &intent, !start);
    bool accepted = target && integer(in, -1) &&
                    (!start || (integer(in, 0) && read_name(in, &owner, false) &&
                                !strcmp(owner.data, book->pkg->name) && read_name(in, &name, true))) &&
                    integer(in, 0) && END(in) && request_service(book, target, start, intent);
    if (intent)
        AParcel_delete(intent);
    binder_status_t status = reply(out, accepted);
    if (!OK(status) || !start || !accepted)
        return status;
    return component(out, book->pkg->name, target->name) ? STATUS_OK : STATUS_FAILED_TRANSACTION;
}

bool services_finish(struct service_book *book) {
    book->ending = true;
    for (int i = 0; i < MAX_SERVICES; ++i) {
        struct service_instance *s = &book->slots[i];
        if (!s->token)
            continue;
        for (int j = 0; j < MAX_SERVICE_CLIENTS; ++j)
            drop_client(&s->clients[j]);
        if (!apply(book, i, bndroid_service_finish(&s->state), -1))
            return false;
    }
    return !book->failed;
}

bool services_empty(const struct service_book *book) {
    for (int i = 0; i < MAX_SERVICES; ++i)
        if (book->slots[i].token)
            return false;
    return true;
}

void services_close(struct service_book *book) {
    for (int i = 0; i < MAX_SERVICES; ++i)
        release(&book->slots[i]);
}
