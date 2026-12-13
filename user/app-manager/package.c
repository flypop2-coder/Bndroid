#include "package.h"
#include "content.h"
#include "parcel.h"
#include "activitythread-contract.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define HANDOFF_VERSION 27
#define OK(expr) ((expr) == STATUS_OK)
#define END(p) (AParcel_getDataPosition(p) == AParcel_getDataSize(p))
#define TRY(expr)                                                                                          \
    do {                                                                                                   \
        binder_status_t status_ = (expr);                                                                  \
        if (status_ != STATUS_OK)                                                                          \
            return status_;                                                                                \
    } while (0)

struct string {
    char text[512];
    int32_t length;
};
static bool allocate_string(void *opaque, int32_t length, char **buffer) {
    struct string *value = opaque;
    if (length < 1 || length > (int32_t)sizeof(value->text))
        return false;
    *buffer = value->text;
    value->length = length;
    return true;
}

static bool read_string(const AParcel *in, struct string *value) {
    return OK(AParcel_readString(in, value, allocate_string)) && value->length > 1 &&
           value->text[value->length - 1] == 0 && !memchr(value->text, 0, value->length - 1);
}

static bool matches(const AParcel *in, const char *expected) {
    struct string value;
    return read_string(in, &value) && strcmp(value.text, expected) == 0;
}

static binder_status_t append(const AParcel *src, AParcel *dest) {
    return AParcel_appendFrom(src, dest, 0, AParcel_getDataSize(src));
}

bool package_load_splits(struct package *pkg) {
    // Encoded from the same image's permissions/platform.xml. It contains
    // compatibility metadata only and confers no permission on a caller.
    FILE *file = fopen("/system/etc/bndroid-splits.bin", "rb");
    if (!file)
        return false;
    uint8_t *data = malloc(65536);
    size_t size = data ? fread(data, 1, 65536, file) : 0;
    bool valid = size >= 4 && size < 65536 && !(size & 3) && !ferror(file);
    fclose(file);
    if (valid) {
        pkg->splits = AParcel_create();
        valid = pkg->splits && OK(AParcel_unmarshal(pkg->splits, data, size));
    }
    free(data);
    return valid;
}

static void close_filter(struct task_filter *filter) {
    if (filter->plain)
        AParcel_delete(filter->plain);
    if (filter->sample)
        AParcel_delete(filter->sample);
}

static void close_tasks(struct task_catalog *tasks) {
    for (int32_t i = 0; i < tasks->count; i++) {
        struct task_target *target = &tasks->targets[i];
        if (target->info)
            AParcel_delete(target->info);
        close_filter(&target->filter);
        close_filter(&target->single_top);
        if (target->launch.data)
            AParcel_delete(target->launch.data);
    }
    free(tasks->targets);
    close_filter(&tasks->reply);
    close_filter(&tasks->entry);
    close_filter(&tasks->share_filter);
    if (tasks->share.data)
        AParcel_delete(tasks->share.data);
    for (int i = 0; i < SHARE_FILE_TYPES; i++)
        if (tasks->share_files[i])
            AParcel_delete(tasks->share_files[i]);
    if (tasks->share_placeholder)
        AParcel_delete(tasks->share_placeholder);
    AParcel *items[] = {tasks->cover.data,        tasks->stop.data,        tasks->resume.data,
                        tasks->delivery.data,     tasks->child_pause.data, tasks->child_stop.data,
                        tasks->child_destroy.data, tasks->new_intent.data, tasks->placeholder};
    for (size_t i = 0; i < sizeof(items) / sizeof(items[0]); ++i)
        if (items[i])
            AParcel_delete(items[i]);
}

static void close_catalog(struct session_catalog *c) {
    for (int i = 0; i < c->receiver_count; ++i) {
        if (c->receivers[i].info)
            AParcel_delete(c->receivers[i].info);
        close_filter(&c->receivers[i].filter);
    }
    free(c->receivers);
    if (c->receiver_compatibility)
        AParcel_delete(c->receiver_compatibility);
    for (int i = 0; i < c->widget_count; ++i)
        free(c->widgets[i].keys);
    free(c->widgets);
    free(c->components);
    if (c->contacts)
        AParcel_delete(c->contacts);
    if (c->empty_accounts)
        AParcel_delete(c->empty_accounts);
    close_filter(&c->broadcast[0]);
    close_filter(&c->broadcast[1]);
    AParcel *network[] = {c->network_request, c->available_message, c->network, c->network_info,
                          c->capabilities, c->link_properties};
    for (size_t i = 0; i < sizeof(network) / sizeof(*network); ++i)
        if (network[i])
            AParcel_delete(network[i]);
    for (int32_t i = 0; i < MAX_RESOLUTIONS; ++i) {
        struct intent_resolution *entry = &c->resolution[i];
        if (entry->route) {
            close_filter(&entry->route->query);
            close_filter(&entry->route->launch);
            close_filter(&entry->route->delivery);
            free(entry->route);
        }
        if (entry->query)
            AParcel_delete(entry->query);
        if (entry->single)
            AParcel_delete(entry->single);
        if (entry->list)
            AParcel_delete(entry->list);
    }
    if (c->packages)
        AParcel_delete(c->packages);
    if (c->applications)
        AParcel_delete(c->applications);
    if (c->storage)
        AParcel_delete(c->storage);
    if (c->volume)
        AParcel_delete(c->volume);
    if (c->battery)
        AParcel_delete(c->battery);
    if (c->features)
        AParcel_delete(c->features);
    if (c->source)
        AParcel_delete(c->source);
    for (int i = 0; i < MAX_SIGNING_CERTS; ++i) {
        free(c->signer[i].raw.data);
        free(c->signer[i].digest.data);
    }
    for (int i = 0; i < c->permission_count; ++i)
        if (c->permissions[i].info)
            AParcel_delete(c->permissions[i].info);
    free(c->permissions);
    for (int i = 0; i < c->service_count; ++i)
        if (c->services[i].info)
            AParcel_delete(c->services[i].info);
    free(c->services);
    for (int i = 0; i < c->local_service_count; ++i)
        close_filter(&c->local_services[i].filter);
    free(c->local_services);
    if (c->compatibility)
        AParcel_delete(c->compatibility);
}

static void discard_pending(struct package *pkg) {
    if (pkg->pending)
        AParcel_delete(pkg->pending);
    pkg->pending = NULL;
    pkg->pending_pid = 0;
    pkg->pending_total = pkg->pending_parts = 0;
}

void package_close(struct package *pkg) {
    discard_pending(pkg);
    close_catalog(&pkg->catalog);
    close_tasks(&pkg->tasks);
    if (pkg->devices.keyboard)
        AParcel_delete(pkg->devices.keyboard);
    if (pkg->devices.touch)
        AParcel_delete(pkg->devices.touch);
    for (int32_t i = 0; i < pkg->provider_count; ++i)
        if (pkg->providers[i].info)
            AParcel_delete(pkg->providers[i].info);
    free(pkg->providers);
    if (pkg->tick)
        AParcel_delete(pkg->tick);
    if (pkg->splits)
        AParcel_delete(pkg->splits);
    if (pkg->application)
        AParcel_delete(pkg->application);
    if (pkg->activity)
        AParcel_delete(pkg->activity);
    if (pkg->info)
        AParcel_delete(pkg->info);
    if (pkg->bind)
        AParcel_delete(pkg->bind);
    if (pkg->settings)
        AParcel_delete(pkg->settings);
    if (pkg->scale)
        AParcel_delete(pkg->scale);
    if (pkg->preview)
        AParcel_delete(pkg->preview);
    if (pkg->instrumentation)
        AParcel_delete(pkg->instrumentation);
    if (pkg->display)
        AParcel_delete(pkg->display);
    if (pkg->insets)
        AParcel_delete(pkg->insets);
    if (pkg->size)
        AParcel_delete(pkg->size);
    if (pkg->stable)
        AParcel_delete(pkg->stable);
    if (pkg->launch)
        AParcel_delete(pkg->launch);
    if (pkg->pause)
        AParcel_delete(pkg->pause);
    if (pkg->stop)
        AParcel_delete(pkg->stop);
    if (pkg->destroy)
        AParcel_delete(pkg->destroy);
    *pkg = (struct package){0};
}

static bool take_item(const AParcel *in, AParcel **item) {
    int32_t length;
    if (!OK(AParcel_readInt32(in, &length)) || length < 4 || length > 262144 || (length & 3))
        return false;
    int32_t at = AParcel_getDataPosition(in);
    if (at < 0 || length > AParcel_getDataSize(in) - at)
        return false;
    *item = AParcel_create();
    // appendFrom duplicates descriptor ownership before the caller exits.
    return *item && OK(AParcel_appendFrom(in, *item, at, length)) &&
           OK(AParcel_setDataPosition(in, at + length));
}

static bool allocate_certificate(void *opaque, int32_t length, int8_t **buffer) {
    struct certificate *cert = opaque;
    if (length < 1 || length > 16384)
        return false;
    cert->size = length;
    cert->data = malloc((size_t)length);
    *buffer = cert->data;
    return cert->data != NULL;
}

static bool take_named_items(const AParcel *in, int32_t limit, struct named_item **items, int32_t *length) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > limit)
        return false;
    if (!count)
        return true;
    *items = calloc((size_t)count, sizeof(**items));
    if (!*items)
        return false;
    *length = count;
    for (int32_t i = 0; i < count; ++i) {
        struct string name;
        if (!read_string(in, &name) || !take_item(in, &(*items)[i].info))
            return false;
        memcpy((*items)[i].name, name.text, name.length);
    }
    return true;
}

static bool take_filter(struct task_filter *f, const AParcel *in);

static bool take_local_services(struct session_catalog *c, const AParcel *in, bool screen) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > c->service_count)
        return false;
    if (!count)
        return true;
    if (!screen || !take_item(in, &c->compatibility))
        return false;
    c->local_services = calloc((size_t)count, sizeof(*c->local_services));
    if (!c->local_services)
        return false;
    c->local_service_count = count;
    int32_t previous = -1;
    for (int i = 0; i < count; ++i) {
        int32_t index;
        struct service_target *service = &c->local_services[i];
        if (!OK(AParcel_readInt32(in, &index)) || index <= previous || index >= c->service_count ||
            !take_filter(&service->filter, in))
            return false;
        previous = index;
        service->installed = &c->services[index];
    }
    return true;
}

static int component_index(const struct session_catalog *c, const char *component) {
    for (int i = 0; i < c->component_count; ++i)
        if (!strcmp(component, c->components[i].name))
            return i;
    return -1;
}

