// Single-window display broker in the supervised controller process (UID
// 1002). It exclusively owns the scanout and the two input grants. The app
// can access only a sealed-size buffer and this authenticated Binder endpoint.
enum { WIDTH = 720, HEIGHT = 1600, SCANOUT = 0xb740, POINTER = 0xb741, KEYBOARD = 0xb742, TASK = 0xb743 };
struct event {
    uint16_t type, code;
    int32_t value;
};
struct surface {
    struct platform_api *api;
    int fd, poll_fd, sequence, preferences;
    pid_t pid;
    uid_t uid;
    bool paired, foreground, initial_park, peer_ready;
    AIBinder *service;
    int x, y;
    bool attached, stopping, closed, have_x, have_y, pressed, reported, dirty;
    unsigned touches, key_events, drawn_keys;
    bool left_shift, right_shift, left_ctrl, right_ctrl, caps_lock;
    int key_code, key_value, key_meta;
};

static int next_pointer(struct surface *s) {
    for (int n = 0; n < 64; n++) {
        struct event e;
        if (ioctl(s->fd, POINTER, &e) < 0) {
            CHECK(errno == EAGAIN);
            break;
        }
        if (e.type == 3 && e.value >= 0 && e.value <= 32767) {
            if (e.code == 0) {
                s->x = e.value * (WIDTH - 1) / 32767;
                s->have_x = true;
            }
            if (e.code == 1) {
                s->y = e.value * (HEIGHT - 1) / 32767;
                s->have_y = true;
            }
            s->dirty = true;
        } else if (e.type == 1 && (e.code == 272 || e.code == 330) && (e.value == 0 || e.value == 1)) {
            s->pressed = e.value == 1;
            s->dirty = true;
        } else if (e.type == 0 && e.code == 0 && e.value == 0 && s->dirty) {
            s->dirty = false;
            if (!s->have_x || !s->have_y || (!s->pressed && !s->reported))
                continue;
            int action = s->pressed ? (s->reported ? 2 : 0) : 1;
            s->reported = s->pressed;
            if (action == 1)
                s->touches++;
#if BNDROID_CAPTURE_POINTERS
            // Interactive touches can identify typed characters by their layout.
            if (action != 2)
                printf("APK_POINTER action=%d x=%d y=%d\n", action, s->x, s->y);
#endif
            return action;
        }
    }
    return -1;
}

// One event per poll keeps pending keys inside the virtio queue. Only
// deliver key press and repeat transitions to the focused app. F12 is
// reserved for closing the session. Never print keys or editor contents.
static int next_key(struct surface *s) {
    for (int n = 0; n < 32; n++) {
        struct event e;
        if (ioctl(s->fd, KEYBOARD, &e) < 0) {
            CHECK(errno == EAGAIN);
            break;
        }
        if (e.type != 1 || e.value < 0 || e.value > 2)
            continue;
        switch (e.code) {
        case 88:
            if (e.value == 1) {
                if (s->paired)
                    CHECK(ioctl(s->fd, TASK, 3) == 1);
                s->stopping = true;
                return -2;
            }
            continue;
        case 42:
            s->left_shift = e.value != 0;
            continue;
        case 54:
            s->right_shift = e.value != 0;
            continue;
        case 29:
            s->left_ctrl = e.value != 0;
            continue;
        case 97:
            s->right_ctrl = e.value != 0;
            continue;
        case 58:
            if (e.value == 1)
                s->caps_lock = !s->caps_lock;
            continue;
        default:
            break;
        }
        if (e.value == 0 || e.code == 0 || e.code > 127)
            continue;
        s->key_code = e.code;
        s->key_value = e.value;
        s->key_meta = (s->left_shift || s->right_shift) | ((s->left_ctrl || s->right_ctrl) << 1) |
                      (s->caps_lock << 2);
        s->key_events++;
        return 3;
    }
    return -1;
}

static binder_status_t surface_request(AIBinder *binder, transaction_code_t code, const AParcel *in,
                                       AParcel *out) {
    struct surface *s = AIBinder_getUserData(binder);
    const char *sid = s->api->calling_sid();
    if (!sid || strcmp(sid, "u:r:bndroid_profile_2:s0") || AIBinder_getCallingPid() != s->pid ||
        s->pid <= 0 || AIBinder_getCallingUid() != s->uid)
        return platform_status(out, EX_SECURITY);
    int32_t sequence = 0, placement = 0, preferences = 0;
    if ((code == 2 || code == 4) && AParcel_readInt32(in, &sequence) != STATUS_OK)
        return STATUS_BAD_VALUE;
    if (s->paired && code == 2 && (AParcel_readInt32(in, &placement) != STATUS_OK ||
        placement < 0 || (placement >> 10) > 156 || (placement & 1023) > 503 ||
        (placement != 0 && (placement & 1023) == 0) ||
        AParcel_readInt32(in, &preferences) != STATUS_OK || preferences < 0 || preferences > 4095))
        return STATUS_BAD_VALUE;
    if (AParcel_getDataSize(in) != AParcel_getDataPosition(in))
        return STATUS_BAD_VALUE;
    if (code == 1) {
        if (s->attached)
            return platform_status(out, EX_ILLEGAL_STATE);
        CHECK(platform_status(out, EX_NONE) == STATUS_OK);
        CHECK(AParcel_writeInt32(out, WIDTH) == STATUS_OK && AParcel_writeInt32(out, HEIGHT) == STATUS_OK);
        CHECK(AParcel_writeParcelFileDescriptor(out, s->fd) == STATUS_OK);
        s->attached = true;
        return STATUS_OK;
    }
    if (!s->attached || s->closed)
        return platform_status(out, EX_ILLEGAL_STATE);
    if (code == 2) {
        if (s->sequence == INT32_MAX || sequence != s->sequence + 1)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        if (s->paired && s->foreground && s->preferences != (preferences | 4096)) {
            s->preferences = preferences | 4096;
            CHECK(ioctl(s->fd, TASK, (unsigned long)s->preferences) == 1);
        }
        CHECK(ioctl(s->fd, SCANOUT, (unsigned long)placement) == 0);
        s->sequence = sequence;
        if (sequence <= 3 || s->touches || s->key_events != s->drawn_keys)
            printf("APK_FRAME seq=%d touches=%u\n", sequence, s->touches);
        if (s->key_events != s->drawn_keys) {
            s->drawn_keys = s->key_events;
            printf("APK_KEY_FRAME seq=%d events=%u\n", sequence, s->drawn_keys);
        }
        CHECK(platform_status(out, EX_NONE) == STATUS_OK);
        return AParcel_writeInt32(out, sequence);
    }
    if (code == 3) {
        int action = -1;
        if (s->paired) {
            int state = ioctl(s->fd, TASK, 0);
            CHECK(state >= 0);
            if (state & 4)
                s->stopping = true;
            bool active = (state & 2) != 0, ready = (state & 8) != 0;
            if (active && !s->foreground)
                action = -3;
            else if (!active && s->initial_park && s->sequence)
                action = -4;
            else if (ready != s->peer_ready)
                action = ready ? -5 : -6;
            s->foreground = active;
            if (action == -4 || active)
                s->initial_park = false;
            if (action == -5 || action == -6)
                s->peer_ready = ready;
        }
        if (s->stopping)
            action = -2;
        if (action == -1 && s->foreground)
            action = next_pointer(s);
        if (action == -1 && s->foreground)
            action = next_key(s);
        CHECK(platform_status(out, EX_NONE) == STATUS_OK);
        CHECK(AParcel_writeInt32(out, action) == STATUS_OK);
        if (action == -3) {
            s->preferences = ioctl(s->fd, TASK, 9);
            CHECK(s->preferences >= 0);
            CHECK(AParcel_writeInt32(out, s->preferences) == STATUS_OK);
        } else if (action == 3) {
            CHECK(AParcel_writeInt32(out, s->key_code) == STATUS_OK);
            CHECK(AParcel_writeInt32(out, s->key_meta) == STATUS_OK);
            CHECK(AParcel_writeInt32(out, s->key_value) == STATUS_OK);
        } else if (action >= 0) {
            CHECK(AParcel_writeInt32(out, s->x) == STATUS_OK);
            CHECK(AParcel_writeInt32(out, s->y) == STATUS_OK);
        }
        return STATUS_OK;
    }
    // 8 = publish preview + icon, 9 = icon only (protected content),
    // 10 = read the parked peer's icon. There is no preview read command.
    if (s->paired && code >= 8 && code <= 10) {
        int result = ioctl(s->fd, TASK, (unsigned long)(code - 2));
        if (result < 0)
            return platform_status(out, EX_ILLEGAL_STATE);
        CHECK(platform_status(out, EX_NONE) == STATUS_OK);
        return AParcel_writeInt32(out, result);
    }
    if (s->paired && code >= 5 && code <= 7) {
        int changed = ioctl(s->fd, TASK, code == 5 ? 1 : code == 6 ? 4 : 5);
        CHECK(changed >= 0);
        if (code == 5 && changed) {
            s->foreground = false;
            s->left_shift = s->right_shift = s->left_ctrl = s->right_ctrl = false;
        }
        CHECK(platform_status(out, EX_NONE) == STATUS_OK);
        return code == 5 ? AParcel_writeInt32(out, changed) : STATUS_OK;
    }
    if (code == 4) {
        if (sequence != s->sequence)
            return platform_status(out, EX_ILLEGAL_ARGUMENT);
        s->closed = true;
        return platform_status(out, EX_NONE);
    }
    return STATUS_UNKNOWN_TRANSACTION;
}