static bool disabled(const struct session_catalog *c, const char *component) {
    int index = component_index(c, component);
    return index >= 0 && c->components[index].state == 2;
}

static bool take_components(struct session_catalog *c, const AParcel *in) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 1 || count > 512)
        return false;
    c->components = calloc((size_t)count, sizeof(*c->components));
    if (!c->components)
        return false;
    for (int i = 0; i < count; ++i) {
        struct string name;
        if (!read_string(in, &name) || component_index(c, name.text) >= 0)
            return false;
        memcpy(c->components[i].name, name.text, (size_t)name.length);
        ++c->component_count;
    }
    return true;
}

static bool take_widgets(struct session_catalog *c, const AParcel *in, bool screen) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > (screen ? 64 : 0))
        return false;
    if (!count)
        return true;
    c->widgets = calloc((size_t)count, sizeof(*c->widgets));
    if (!c->widgets)
        return false;
    c->widget_count = count;
    for (int i = 0; i < count; ++i) {
        struct widget_metadata *entry = &c->widgets[i];
        struct string name;
        int index;
        if (!read_string(in, &name) || (index = component_index(c, name.text)) < 0 ||
            !OK(AParcel_readInt32(in, &entry->count)) || entry->count < 1 || entry->count > 32)
            return false;
        entry->component = &c->components[index];
        for (int k = 0; k < i; ++k)
            if (c->widgets[k].component == entry->component)
                return false;
        entry->keys = calloc((size_t)entry->count, sizeof(*entry->keys));
        if (!entry->keys)
            return false;
        for (int k = 0; k < entry->count; ++k) {
            if (!read_string(in, &name) || (!k && strcmp(name.text, "android.appwidget.provider")))
                return false;
            for (int j = 0; j < k; ++j)
                if (!strcmp(name.text, entry->keys[j]))
                    return false;
            memcpy(entry->keys[k], name.text, (size_t)name.length);
        }
    }
    return true;
}

static bool take_receivers(struct session_catalog *c, const AParcel *in, bool screen) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > 64)
        return false;
    if (count == 0)
        return true;
    if (!screen || !take_item(in, &c->receiver_compatibility))
        return false;
    c->receivers = calloc((size_t)count, sizeof(*c->receivers));
    if (!c->receivers)
        return false;
    c->receiver_count = count;
    for (int i = 0; i < count; ++i) {
        struct manifest_receiver *entry = &c->receivers[i];
        struct string name;
        int index;
        if (!read_string(in, &name) || (index = component_index(c, name.text)) < 0 ||
            !take_item(in, &entry->info) || !take_filter(&entry->filter, in))
            return false;
        entry->component = &c->components[index];
        entry->compatibility = c->receiver_compatibility;
        for (int j = 0; j < i; ++j)
            if (entry->component == c->receivers[j].component)
                return false;
    }
    return true;
}

static bool take_network_item(const AParcel *in, AParcel **item) {
    return take_item(in, item) && AParcel_getDataSize(*item) <= 4096 &&
           OK(AParcel_setDataPosition(*item, 0)) && integer(*item, 1);
}

static bool take_network_template(const AParcel *in, AParcel **item, int32_t *at) {
    return OK(AParcel_readInt32(in, at)) && *at >= 4 && !(*at & 3) && take_network_item(in, item) &&
           *at <= AParcel_getDataSize(*item) - 4 && OK(AParcel_setDataPosition(*item, *at)) &&
           integer(*item, 1);
}

static bool take_network(struct session_catalog *c, const AParcel *in, bool screen) {
    if (!OK(AParcel_readInt32(in, &c->track_default)) || c->track_default <= 0 ||
        !take_network_template(in, &c->network_request, &c->request_id_at) ||
        !OK(AParcel_readInt32(in, &c->network_id)))
        return false;
    if (!c->network_id)
        return true;
    // One virtual network. The immutable kernel route table remains the
    // authority for every socket, independent of these display records.
    return screen && c->loopback && !c->contact_grants && !c->media_grants && c->network_id == 100 &&
           OK(AParcel_readInt32(in, &c->network_type)) && c->network_type == 18 &&
           take_network_item(in, &c->network) && AParcel_getDataSize(c->network) == 12 &&
           integer(c->network, c->network_id) && integer(c->network, 0) &&
           take_network_item(in, &c->network_info) &&
           take_network_item(in, &c->capabilities) && take_network_item(in, &c->link_properties) &&
           take_network_template(in, &c->available_message, &c->available_id_at);
}

static bool take_catalog(struct session_catalog *c, const AParcel *in, bool screen) {
    struct string name;
    int32_t granted;
    if (!take_item(in, &c->storage) || !take_item(in, &c->volume) || !take_item(in, &c->battery) ||
        !take_filter(&c->broadcast[0], in) || !take_filter(&c->broadcast[1], in) ||
        !take_item(in, &c->empty_accounts) || !OK(AParcel_readBool(in, &c->sync_settings)) ||
        !OK(AParcel_readBool(in, &c->sync_stats)) || !OK(AParcel_readBool(in, &c->loopback)) ||
        !OK(AParcel_readBool(in, &c->notifications)) || (c->notifications && !screen) ||
        !OK(AParcel_readInt32(in, &c->media_grants)) ||
        (c->media_grants && (!screen || (c->media_grants & ~7) ||
                              ((c->media_grants & 4) && !(c->media_grants & 1)))) ||
        !OK(AParcel_readInt32(in, &c->contact_grants)) ||
        (c->contact_grants && (!screen || !(c->contact_grants & CONTACTS_READ) ||
                               (c->contact_grants & ~7) || !take_item(in, &c->contacts))) ||
        !take_components(c, in) ||
        !take_widgets(c, in, screen) || !OK(AParcel_readBool(in, &c->wake_lock)) ||
        !take_named_items(in, 64, &c->services, &c->service_count) || !take_local_services(c, in, screen) ||
        !take_receivers(c, in, screen))
        return false;
    if (!OK(AParcel_readInt32(in, &granted)) || (granted != 0 && granted != 1))
        return false;
    c->network_state = granted == 1;
    if (granted && !take_network(c, in, screen)) {
        printf("APK_CATALOG_REJECTED field=network at=%d\n", AParcel_getDataPosition(in));
        return false;
    }
    if (!OK(AParcel_readInt32(in, &c->resolution_count)) || c->resolution_count < 1 ||
        c->resolution_count > MAX_RESOLUTIONS)
        return false;
    int routes = 0;
    for (int32_t i = 0; i < c->resolution_count; ++i) {
        struct intent_resolution *entry = &c->resolution[i];
        if (!OK(AParcel_readInt32(in, &entry->kind)) || entry->kind < RES_ACTIVITY ||
            entry->kind > RES_ACTION || !read_string(in, &name) ||
            (entry->component_index = component_index(c, name.text)) < 0 ||
            !OK(AParcel_readInt32(in, &entry->matches_default)) ||
            (entry->matches_default != 0 && entry->matches_default != 1))
            return false;
        if (entry->kind == RES_ACTION) {
            if (++routes > MAX_ACTIVITY_ROUTES || !entry->matches_default)
                return false;
            entry->kind = RES_ACTIVITY;
            entry->route = calloc(1, sizeof(*entry->route));
            if (!entry->route || !take_filter(&entry->route->query, in))
                return false;
        } else if (!take_item(in, &entry->query)) {
            return false;
        }
        if (((entry->kind == RES_ACTIVITY || entry->kind == RES_SERVICE) &&
             !take_item(in, &entry->single)) || !take_item(in, &entry->list))
            return false;
        if (entry->route && (!take_filter(&entry->route->launch, in) ||
                             !take_filter(&entry->route->delivery, in)))
            return false;
    }
    if (!take_item(in, &c->packages) || !take_item(in, &c->applications) || !take_item(in, &c->source) ||
        !take_item(in, &c->features) || !OK(AParcel_readInt32(in, &c->feature_count)) ||
        c->feature_count < 0 || c->feature_count > MAX_DEVICE_FEATURES || screen != (c->feature_count > 0))
        return false;
    for (int32_t i = 0; i < c->feature_count; ++i) {
        if (!read_string(in, &name) || (size_t)name.length > sizeof(c->feature[i].name) ||
            !OK(AParcel_readInt32(in, &c->feature[i].version)) || c->feature[i].version < 0)
            return false;
        memcpy(c->feature[i].name, name.text, name.length);
    }
    if (!OK(AParcel_readInt32(in, &c->cert_count)) || c->cert_count < 1 ||
        c->cert_count > MAX_SIGNING_CERTS)
        return false;
    for (int32_t i = 0; i < c->cert_count; ++i) {
        if (!OK(AParcel_readByteArray(in, &c->signer[i].raw, allocate_certificate)) ||
            !OK(AParcel_readByteArray(in, &c->signer[i].digest, allocate_certificate)) ||
            c->signer[i].digest.size != 32)
            return false;
    }
    return take_named_items(in, MAX_PERMISSION_INFO, &c->permissions, &c->permission_count);
}

static bool has_feature(const struct session_catalog *c, const char *name, int32_t version) {
    for (int32_t i = 0; i < c->feature_count; ++i)
        if (!strcmp(c->feature[i].name, name))
            return c->feature[i].version >= version;
    return false;
}

static bool has_signer(const struct session_catalog *c, const struct certificate *input, int32_t format) {
    if (format != 0 && format != 1)
        return false;
    for (int32_t i = 0; i < c->cert_count; ++i) {
        const struct certificate *cert = format ? &c->signer[i].digest : &c->signer[i].raw;
        if (input->size == cert->size && !memcmp(input->data, cert->data, cert->size))
            return true;
    }
    return false;
}

static bool take_devices(struct input_devices *d, const AParcel *in) {
    int32_t count, previous = 0;
    if (!take_item(in, &d->keyboard) || !take_item(in, &d->touch) || !OK(AParcel_readInt32(in, &count)) ||
        count < 1 || count > 128)
        return false;
    for (int32_t i = 0; i < count; i++) {
        int32_t code;
        if (!OK(AParcel_readInt32(in, &code)) || code <= previous || code >= (int32_t)sizeof(d->keys))
            return false;
        d->keys[code] = true;
        previous = code;
    }
    return true;
}

static bool take_template(const AParcel *in, struct task_template *step, int32_t count) {
    step->slots = count;
    for (int32_t i = 0; i < count; ++i) {
        int32_t at;
        if (!OK(AParcel_readInt32(in, &at)) || at < 8 || (at & 3) || (i > 0 && at <= step->token_at[i - 1]))
            return false;
        step->token_at[i] = at;
    }
    return true;
}

static bool take_step(const AParcel *in, struct task_template *step, int32_t count) {
    if (count < 1 || count > 3 || !take_template(in, step, count))
        return false;
    // Launch, new Intent and result templates have a variable-length field between
    // the first two tokens. Single lifecycle steps have only one token.
    if (count > 1 && (!OK(AParcel_readInt32(in, &step->field_at)) || step->field_at <= step->token_at[0] ||
                      (step->field_at & 3) || step->field_at >= step->token_at[1]))
        return false;
    return take_item(in, &step->data) && step->token_at[count - 1] < AParcel_getDataSize(step->data);
}

static bool take_filter(struct task_filter *f, const AParcel *in) {
    return take_item(in, &f->plain) && take_item(in, &f->sample) &&
           OK(AParcel_readInt32(in, &f->extra_at)) && OK(AParcel_readInt32(in, &f->extra_length)) &&
           f->extra_at >= 4 && !(f->extra_at & 3) && f->extra_length >= 16 && !(f->extra_length & 3) &&
           f->extra_at <= AParcel_getDataSize(f->sample) - f->extra_length;
}

// Resolution metadata cannot authorize a task. Link it to an independently
// admitted destination in the verified package, before publishing the catalog.
static bool link_routes(struct package *pkg) {
    struct session_catalog *c = &pkg->catalog;
    for (int i = 0; i < c->resolution_count; ++i) {
        struct intent_resolution *entry = &c->resolution[i];
        if (!entry->route)
            continue;
        const char *name = c->components[entry->component_index].name;
        for (int j = 0; j < pkg->tasks.count; ++j) {
            struct task_target *target = &pkg->tasks.targets[j];
            if (!strcmp(target->name, name)) {
                entry->route->target = target;
                break;
            }
        }
        if (!entry->route->target)
            return false;
    }
    return true;
}

static bool take_tasks(struct task_catalog *tasks, const AParcel *in) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > MAX_TASK_TARGETS)
        return false;
    if (!take_step(in, &tasks->cover, 1) || !take_step(in, &tasks->stop, 1) ||
        !take_step(in, &tasks->resume, 1))
        return false;
    if (count == 0)
        return true;
    if (!take_step(in, &tasks->child_pause, 1) ||
        !take_step(in, &tasks->child_stop, 1) || !take_step(in, &tasks->child_destroy, 1) ||
        !take_step(in, &tasks->delivery, 2) || !take_filter(&tasks->reply, in) ||
        !take_item(in, &tasks->placeholder) || !take_step(in, &tasks->new_intent, 2))
        return false;
    int32_t accepts;
    if (!OK(AParcel_readInt32(in, &accepts)) || (accepts & ~SHARE_ALL))
        return false;
    if (accepts) {
        if (!take_item(in, &tasks->share_placeholder) || !take_step(in, &tasks->share, 2) ||
            ((accepts & 1) && !take_filter(&tasks->share_filter, in)))
            return false;
        for (int i = 0; i < SHARE_FILE_TYPES; i++)
            if ((accepts & (2 << i)) && !take_item(in, &tasks->share_files[i]))
                return false;
        tasks->share_types = accepts;
        tasks->share.intent_prefix = tasks->share_placeholder;
    }
    if (!take_filter(&tasks->entry, in))
        return false;
    tasks->new_intent.intent_prefix = tasks->placeholder;
    tasks->targets = calloc((size_t)count, sizeof(*tasks->targets));
    if (!tasks->targets)
        return false;
    tasks->count = count;
    for (int32_t i = 0; i < count; ++i) {
        struct task_target *target = &tasks->targets[i];
        struct string name;
        int32_t mode;
        if (!read_string(in, &name) || !OK(AParcel_readInt32(in, &mode)) || (mode != 0 && mode != 1) ||
            !take_item(in, &target->info) || !take_filter(&target->single_top, in) ||
            !take_filter(&target->filter, in) || !take_step(in, &target->launch, 3))
            return false;
        target->reuse_top = mode == 1;
        target->launch.intent_prefix = target->filter.plain;
        for (int32_t j = 0; j < i; ++j)
            if (!strcmp(tasks->targets[j].name, name.text))
                return false;
        memcpy(target->name, name.text, name.length);
    }
    return true;
}

// Only the parser may send this directory. Never use the app's later
// publishContentProviders arguments as a source of package metadata.
static bool take_providers(struct package *pkg, const AParcel *in) {
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count < 0 || count > MAX_LOCAL_PROVIDERS)
        return false;
    if (!count)
        return true;
    pkg->providers = calloc((size_t)count, sizeof(*pkg->providers));
    if (!pkg->providers)
        return false;
    pkg->provider_count = count;
    for (int32_t i = 0; i < count; ++i) {
        struct local_provider *provider = &pkg->providers[i];
        struct string name, authorities;
        if (!read_string(in, &name) || !read_string(in, &authorities) || !take_item(in, &provider->info))
            return false;
        memcpy(provider->component, name.text, name.length);
        memcpy(provider->authorities, authorities.text, authorities.length);
    }
    return true;
}

static bool has_authority(const struct local_provider *provider, const char *authority) {
    size_t width = strlen(authority);
    const char *start = provider->authorities;
    while (*start) {
        size_t n = strcspn(start, ";");
        if (n == width && !memcmp(start, authority, width))
            return true;
        if (!start[n])
            break;
        start += n + 1;
    }
    return false;
}

bool package_has_authority(const struct package *pkg, const char *authority) {
    for (int32_t i = 0; i < pkg->provider_count; ++i)
        if (has_authority(&pkg->providers[i], authority))
            return true;
    return false;
}