static void start_surface(struct surface *s) {
    CHECK(s->api->pool_max(0));
    s->fd = (int)syscall(__NR_memfd_create, "bndroid-preview", 3);
    CHECK(s->fd >= 3 && ftruncate(s->fd, WIDTH * HEIGHT * 4) == 0);
    CHECK(fcntl(s->fd, F_ADD_SEALS, F_SEAL_GROW | F_SEAL_SHRINK | F_SEAL_SEAL) == 0);
    int state = ioctl(s->fd, TASK, 0);
    CHECK(state >= 0 || errno == ENOTTY);
    s->paired = state >= 0;
    s->foreground = !s->paired || (state & 2) != 0;
    s->initial_park = !s->foreground;
    s->uid = 10000 + (s->paired && (state & 1));
    AIBinder_Class *type = AIBinder_Class_define(PREVIEW_DESCRIPTOR, create, destroy, surface_request);
    CHECK(type && (s->service = AIBinder_new(type, s)));
    s->api->request_sid(s->service, true);
    CHECK(s->api->setup_poll(&s->poll_fd) == STATUS_OK &&
          s->api->add(s->service, PREVIEW_SERVICE) == EX_NONE);
}

static void serve_surface(struct surface *s) {
    struct timespec start, now;
    CHECK(clock_gettime(CLOCK_MONOTONIC, &start) == 0);
    time_t closing = 0;
    while (!s->closed) {
        // Before attachment, an app can leave on a permission result
        // without ever obtaining a surface to release.
        if (!s->attached && preview_ready(true))
            break;
        struct pollfd p = {.fd = s->poll_fd, .events = POLLIN};
        int n = poll(&p, 1, 50);
        if (n < 0 && errno == EINTR)
            continue;
        CHECK(n >= 0 && (n == 0 || ((p.revents & POLLIN) && s->api->handle_poll() == STATUS_OK)));
        CHECK(clock_gettime(CLOCK_MONOTONIC, &now) == 0);
        if (now.tv_sec - start.tv_sec >= (s->sequence ? 600 : 90))
            s->stopping = true;
        // Wait for the main Looper to release the buffer and acknowledge.
        // Otherwise the next input poll could race the broker's death.
        if (s->stopping && !closing)
            closing = now.tv_sec + 15;
        CHECK(!closing || now.tv_sec < closing);
    }
    CHECK(!s->sequence || (s->attached && s->closed));
    if (s->key_events)
        printf("APK_KEYBOARD events=%u display=0\n", s->key_events);
    if (!s->sequence)
        printf("APK_BEFORE_FRAME pid=%d app_pid=%d attached=%d\n", getpid(), s->pid, s->attached);
    else
        printf("APK_SCREEN_CLOSED pid=%d app_pid=%d frames=%d touches=%u\n", getpid(), s->pid, s->sequence,
               s->touches);
    AIBinder_decStrong(s->service);
    if (s->paired)
        CHECK(ioctl(s->fd, TASK, 2) == 1);
    CHECK(close(s->fd) == 0);
}