static binder_status_t register_package(struct package *pkg, uint32_t pid, uint64_t expected_uid,
                                        const AParcel *in, AParcel *out) {
    int32_t protocol, uid, target;
    int64_t version;
    if (!OK(AParcel_readInt32(in, &protocol)) || protocol != HANDOFF_VERSION || !matches(in, pkg->name) ||
        !matches(in, pkg->launcher) || !matches(in, pkg->digest) || !OK(AParcel_readInt32(in, &uid)) ||
        uid != (int32_t)expected_uid || !OK(AParcel_readInt32(in, &target)) || target != pkg->target ||
        !OK(AParcel_readInt64(in, &version)) || version != pkg->version)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    struct package next = {0};
    if (!take_item(in, &next.application) || !take_item(in, &next.info) || !take_item(in, &next.activity) ||
        !take_catalog(&next.catalog, in, pkg->screen) || !take_item(in, &next.tick) ||
        !take_providers(&next, in) || !take_item(in, &next.bind) ||
        (pkg->screen && (!take_item(in, &next.instrumentation) || !take_item(in, &next.preview) ||
                         !take_devices(&next.devices, in))) ||
        (pkg->launch_activity &&
         (!take_item(in, &next.display) || !take_item(in, &next.insets) || !take_item(in, &next.size) ||
          !take_item(in, &next.stable) || !take_item(in, &next.settings) || !take_item(in, &next.scale) ||
          !take_item(in, &next.launch))) ||
        (pkg->screen && (!take_item(in, &next.pause) || !take_item(in, &next.stop) ||
                         !take_item(in, &next.destroy) || !take_tasks(&next.tasks, in) ||
                         !link_routes(&next))) ||
        !END(in)) {
        package_close(&next);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    pkg->application = next.application;
    pkg->info = next.info;
    pkg->catalog = next.catalog;
    pkg->tick = next.tick;
    pkg->activity = next.activity;
    pkg->providers = next.providers;
    pkg->provider_count = next.provider_count;
    pkg->bind = next.bind;
    pkg->instrumentation = next.instrumentation;
    pkg->preview = next.preview;
    pkg->devices = next.devices;
    pkg->launch = next.launch;
    pkg->pause = next.pause;
    pkg->stop = next.stop;
    pkg->destroy = next.destroy;
    pkg->tasks = next.tasks;
    pkg->display = next.display;
    pkg->insets = next.insets;
    pkg->size = next.size;
    pkg->stable = next.stable;
    pkg->settings = next.settings;
    pkg->scale = next.scale;
    printf("APK_REGISTERED pid=%u package=%s launcher=%s target=%d version=%" PRId64
           " uid=%d sha256=%s providers=%d\n",
           pid, pkg->name, pkg->launcher, target, version, uid, pkg->digest, pkg->provider_count);
    return platform_status(out, EX_NONE);
}

// Keep partial handoffs private. appendFrom acquires the embedded objects
// before the sender's transaction is released, including the feature cache FD.
static bool append_part(struct package *pkg, uint32_t pid, const AParcel *in) {
    const int32_t limit = 512 * 1024;
    int32_t protocol, total, offset;
    if (!OK(AParcel_readInt32(in, &protocol)) || protocol != HANDOFF_VERSION || !OK(AParcel_readInt32(in, &total)) ||
        total < 4 || total > 4 * limit || (total & 3) || !OK(AParcel_readInt32(in, &offset)) ||
        offset < 0 || offset >= total || (offset & 3) || pkg->pending_parts >= 8)
        return false;
    int32_t at = AParcel_getDataPosition(in);
    if (at < 0 || at >= AParcel_getDataSize(in))
        return false;
    int32_t bytes = AParcel_getDataSize(in) - at;
    if (bytes > limit || bytes > total - offset || (bytes & 3))
        return false;
    if (!pkg->pending) {
        if (offset || !(pkg->pending = AParcel_create()))
            return false;
        pkg->pending_pid = pid;
        pkg->pending_total = total;
    }
    if (pid != pkg->pending_pid || total != pkg->pending_total ||
        offset != AParcel_getDataSize(pkg->pending) ||
        !OK(AParcel_appendFrom(in, pkg->pending, at, bytes)) ||
        AParcel_getDataSize(pkg->pending) != offset + bytes)
        return false;
    ++pkg->pending_parts;
    return true;
}

binder_status_t package_publish(struct package *pkg, uint32_t pid, bool multipart, const AParcel *in,
                                AParcel *out) {
    uint64_t state[5];
    if (pkg->bind || bndroid_app_snapshot(state) != 0 || state[0] != 1 || (!multipart && pkg->pending)) {
        discard_pending(pkg);
        return platform_status(out, EX_ILLEGAL_STATE);
    }
    if (!multipart)
        return register_package(pkg, pid, state[2], in, out);
    if (!append_part(pkg, pid, in)) {
        discard_pending(pkg);
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    if (AParcel_getDataSize(pkg->pending) < pkg->pending_total)
        return platform_status(out, EX_NONE);
    binder_status_t status;
    if (OK(AParcel_setDataPosition(pkg->pending, 0))) {
        printf("APK_PACKAGE_ASSEMBLED pid=%u parts=%d bytes=%d\n", pid, pkg->pending_parts,
               pkg->pending_total);
        status = register_package(pkg, pid, state[2], pkg->pending, out);
    } else {
        status = platform_status(out, EX_ILLEGAL_STATE);
    }
    discard_pending(pkg);
    return status;
}

binder_status_t package_bind(struct package *pkg, AIBinder *thread, int64_t elapsed, int64_t uptime) {
    AParcel *request = NULL, *reply = NULL;
    binder_status_t result = AIBinder_prepareTransaction(thread, &request);
    if (OK(result))
        result = append(pkg->bind, request);
    if (OK(result))
        result = AParcel_writeInt64(request, elapsed);
    if (OK(result))
        result = AParcel_writeInt64(request, uptime);
    if (OK(result))
        result = AIBinder_transact(thread, APPLICATION_BIND, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    if (OK(result)) {
        AParcel_delete(pkg->bind);
        pkg->bind = NULL;
    }
    return result;
}

static binder_status_t package_replay(const AParcel *item, AIBinder *thread) {
    if (!item)
        return STATUS_BAD_VALUE;
    AParcel *request = NULL, *reply = NULL;
    binder_status_t result = AIBinder_prepareTransaction(thread, &request);
    if (OK(result))
        result = append(item, request);
    if (OK(result))
        result = AIBinder_transact(thread, APPLICATION_TRANSACTION, &request, &reply, FLAG_ONEWAY);
    if (request)
        AParcel_delete(request);
    if (reply)
        AParcel_delete(reply);
    return result;
}

binder_status_t package_schedule(AParcel **item, AIBinder *thread) {
    binder_status_t result = package_replay(*item, thread);
    if (OK(result)) {
        AParcel_delete(*item);
        *item = NULL;
    }
    return result;
}

binder_status_t package_report_optimization(AIBinder *application, const AParcel *in) {
    AIBinder *thread = NULL;
    TRY(AParcel_readStrongBinder(in, &thread));
    bool valid = thread && thread == application;
    if (thread)
        AIBinder_decStrong(thread);
    if (!valid)
        return STATUS_PERMISSION_DENIED;
    struct string filter, reason;
    if (!read_string(in, &filter) || !read_string(in, &reason) || !END(in))
        return STATUS_BAD_VALUE;
    // These labels are untrusted. Keep diagnostic output on a single line.
    const char *accepted = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-+.";
    if (strspn(filter.text, accepted) != strlen(filter.text) ||
        strspn(reason.text, accepted) != strlen(reason.text))
        return STATUS_BAD_VALUE;
    printf("APK_OPTIMIZATION filter=%s reason=%s\n", filter.text, reason.text);
    return STATUS_OK;
}

bool package_application_thread(AIBinder *app, const AParcel *in) {
    AIBinder *caller = NULL;
    bool valid = app && OK(AParcel_readStrongBinder(in, &caller)) && caller && !AIBinder_lt(app, caller) &&
                 !AIBinder_lt(caller, app);
    if (caller)
        AIBinder_decStrong(caller);
    return valid;
}

// A typed ContentProviderHolder starts with the presence flag followed
// by a flat ProviderInfo. This is the same encoding as the typed item
// from the trusted parser. Isolate it before marshalling so a substituted
// Binder or descriptor cannot be interpreted as plain metadata.
static bool flat_item_matches(const AParcel *in, AParcel *installed) {
    int32_t length = AParcel_getDataSize(installed);
    int32_t at = AParcel_getDataPosition(in);
    if (at < 0 || length <= 4 || length > AParcel_getDataSize(in) - at)
        return false;
    AParcel *item = AParcel_create();
    uint8_t *bytes = malloc((size_t)length * 2);
    bool valid = item && bytes && OK(AParcel_appendFrom(in, item, at, length)) &&
                 OK(AParcel_marshal(installed, bytes, 0, length)) &&
                 OK(AParcel_marshal(item, bytes + length, 0, length)) &&
                 !memcmp(bytes, bytes + length, length) && OK(AParcel_setDataPosition(in, at + length));
    if (item)
        AParcel_delete(item);
    free(bytes);
    return valid;
}

static bool same_binder(const AParcel *in, AIBinder *expected) {
    AIBinder *actual = NULL;
    bool same = OK(AParcel_readStrongBinder(in, &actual)) && actual && !AIBinder_lt(expected, actual) &&
                !AIBinder_lt(actual, expected);
    if (actual)
        AIBinder_decStrong(actual);
    return same;
}

// At startup the only supported Parcelable is the verified entry
// Intent. Android 16 also writes a creator-token directory for nested
// keys. Accept one ordinary extra, no creator binder, no arrays or lists.
// Each accepted field is either emitted by the trusted parser or checked
// against the object-free Bundle. Never forward foreign Binder objects.
static bool startup_intent(const struct task_filter *filter, const struct task_filter *entry,
                           const AParcel *in, AParcel **output) {
    int32_t start = AParcel_getDataPosition(in), before = filter->extra_at;
    int32_t n = AParcel_getDataSize(entry->sample), size = AParcel_getDataSize(filter->sample);
    int32_t map = 0, available = AParcel_getDataSize(in) - start;
    if (start < 0 || before > available - 4 || before > 16384 || n > 16384 ||
        !OK(AParcel_setDataPosition(in, start + before)))
        return false;
    bool success = false;
    int stage = 0;
    AParcel *body = NULL;
    AIBinder *creator = NULL;
    uint8_t *bytes = NULL;
    if (!OK(AParcel_readInt32(in, &map)) || map <= 0 || map > 16384 - 12 || (map & 3) ||
        map + 12 > available - before)
        goto done;
    int32_t extra = map + 12, total = before + extra;
    bytes = malloc((size_t)total + before + n);
    uint8_t key[128];
    if (!bytes || !flat_bytes(in, start, total, bytes) ||
        !flat_bytes(filter->sample, 0, before, bytes + total) || memcmp(bytes, bytes + total, before) ||
        !flat_bytes(entry->sample, 0, n, bytes + total + before))
        goto done;
    stage = 1;
    size_t length = bndroid_startup_extra(bytes + before, (size_t)extra, bytes + total + before, (size_t)n,
                                          (size_t)entry->extra_at,
                                          (size_t)(entry->extra_at + entry->extra_length), key);
    if (!length || length > sizeof(key) || !OK(AParcel_setDataPosition(in, start + total)) ||
        !integer(in, 0)) // no original Intent
        goto done;
    stage = 2;
    int32_t suffix = size - before - filter->extra_length;
    if (suffix == 8) {
        // With preventIntentRedirect, the second word is followed by
        // the single-key directory and a null creator token.
        if (!integer(in, 1) || !OK(AParcel_readStrongBinder(in, &creator)) || creator || !integer(in, 1) ||
            !integer(in, 1) || !integer(in, (int32_t)length))
            goto done;
        uint8_t word[132] = {0}, expected[132] = {0};
        memcpy(expected, key, length);
        int32_t offset = AParcel_getDataPosition(in), padded = (int32_t)((length + 4) & ~(size_t)3);
        if (!flat_bytes(in, offset, padded, word) || memcmp(expected, word, (size_t)padded) ||
            !OK(AParcel_setDataPosition(in, offset + padded)) || !integer(in, 0))
            goto done;
    } else if (suffix != 4) {
        goto done;
    }
    stage = 3;
    int32_t end = AParcel_getDataPosition(in);
    body = AParcel_create();
    if (!body || !OK(AParcel_appendFrom(in, body, start, end - start)))
        goto done;
    // Ensure the entire range, including the null token and directory,
    // can be marshalled without any object table entries.
    int32_t tail = end - start - total;
    uint8_t tail_bytes[256];
    if (tail < 4 || (size_t)tail > sizeof(tail_bytes) || !flat_bytes(in, start + total, tail, tail_bytes))
        goto done;
    *output = body;
    success = true;
done:
    if (creator)
        AIBinder_decStrong(creator);
    free(bytes);
    if (!success) {
        if (stage)
            printf("APK_STARTUP_EXTRA_REJECTED step=%d\n", stage);
        if (body)
            AParcel_delete(body);
        AParcel_setDataPosition(in, start);
    }
    return success;
}

// When resolving a package-directed action, retain only validated scalar
// extras. Android supplies the entire destination Intent around that slot.
// A query has no output and can never forward its arguments to the target.
static bool match_intent(const struct task_filter *filter, const AParcel *in,
                         const struct task_filter *delivery, AParcel **output) {
    int32_t start = AParcel_getDataPosition(in);
    if (flat_item_matches(in, filter->plain)) {
        if (!output)
            return true;
        AParcel *copy = AParcel_create();
        if (copy && OK(append(delivery->plain, copy))) {
            *output = copy;
            return true;
        }
        if (copy)
            AParcel_delete(copy);
        AParcel_setDataPosition(in, start);
        return false;
    }

    // Only the Bundle slot can differ from the verified Intent template.
    // Read a bounded extent first, then compare both sides of that slot.
    int32_t size = AParcel_getDataSize(filter->sample), before = filter->extra_at;
    int32_t after = size - before - filter->extra_length, map = 0;
    if (start < 0 || before > AParcel_getDataSize(in) - start - 4 ||
        !OK(AParcel_setDataPosition(in, start + before)))
        return false;
    bool valid = OK(AParcel_readInt32(in, &map)) && map > 0 && map <= 16384 - 12 && !(map & 3);
    if (!OK(AParcel_setDataPosition(in, start)) || !valid)
        return false;
    int32_t extra = map + 12, length = before + extra + after;
    if (length > AParcel_getDataSize(in) - start)
        return false;
    uint8_t *sample = malloc((size_t)size + length);
    if (!sample)
        return false;
    uint8_t *data = sample + size;
    valid = OK(AParcel_marshal(filter->sample, sample, 0, size)) &&
            flat_bytes(in, start, length, data) && !memcmp(data, sample, before) &&
            !memcmp(data + before + extra, sample + size - after, after) &&
            bndroid_app_extras(data + before, (size_t)extra);
    AParcel *item = NULL;
    if (valid && output) {
        item = AParcel_create();
        if (filter == delivery) {
            valid = item && OK(AParcel_unmarshal(item, data, (size_t)length));
        } else {
            int32_t end = delivery->extra_at + delivery->extra_length;
            int32_t rest = AParcel_getDataSize(delivery->sample) - end;
            valid = item && OK(AParcel_appendFrom(delivery->sample, item, 0, delivery->extra_at)) &&
                    OK(AParcel_appendFrom(in, item, start + before, extra)) &&
                    (!rest || OK(AParcel_appendFrom(delivery->sample, item, end, rest)));
        }
    }
    free(sample);
    if (valid && OK(AParcel_setDataPosition(in, start + length))) {
        if (output)
            *output = item;
        return true;
    }
    if (item)
        AParcel_delete(item);
    return false;
}

static bool read_intent(const struct task_filter *filter, const AParcel *in, AParcel **output) {
    return match_intent(filter, in, filter, output);
}

// Typed Intent prefix in the frozen Framework. Broadcasts may carry an
// action and identifier. Explicit activities may carry validated local data.
// Flags, package, component and Bundle slot still come from the parser.
static const int32_t empty_prefix[] = {1, -1, 0, -1, -1};

static AParcel *with_prefix(AParcel *source, const uint8_t *bytes, int32_t length) {
    uint8_t header[sizeof(empty_prefix)];
    if (!flat_bytes(source, 0, sizeof(header), header) || memcmp(header, empty_prefix, sizeof(header)))
        return NULL;
    AParcel *body = AParcel_create();
    if (!body)
        return NULL;
    if (!OK(AParcel_unmarshal(body, bytes, length)) || !OK(AParcel_setDataPosition(body, length)) ||
        !OK(AParcel_appendFrom(source, body, sizeof(header),
                               AParcel_getDataSize(source) - sizeof(header)))) {
        AParcel_delete(body);
        return NULL;
    }
    return body;
}

static bool read_prefixed(const struct task_filter *base, const AParcel *in, const uint8_t *bytes,
                          int32_t length, AParcel **intent) {
    if (base->extra_at < (int32_t)sizeof(empty_prefix))
        return false;
    struct task_filter filter = {
        .plain = with_prefix(base->plain, bytes, length),
        .sample = with_prefix(base->sample, bytes, length),
        .extra_at = base->extra_at + length - (int32_t)sizeof(empty_prefix),
        .extra_length = base->extra_length,
    };
    bool valid = filter.plain && filter.sample && read_intent(&filter, in, intent);
    close_filter(&filter);
    return valid;
}

bool package_broadcast_intent(const struct package *pkg, const AParcel *in, struct broadcast_route *route,
                              AParcel **intent) {
    int32_t start = AParcel_getDataPosition(in), size, identifier;
    if (!integer(in, 1) || !OK(AParcel_readInt32(in, &size)) || (size != -1 && (size < 1 || size > 255)))
        return false;
    int32_t action_end = 8 + (size == -1 ? 0 : (size + 4) & ~3);
    if (start < 0 || start > AParcel_getDataSize(in) - action_end - 12 ||
        !OK(AParcel_setDataPosition(in, start + action_end)) || !integer(in, 0) || !integer(in, -1) ||
        !OK(AParcel_readInt32(in, &identifier)) ||
        (identifier != -1 && (identifier < 1 || identifier > 255)))
        return false;
    uint8_t bytes[sizeof(empty_prefix) + 512];
    int32_t length = action_end + 12 + (identifier == -1 ? 0 : (identifier + 4) & ~3);
    if (!flat_bytes(in, start, length, bytes) ||
        (size != -1 && !bndroid_broadcast_action(pkg->name, bytes, action_end)))
        return false;
    *route = (struct broadcast_route){0};
    if (size > 0)
        memcpy(route->action, bytes + 8, (size_t)size);
    if (identifier > 0) {
        const uint8_t *id = bytes + action_end + 12;
        for (int i = 0; i < length - action_end - 12; ++i)
            if (i < identifier ? (id[i] < 0x21 || id[i] > 0x7e) : id[i] != 0)
                return false;
        memcpy(route->identifier, id, (size_t)identifier);
    }
    // Actionless and identified Intents require an explicit receiver.
    int first = size == -1 || identifier != -1 ? 2 : 0;
    for (int i = first; i < 2 + pkg->catalog.receiver_count; ++i) {
        const struct manifest_receiver *target = i < 2 ? NULL : &pkg->catalog.receivers[i - 2];
        const struct task_filter *base = target ? &target->filter : &pkg->catalog.broadcast[i];
        if (!OK(AParcel_setDataPosition(in, start)))
            return false;
        if (read_prefixed(base, in, bytes, length, intent)) {
            route->scoped = i == 1;
            route->target = target;
            return true;
        }
    }
    return false;
}

const struct named_item *package_service_intent(const struct session_catalog *c, const AParcel *in,
                                                AParcel **intent, bool stopping) {
    for (int i = 0; i < c->local_service_count; ++i) {
        const struct service_target *target = &c->local_services[i];
        if ((stopping || !disabled(c, target->installed->name)) && read_intent(&target->filter, in, intent))
            return target->installed;
    }
    return NULL;
}

int32_t package_share_types(struct package *pkg) {
    return pkg->tasks.share.data && pkg->launcher && !disabled(&pkg->catalog, pkg->launcher)
               ? pkg->tasks.share_types : 0;
}

// The receiver's PackageStage encoded both Uri strings with Android 16's
// writeString8. Change only the fixed-width generation in those two paths.
// No sender-supplied path, object, flag or Parcel fragment is inserted.
binder_status_t package_deliver_file(struct package *pkg, AIBinder *thread, AIBinder *token,
                                     int32_t kind, int32_t generation) {
    if (kind < 2 || (kind & (kind - 1)) || !(package_share_types(pkg) & kind) || generation <= 0)
        return STATUS_BAD_VALUE;
    const AParcel *sample = pkg->tasks.share_files[__builtin_ctz((unsigned)kind) - 1];
    int32_t length = AParcel_getDataSize(sample);
    if (length <= 0 || length > 8192)
        return STATUS_BAD_VALUE;
    uint8_t *data = malloc(length);
    if (!data)
        return STATUS_NO_MEMORY;
    char number[9];
    snprintf(number, sizeof(number), "%08x", (unsigned)generation);
    int hits = 0;
    if (flat_bytes(sample, 0, length, data)) {
        for (int32_t i = 0; i + 10 <= length; i++) {
            if (memcmp(data + i, "/00000000.", 10) == 0) {
                memcpy(data + i + 1, number, 8);
                hits++;
            }
        }
    }
    AParcel *intent = AParcel_create();
    binder_status_t result = STATUS_BAD_VALUE;
    if (hits == 2 && intent && OK(AParcel_unmarshal(intent, data, length))) {
        struct task_call call = {.intent = intent, .request = -1, .reuse_top = true};
        result = package_step(&pkg->tasks.share, thread, token, token, &call);
    }
    if (intent)
        AParcel_delete(intent);
    free(data);
    return result;
}

// Replace only the Bundle field of the verified receiver's own typed Intent.
// Everything else, including the two token slots and referrer, comes from
// the PackageStage templates. The kernel validated the single string extra.
binder_status_t package_deliver_text(struct package *pkg, AIBinder *thread, AIBinder *token,
                                     const uint8_t *bytes, int32_t size) {
    if (!(package_share_types(pkg) & 1) || !bytes || size < 16 || size > 16384 || (size & 3))
        return STATUS_BAD_VALUE;
    const struct task_filter *filter = &pkg->tasks.share_filter;
    AParcel *extras = AParcel_create(), *intent = AParcel_create();
    int32_t tail = filter->extra_at + filter->extra_length;
    int32_t remaining = AParcel_getDataSize(filter->sample) - tail;
    binder_status_t status = STATUS_BAD_VALUE;
    if (intent && extras && OK(AParcel_unmarshal(extras, bytes, size)) &&
        OK(AParcel_appendFrom(filter->sample, intent, 0, filter->extra_at)) && OK(append(extras, intent)) &&
        (!remaining || OK(AParcel_appendFrom(filter->sample, intent, tail, remaining)))) {
        struct task_call call = {.intent = intent, .request = -1, .reuse_top = true};
        status = package_step(&pkg->tasks.share, thread, token, token, &call);
    }
    if (intent)
        AParcel_delete(intent);
    if (extras)
        AParcel_delete(extras);
    return status;
}

void package_release_call(struct task_call *call) {
    if (call->intent)
        AParcel_delete(call->intent);
    if (call->result)
        AParcel_delete(call->result);
    *call = (struct task_call){0};
}

// All offsets refer to the unmodified Framework template. Every token
// slot must contain the manager's root token. The recipient of both the
// result and its following resume always comes from the live task stack.
binder_status_t package_step(const struct task_template *step, AIBinder *thread, AIBinder *root,
                             AIBinder *token, const struct task_call *call) {
    if (!step || !step->data || !root || !token || step->slots < 1 || step->slots > 3)
        return STATUS_BAD_VALUE;
    if (step->slots == 3 &&
        (token == root || !call || !call->target || step != &call->target->launch || !call->intent ||
         !step->intent_prefix))
        return STATUS_BAD_VALUE;
    if (step->slots == 2) {
        if (step->intent_prefix) {
            if (!call || !call->intent || !call->reuse_top || call->request != -1 || call->nested)
                return STATUS_BAD_VALUE;
        } else if (!call || !call->result || call->request < 0)
            return STATUS_BAD_VALUE;
    }
    AParcel *body = AParcel_create();
    if (!body)
        return STATUS_NO_MEMORY;
    int32_t at = 0, length = AParcel_getDataSize(step->data), delta = 0;
    binder_status_t result = STATUS_BAD_VALUE;
    for (int32_t i = 0; i < step->slots; i++) {
        int32_t offset = step->token_at[i];
        if (offset < at || offset >= length || !OK(AParcel_setDataPosition(step->data, offset)) ||
            !same_binder(step->data, root) || !OK(AParcel_appendFrom(step->data, body, at, offset - at)) ||
            !OK(AParcel_writeStrongBinder(body, token)))
            goto done;
        at = AParcel_getDataPosition(step->data);
        if (at + delta != AParcel_getDataPosition(body))
            goto done;
        if (i == 0 && step->slots > 1) {
            int32_t field = step->field_at;
            if (field < at || !OK(AParcel_setDataPosition(step->data, field)) ||
                !OK(AParcel_appendFrom(step->data, body, at, field - at)))
                goto done;
            if (step->intent_prefix) {
                if (!flat_item_matches(step->data, step->intent_prefix) ||
                    !OK(append(call->intent, body)))
                    goto done;
            } else {
                if (!integer(step->data, 0x12567a34) || !integer(step->data, 0x234589ab) ||
                    !integer(step->data, 0) || !OK(append(call->result, body)))
                    goto done;
            }
            at = AParcel_getDataPosition(step->data);
            delta = AParcel_getDataPosition(body) - at;
        }
    }
    if (at <= length && (at == length || OK(AParcel_appendFrom(step->data, body, at, length - at))) &&
        AParcel_getDataSize(body) == length + delta)
        result = package_replay(body, thread);
done:
    AParcel_delete(body);
    return result;
}

// Android 16 writes action (String8), Uri, type and identifier inline.
// Measure only the bounded prefix here. Rust checks the complete bytes.
// These addresses carry no grant. The destination and the rest of the
// Intent still have to match the explicit same-process task template.
enum { MAX_ACTIVITY_PREFIX = 1120 };
static int32_t activity_data(const struct package *pkg, const AParcel *in, uint8_t bytes[MAX_ACTIVITY_PREFIX]) {
    int32_t start = AParcel_getDataPosition(in), action, kind, uri;
    if (start < 0 || !integer(in, 1) || !OK(AParcel_readInt32(in, &action)) ||
        (action != -1 && (action < 1 || action > 64)))
        return 0;
    int32_t end = 8 + (action == -1 ? 0 : (action + 4) & ~3);
    if (start > AParcel_getDataSize(in) - end - 16 || !OK(AParcel_setDataPosition(in, start + end)) ||
        !OK(AParcel_readInt32(in, &kind)) || (kind != 1 && kind != 3) ||
        !OK(AParcel_readInt32(in, &uri)) || uri < 1 || uri > 1024)
        return 0;
    int32_t length = end + 16 + ((uri + 4) & ~3);
    struct content_key key;
    if (length > MAX_ACTIVITY_PREFIX || !flat_bytes(in, start, length, bytes) ||
        !bndroid_activity_data(bytes, (size_t)length, &key))
        return 0;
    if ((pkg->catalog.contact_grants & CONTACTS_READ) && !strcmp(key.authority, "com.android.contacts"))
        return length;
    for (int i = 0; i < pkg->provider_count; ++i)
        if (has_authority(&pkg->providers[i], key.authority) &&
            !disabled(&pkg->catalog, pkg->providers[i].component))
            return length;
    return 0;
}

bool package_destination(struct package *pkg, AIBinder *app, AIBinder *caller, const AParcel *in,
                         bool startup, struct task_call *call) {
    int32_t tag, type, who, request, flags, profiler, options;
    if (!package_application_thread(app, in) || !matches(in, pkg->name) ||
        !OK(AParcel_readInt32(in, &tag)) || tag != -1)
        return false;
    int32_t start = AParcel_getDataPosition(in);
    uint8_t prefix[MAX_ACTIVITY_PREFIX];
    int32_t length = startup ? 0 : activity_data(pkg, in, prefix);
    int32_t direct = pkg->tasks.count;
    for (int32_t i = 0; i < direct + pkg->catalog.resolution_count; ++i) {
        const struct activity_route *route = i < direct ? NULL : pkg->catalog.resolution[i - direct].route;
        if (i >= direct && (!route || !route->target))
            continue;
        struct task_target *target = route ? route->target : &pkg->tasks.targets[i];
        if (disabled(&pkg->catalog, target->name))
            continue;
        if (!OK(AParcel_setDataPosition(in, start)))
            return false;
        AParcel *intent = NULL;
        bool nested = false, single_top = false;
        if (route) {
            if (!match_intent(&route->launch, in, &route->delivery, &intent))
                continue;
        } else if (length) {
            if (!read_prefixed(&target->filter, in, prefix, length, &intent))
                continue;
        } else if (!read_intent(&target->filter, in, &intent)) {
            if (startup) {
                if (!startup_intent(&target->filter, &pkg->tasks.entry, in, &intent))
                    continue;
                nested = true;
            } else {
                if (!read_intent(&target->single_top, in, &intent))
                    continue;
                single_top = true;
            }
        }
        if (!OK(AParcel_readInt32(in, &type)) || type != -1 || !same_binder(in, caller) ||
            !OK(AParcel_readInt32(in, &who)) || who != -1 || !OK(AParcel_readInt32(in, &request)) ||
            request < -1 || !OK(AParcel_readInt32(in, &flags)) || flags != 0 ||
            !OK(AParcel_readInt32(in, &profiler)) || profiler != 0 ||
            !OK(AParcel_readInt32(in, &options)) || options != 0 || !END(in)) {
            AParcel_delete(intent);
            return false;
        }
        if (route)
            printf("APK_ACTION_START result=%d\n", request >= 0);
        else if (length)
            printf("APK_CONTENT_START result=%d\n", request >= 0);
        *call = (struct task_call){.target = target, .request = request, .intent = intent,
                                   .nested = nested, .reuse_top = target->reuse_top || single_top};
        return true;
    }
    return false;
}

// Request and recipient come from the original start call. A child can
// choose the result code and scalar data, never the component or recipient.
// Delivery and resume share one transaction so the callback precedes resume.
bool package_result(const struct task_catalog *catalog, struct task_call *call, const AParcel *in,
                    int32_t result, int32_t present) {
    if (!call->target || call->result || (present != 0 && present != 1))
        return false;
    AParcel *data = NULL, *body = NULL;
    int32_t mode;
    bool valid = false;
    if (present && (!OK(AParcel_setDataPosition(in, AParcel_getDataPosition(in) - 4)) ||
                    !read_intent(&catalog->reply, in, &data)))
        goto done;
    if (!OK(AParcel_readInt32(in, &mode)) || mode != 0 || !END(in))
        goto done;
    if (call->request < 0) {
        valid = true;
        goto done;
    }
    body = AParcel_create();
    if (!body || !OK(AParcel_writeInt32(body, call->request)) || !OK(AParcel_writeInt32(body, result)) ||
        !OK(data ? append(data, body) : AParcel_writeInt32(body, 0)))
        goto done;
    call->result = body;
    body = NULL;
    valid = true;
done:
    if (data)
        AParcel_delete(data);
    if (body)
        AParcel_delete(body);
    return valid;
}

static bool local_holder(const AParcel *in, AParcel *info) {
    if (!flat_item_matches(in, info))
        return false;
    AIBinder *endpoint = NULL, *connection = NULL;
    int32_t no_release, local, unstable;
    bool valid = OK(AParcel_readStrongBinder(in, &endpoint)) && endpoint && AIBinder_isRemote(endpoint) &&
                 OK(AParcel_readStrongBinder(in, &connection)) && !connection &&
                 OK(AParcel_readInt32(in, &no_release)) && no_release == 1 &&
                 OK(AParcel_readInt32(in, &local)) && local == 0 && OK(AParcel_readInt32(in, &unstable)) &&
                 unstable == 0;
    // ActivityThread retains the live provider. This manager never
    // distributes the endpoint to any other process.
    if (endpoint)
        AIBinder_decStrong(endpoint);
    if (connection)
        AIBinder_decStrong(connection);
    return valid;
}

binder_status_t package_publish_providers(struct package *pkg, AIBinder *app, const AParcel *in,
                                          AParcel *out) {
    uint64_t state[5];
    if (bndroid_app_snapshot(state) != 0 || state[0] != 5 || pkg->providers_published ||
        !pkg->provider_count)
        return platform_status(out, EX_ILLEGAL_STATE);
    if (!package_application_thread(app, in))
        return platform_status(out, EX_SECURITY);
    int32_t count;
    if (!OK(AParcel_readInt32(in, &count)) || count != pkg->provider_count)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    for (int32_t i = 0; i < count; i++) {
        if (!local_holder(in, pkg->providers[i].info)) {
            fprintf(stderr, "APK_PROVIDER_MISMATCH index=%d\n", i);
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        }
    }
    if (!END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    pkg->providers_published = true;
    printf("APK_PROVIDERS_READY pid=%" PRIu64 " uid=%" PRIu64 " seq=%" PRIu64 " count=%d\n", state[1],
           state[2], state[4], count);
    return platform_status(out, EX_NONE);
}

binder_status_t package_provider(struct package *pkg, AIBinder *app, const AParcel *in, AParcel *out) {
    if (!package_application_thread(app, in) || !matches(in, pkg->name))
        return platform_status(out, EX_SECURITY);
    struct string authority;
    int32_t user;
    bool stable;
    if (!read_string(in, &authority) || !OK(AParcel_readInt32(in, &user)) ||
        !OK(AParcel_readBool(in, &stable)) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    TRY(platform_status(out, EX_NONE));
    if (!pkg->settings || user != 0 || strcmp(authority.text, "settings") != 0)
        return AParcel_writeInt32(out, 0);
    printf("APK_SETTINGS_PROVIDER user=0 stable=%d\n", stable);
    return append(pkg->settings, out);
}

binder_status_t package_setting(struct package *pkg, transaction_code_t code, const AParcel *in,
                                AParcel *out) {
    if (code != PROVIDER_CALL)
        return STATUS_UNKNOWN_TRANSACTION;
    // AttributionSourceState uses a bounded AIDL size prefix. Authority
    // comes from the real Binder caller, never from delegated attribution.
    int32_t at = AParcel_getDataPosition(in), size, pid, uid, device, extras;
    if (at < 0 || !OK(AParcel_readInt32(in, &size)) || size < 16 || (size & 3) ||
        size > AParcel_getDataSize(in) - at || !OK(AParcel_readInt32(in, &pid)) ||
        !OK(AParcel_readInt32(in, &uid)) || !OK(AParcel_readInt32(in, &device)) || device != 0 ||
        uid != (int32_t)AIBinder_getCallingUid() || (pid != -1 && pid != AIBinder_getCallingPid()) ||
        !matches(in, pkg->name) || AParcel_getDataPosition(in) > at + size ||
        !OK(AParcel_setDataPosition(in, at + size)))
        return platform_status(out, EX_SECURITY);
    struct string method, key = {0};
    if (!matches(in, "settings") || !read_string(in, &method))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    bool list = strcmp(method.text, "LIST_config") == 0;
    int32_t null_arg;
    if ((list ? !OK(AParcel_readInt32(in, &null_arg)) || null_arg != -1 : !read_string(in, &key)) ||
        !OK(AParcel_readInt32(in, &extras)))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    int32_t remaining = AParcel_getDataSize(in) - AParcel_getDataPosition(in);
    // Android 16 wraps a nonempty Bundle with a magic word and a trailing
    // hasIntent flag. Every user sees the same fixed public defaults.
    // There are no device configuration overrides to list.
    if (extras < -1 || extras > 16384 || (extras > 0 && (extras & 3)) ||
        remaining != (extras > 0 ? extras + 8 : 0))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (extras > 0) {
        int32_t magic, has_intent;
        if (!OK(AParcel_readInt32(in, &magic)) || magic != 0x4c444e42 ||
            !OK(AParcel_setDataPosition(in, AParcel_getDataPosition(in) + extras)) ||
            !OK(AParcel_readInt32(in, &has_intent)) || has_intent != 0 || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
    }
    bool global = strcmp(method.text, "GET_global") == 0, system = strcmp(method.text, "GET_system") == 0;
    if (!list && !global && !system && strcmp(method.text, "GET_secure") != 0 &&
        strcmp(method.text, "GET_config") != 0)
        return platform_status(out, EX_SECURITY);
    TRY(platform_status(out, EX_NONE));
    bool scale = (system && strcmp(key.text, "font_scale") == 0) ||
                 (global && (strcmp(key.text, "window_animation_scale") == 0 ||
                             strcmp(key.text, "transition_animation_scale") == 0 ||
                             strcmp(key.text, "animator_duration_scale") == 0));
    // ContentProviderProxy.readBundle expects the Bundle body directly.
    // Skip the typed-object presence word written by the package stage.
    if (scale)
        return AParcel_appendFrom(pkg->scale, out, 4, AParcel_getDataSize(pkg->scale) - 4);
    return AParcel_writeInt32(out, 0); // Empty Bundle for an unset key
}

static bool granted(const struct package *pkg, const char *permission) {
    int contacts = pkg->catalog.contact_grants;
    int media = pkg->catalog.media_grants;
    return (pkg->catalog.notifications && !strcmp(permission, "android.permission.POST_NOTIFICATIONS")) ||
           ((media & 1) && !strcmp(permission, "android.permission.READ_MEDIA_IMAGES")) ||
           ((media & 2) && !strcmp(permission, "android.permission.READ_MEDIA_VIDEO")) ||
           ((media & 4) && !strcmp(permission, "android.permission.ACCESS_MEDIA_LOCATION")) ||
           ((contacts & CONTACTS_READ) && !strcmp(permission, "android.permission.READ_CONTACTS")) ||
           ((contacts & CONTACTS_WRITE) && !strcmp(permission, "android.permission.WRITE_CONTACTS")) ||
           ((contacts & CONTACTS_ACCOUNTS) && !strcmp(permission, "android.permission.GET_ACCOUNTS")) ||
           (pkg->catalog.network_state && !strcmp(permission, "android.permission.ACCESS_NETWORK_STATE")) ||
           (pkg->catalog.loopback && !strcmp(permission, "android.permission.INTERNET")) ||
           (pkg->catalog.wake_lock && !strcmp(permission, "android.permission.WAKE_LOCK")) ||
           (pkg->catalog.sync_settings && !strcmp(permission, "android.permission.READ_SYNC_SETTINGS")) ||
           (pkg->catalog.sync_stats && !strcmp(permission, "android.permission.READ_SYNC_STATS"));
}

binder_status_t package_check_permission(const struct package *pkg, transaction_code_t code,
                                         const AParcel *in, AParcel *out) {
    struct string permission;
    int32_t pid, uid, device = 0;
    if (!read_string(in, &permission) || !OK(AParcel_readInt32(in, &pid)) ||
        !OK(AParcel_readInt32(in, &uid)) ||
        (code == ACTIVITY_CHECK_DEVICE && !OK(AParcel_readInt32(in, &device))) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    bool self = uid == (int32_t)AIBinder_getCallingUid() &&
                (pid == -1 || pid == (int32_t)AIBinder_getCallingPid()) && !device;
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(out, self && granted(pkg, permission.text) ? 0 : -1);
}

binder_status_t package_permissions(struct package *pkg, transaction_code_t code, const AParcel *in,
                                    AParcel *out) {
    struct string name, permission, device;
    int32_t user, value;
    bool self = false;
    switch (code) {
    case PERMISSION_SPLITS:
        if (!END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        return append(pkg->splits, out);
    case PERMISSION_INFO:
        if (!read_string(in, &permission) || !matches(in, pkg->name) ||
            !OK(AParcel_readInt32(in, &value)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        for (int32_t i = 0; i < pkg->catalog.permission_count; ++i) {
            const struct named_item *entry = &pkg->catalog.permissions[i];
            if (!strcmp(permission.text, entry->name))
                return append(entry->info, out);
        }
        return AParcel_writeInt32(out, 0);
    case PERMISSION_REQUEST_STATE:
        if (!read_string(in, &name) || !read_string(in, &permission) ||
            !OK(AParcel_readInt32(in, &value)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        if (!value && !strcmp(name.text, pkg->name) && granted(pkg, permission.text))
            return AParcel_writeInt32(out, 0); // GRANTED
        // Other permissions are unavailable in this offline session.
        return AParcel_writeInt32(out, 2); // Context.PERMISSION_REQUEST_STATE_UNREQUESTABLE
    case PERMISSION_CHECK_UID:
        if (!OK(AParcel_readInt32(in, &value)) || !read_string(in, &permission) ||
            !OK(AParcel_readInt32(in, &user)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        self = value == (int32_t)AIBinder_getCallingUid() && user == 0;
        break;
    case PERMISSION_CHECK:
    case PERMISSION_FLAGS:
        if (!read_string(in, &name) || !read_string(in, &permission) || !read_string(in, &device) ||
            !OK(AParcel_readInt32(in, &user)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        self = user == 0 && !strcmp(name.text, pkg->name) && !strcmp(device.text, "default:0");
        break;
    case PERMISSION_RATIONALE:
    case PERMISSION_REVOKED:
        if (!read_string(in, &name) || !read_string(in, &permission) ||
            !OK(AParcel_readInt32(in, &value)) || !OK(AParcel_readInt32(in, &user)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        // There has been neither a previous user decision nor a policy revocation.
        return AParcel_writeBool(out, false);
    default:
        return STATUS_UNKNOWN_TRANSACTION;
    }
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(
        out, (code == PERMISSION_FLAGS || (self && granted(pkg, permission.text))) ? 0 : -1);
}

// Queries confer no authority to launch. Accept only platform-generated
// typed Intent shapes with null MIME type, matching user and exact extent.
// A different package, action, data, selector or component has no match.
static binder_status_t resolve_intent(struct session_catalog *catalog, transaction_code_t code,
                                      const AParcel *in, AParcel *out) {
    bool single = code == PM_RESOLVE_INTENT || code == PM_RESOLVE_SERVICE;
    int32_t kind = (code == PM_RESOLVE_SERVICE || code == PM_QUERY_SERVICES) ? RES_SERVICE
                   : code == PM_QUERY_RECEIVERS                              ? RES_RECEIVER
                   : code == PM_QUERY_PROVIDERS                              ? RES_PROVIDER
                                                                             : RES_ACTIVITY;
    const int32_t footer = 4 + 8 + 4; // null resolvedType, flags, userId
    int32_t start = AParcel_getDataPosition(in);
    int32_t size = AParcel_getDataSize(in) - start;
    if (size <= footer || size > 65536)
        return STATUS_BAD_VALUE;
    for (int32_t i = 0; i < catalog->resolution_count; ++i) {
        struct intent_resolution *entry = &catalog->resolution[i];
        if (entry->kind != kind)
            continue;
        if (!OK(AParcel_setDataPosition(in, start)))
            return STATUS_BAD_VALUE;
        if (entry->route) {
            if (!match_intent(&entry->route->query, in, NULL, NULL) ||
                AParcel_getDataPosition(in) - start != size - footer)
                continue;
        } else if (size - footer != AParcel_getDataSize(entry->query) ||
                   !flat_item_matches(in, entry->query)) {
            continue;
        }
        int32_t type, user;
        int64_t flags;
        if (!OK(AParcel_readInt32(in, &type)) || !OK(AParcel_readInt64(in, &flags)) ||
            !OK(AParcel_readInt32(in, &user)) || !END(in))
            return STATUS_BAD_VALUE;
        if (type != -1 || user != 0 || ((flags & 0x10000) && !entry->matches_default) ||
            (!(flags & 0x200) && catalog->components[entry->component_index].state == 2))
            break;
        TRY(platform_status(out, EX_NONE));
        if (entry->route)
            printf("APK_ACTION_QUERY single=%d disabled=%d\n", single,
                   catalog->components[entry->component_index].state == 2);
        if (kind != RES_ACTIVITY)
            printf("APK_RESOLVED_COMPONENT kind=%d single=%d\n", kind, single);
        return append(single ? entry->single : entry->list, out);
    }
    TRY(platform_status(out, EX_NONE));
    if (!single)
        TRY(AParcel_writeInt32(out, 1));
    return AParcel_writeInt32(out, 0);
}

// Component overrides are local to this installation. No override can
// create an Activity, provider or Service capability absent at admission.
static binder_status_t component_setting(struct package *pkg, bool set, const AParcel *in, AParcel *out) {
    struct string component;
    int32_t state = 0, flags = 0;
    if (!integer(in, 1) || !matches(in, pkg->name) || !read_string(in, &component))
        return platform_status(out, EX_SECURITY);
    if (set && (!OK(AParcel_readInt32(in, &state)) || state < 0 || state > 2 ||
                !OK(AParcel_readInt32(in, &flags)) || (flags & ~3)))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (!integer(in, 0) || (set && !matches(in, pkg->name)) || !END(in))
        return platform_status(out, EX_SECURITY);
    int index = component_index(&pkg->catalog, component.text);
    if (index < 0)
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    struct component_setting *entry = &pkg->catalog.components[index];
    if (set) {
        entry->state = state;
        printf("APK_COMPONENT_SET state=%d\n", state);
        return platform_status(out, EX_NONE);
    }
    TRY(platform_status(out, EX_NONE));
    return AParcel_writeInt32(out, entry->state);
}

// Only the current installed package for user 0 is visible to this profile.
binder_status_t package_query(struct package *pkg, transaction_code_t code, const AParcel *in, AParcel *out,
                              int32_t uid) {
    struct string name, component;
    int32_t value;
    int64_t flags;
    switch (code) {
    case PM_COMPONENT_STATE:
    case PM_SET_COMPONENT:
        return component_setting(pkg, code == PM_SET_COMPONENT, in, out);
    case PM_RESOLVE_INTENT:
    case PM_QUERY_ACTIVITIES:
    case PM_RESOLVE_SERVICE:
    case PM_QUERY_SERVICES:
    case PM_QUERY_RECEIVERS:
    case PM_QUERY_PROVIDERS:
        return resolve_intent(&pkg->catalog, code, in, out);
    case PM_MODULE_INFO:
    case PM_INSTALLED_MODULES:
        // Mounted boot libraries do not constitute installed, updatable
        // packages. This single-APK session has no module metadata store.
        if ((code == PM_MODULE_INFO && !read_string(in, &name)) ||
            !OK(AParcel_readInt32(in, &value)) || !END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        printf("APK_MODULE_QUERY list=%d count=0\n", code == PM_INSTALLED_MODULES);
        return AParcel_writeInt32(out, 0); // null ModuleInfo or empty typed list
    case PM_QUERY_PROPERTY:
        // No product-level window compatibility properties are installed.
        // Android expects a present ParceledListSlice with zero elements.
        if (!matches(in, "android.window.PROPERTY_COMPAT_ALLOW_SANDBOXING_VIEW_BOUNDS_APIS") ||
            !OK(AParcel_readInt32(in, &value)) || !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, 1));
        return AParcel_writeInt32(out, 0);
    case PM_INSTRUMENTATION:
        if (!pkg->screen || !OK(AParcel_readInt32(in, &value)) || value != 1 ||
            !matches(in, "org.bndroid.preview") || !matches(in, "org.bndroid.preview.Preview") ||
            !OK(AParcel_readInt32(in, &value)) || !OK(AParcel_readInt32(in, &value)) || value != 0 ||
            !END(in))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        return append(pkg->instrumentation, out);
    case PM_SDK_SANDBOX:
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeString(out, NULL, -1);
    case PM_FEATURES:
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        return append(pkg->catalog.features, out);
    case PM_PACKAGES:
    case PM_APPLICATIONS:
        if (!OK(AParcel_readInt64(in, &flags)) || !OK(AParcel_readInt32(in, &value)) || !END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        if (value != 0) {
            TRY(AParcel_writeInt32(out, 1));
            return AParcel_writeInt32(out, 0);
        }
        return append(code == PM_PACKAGES ? pkg->catalog.packages : pkg->catalog.applications, out);
    case PM_TARGET_SDK:
    case PM_INSTALLER:
        if (!read_string(in, &name) || !END(in))
            return STATUS_BAD_VALUE;
        if (code == PM_INSTALLER && strcmp(pkg->name, name.text))
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        if (code == PM_TARGET_SDK)
            return AParcel_writeInt32(out, strcmp(pkg->name, name.text) ? -1 : pkg->target);
        return AParcel_writeString(out, NULL, -1);
    case PM_SOURCE:
    case PM_AVAILABLE:
    case PM_ENABLED: {
        if (!read_string(in, &name) || !OK(AParcel_readInt32(in, &value)) || !END(in))
            return STATUS_BAD_VALUE;
        bool visible = !value && !strcmp(pkg->name, name.text);
        if (code == PM_ENABLED && !visible)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        if (code == PM_AVAILABLE)
            return AParcel_writeBool(out, visible);
        if (code == PM_SOURCE && visible)
            return append(pkg->catalog.source, out);
        // No per-user override (COMPONENT_ENABLED_STATE_DEFAULT), or an absent typed object.
        return AParcel_writeInt32(out, 0);
    }
    case PM_CHECK_PERMISSION:
    case PM_CHECK_UID_PERMISSION: {
        if (!read_string(in, &name) || (code == PM_CHECK_PERMISSION && !read_string(in, &component)) ||
            !OK(AParcel_readInt32(in, &value)) || !END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        bool self =
            code == PM_CHECK_UID_PERMISSION ? value == uid : !value && !strcmp(component.text, pkg->name);
        return AParcel_writeInt32(out, self && granted(pkg, name.text) ? 0 : -1);
    }
    case PM_SIGNATURES:
    case PM_UID_SIGNATURES: {
        bool visible;
        if (code == PM_SIGNATURES) {
            if (!read_string(in, &name) || !read_string(in, &component) ||
                !OK(AParcel_readInt32(in, &value)) || !END(in))
                return STATUS_BAD_VALUE;
            visible = !value && !strcmp(pkg->name, name.text) && !strcmp(pkg->name, component.text);
        } else {
            int32_t second;
            if (!OK(AParcel_readInt32(in, &value)) || !OK(AParcel_readInt32(in, &second)) || !END(in))
                return STATUS_BAD_VALUE;
            visible = value == uid && second == uid;
        }
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeInt32(out, visible ? 0 : -4); // MATCH or UNKNOWN_PACKAGE
    }
    case PM_HAS_SIGNER:
    case PM_UID_HAS_SIGNER: {
        bool visible;
        if (code == PM_HAS_SIGNER) {
            if (!read_string(in, &name))
                return STATUS_BAD_VALUE;
            visible = !strcmp(name.text, pkg->name);
        } else {
            TRY(AParcel_readInt32(in, &value));
            visible = uid == value;
        }
        struct certificate input = {0};
        bool valid = OK(AParcel_readByteArray(in, &input, allocate_certificate)) &&
                     OK(AParcel_readInt32(in, &value)) && END(in);
        bool match = valid && visible && has_signer(&pkg->catalog, &input, value);
        free(input.data);
        if (!valid)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out, match);
    }
    case PM_NAMES_FOR_UIDS: {
        int32_t count;
        TRY(AParcel_readInt32(in, &count));
        if (count < 0 || count > 1024 || AParcel_getDataSize(in) - AParcel_getDataPosition(in) != count * 4)
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        TRY(AParcel_writeInt32(out, count));
        for (int32_t i = 0; i < count; ++i) {
            TRY(AParcel_readInt32(in, &value));
            TRY(value == uid ? AParcel_writeString(out, pkg->name, (int32_t)strlen(pkg->name))
                             : AParcel_writeString(out, NULL, -1));
        }
        return STATUS_OK;
    }
    case PM_NAME_FOR_UID:
    case PM_PACKAGES_FOR_UID:
        TRY(AParcel_readInt32(in, &value));
        if (!END(in))
            return STATUS_BAD_VALUE;
        TRY(platform_status(out, EX_NONE));
        if (value != uid)
            return AParcel_writeInt32(out, -1);
        if (code == PM_PACKAGES_FOR_UID)
            TRY(AParcel_writeInt32(out, 1));
        return AParcel_writeString(out, pkg->name, (int32_t)strlen(pkg->name));
    case PM_HAS_FEATURE:
    case PM_IS_INSTANT:
    case PM_NOTIFY_USE:
        if (!read_string(in, &name) || !OK(AParcel_readInt32(in, &value)) || !END(in))
            return STATUS_BAD_VALUE;
        if (code == PM_NOTIFY_USE) {
            bool adapter = pkg->screen && strcmp(name.text, "org.bndroid.preview") == 0;
            if ((!adapter && strcmp(name.text, pkg->name) != 0) || value < 0)
                return STATUS_PERMISSION_DENIED;
            printf("APK_USE package=%s reason=%d\n", pkg->name, value);
            return STATUS_OK;
        }
        // Session packages are installed (non-instant).
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeBool(out,
                                 code == PM_HAS_FEATURE && has_feature(&pkg->catalog, name.text, value));
    case PM_PROVIDER_INFO:
    case PM_SERVICE_INFO:
    case PM_RECEIVER_INFO:
    case PM_ACTIVITY_INFO:
        TRY(AParcel_readInt32(in, &value));
        if (value != 1)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        break;
    case PM_RESOLVE_PROVIDER:
    case PM_APPLICATION_INFO:
    case PM_PACKAGE_INFO:
    case PM_PACKAGE_UID:
    case PM_PACKAGE_GIDS:
        break;
    default:
        fprintf(stderr, "APK_PM_UNSUPPORTED code=%u\n", code);
        return STATUS_UNKNOWN_TRANSACTION;
    }
    bool named = code == PM_RECEIVER_INFO || code == PM_PROVIDER_INFO || code == PM_ACTIVITY_INFO ||
                 code == PM_SERVICE_INFO;
    if (!read_string(in, &name) || (named && !read_string(in, &component)) ||
        !OK(AParcel_readInt64(in, &flags)) || !OK(AParcel_readInt32(in, &value)) || !END(in))
        return platform_status(out, EX_ILLEGAL_ARGUMENT);
    if (named && !(flags & 0x200) && disabled(&pkg->catalog, component.text)) {
        TRY(platform_status(out, EX_NONE));
        return AParcel_writeInt32(out, 0);
    }
    bool found = value == 0 && strcmp(name.text, pkg->name) == 0 &&
                 (code != PM_ACTIVITY_INFO || strcmp(component.text, pkg->launcher) == 0);
    TRY(platform_status(out, EX_NONE));
    if (code == PM_ACTIVITY_INFO && !found && !value && !strcmp(name.text, pkg->name)) {
        for (int32_t i = 0; i < pkg->tasks.count; ++i)
            if (!strcmp(component.text, pkg->tasks.targets[i].name))
                return append(pkg->tasks.targets[i].info, out);
    }
    if (code == PM_RECEIVER_INFO) {
        for (int32_t i = 0; found && i < pkg->catalog.receiver_count; ++i)
            if (!strcmp(component.text, pkg->catalog.receivers[i].component->name))
                return append(pkg->catalog.receivers[i].info, out);
        return AParcel_writeInt32(out, 0);
    }
    if (code == PM_SERVICE_INFO) {
        for (int32_t i = 0; found && i < pkg->catalog.service_count; ++i)
            if (!strcmp(component.text, pkg->catalog.services[i].name))
                return append(pkg->catalog.services[i].info, out);
        return AParcel_writeInt32(out, 0);
    }
    if (code == PM_PROVIDER_INFO || code == PM_RESOLVE_PROVIDER) {
        if (pkg->catalog.contacts && value == 0 &&
            (named ? found && !strcmp(component.text, "org.bndroid.preview.LocalContacts")
                   : !strcmp(name.text, "com.android.contacts")))
            return append(pkg->catalog.contacts, out);
        for (int32_t i = 0; value == 0 && i < pkg->provider_count; i++) {
            struct local_provider *provider = &pkg->providers[i];
            if (!(flags & 0x200) && disabled(&pkg->catalog, provider->component))
                continue;
            if (code == PM_PROVIDER_INFO ? found && !strcmp(provider->component, component.text)
                                         : has_authority(provider, name.text))
                return append(provider->info, out);
        }
        return AParcel_writeInt32(out, 0);
    }
    if (pkg->screen && code == PM_APPLICATION_INFO && value == 0 &&
        strcmp(name.text, "org.bndroid.preview") == 0)
        return append(pkg->preview, out);
    if (code == PM_PACKAGE_GIDS)
        return AParcel_writeInt32(out, found ? 0 : -1);
    if (code == PM_PACKAGE_UID)
        return AParcel_writeInt32(out, found ? uid : -1);
    if (!found)
        return AParcel_writeInt32(out, 0);
    printf("APK_QUERY package=%s code=%u flags=%" PRId64 "\n", pkg->name, code, flags);
    return append(code == PM_ACTIVITY_INFO      ? pkg->activity
                  : code == PM_APPLICATION_INFO ? pkg->application
                                                : pkg->info,
                  out);
}
