# Bndroid architecture and product roadmap

This is the single source of truth for future work. [README.md](README.md) introduces the project; [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) records implemented behavior. Historical design documents preserve evidence rather than competing task lists. The full original planning record is retained in the [source archive](docs/archive/originals/TODO.txt).

## 1. Product goal

Build a secure, responsive, maintainable mobile operating system capable of running Android applications. Comparisons with Android or iOS must be supported by measurements:

- Complete phone interaction: lock screen, home, notifications, control center, settings, multitasking, IME, and accessibility.
- Stable frame times, low input latency, correct window and application lifecycles, and recoverable services.
- Networking, audio, cameras, sensors, telephony, storage, permissions, OTA, and backup/recovery.
- Least privilege, application isolation, signed installation, verified boot, protected keys, and auditable access.
- Progressive validation of real APKs, ART, Bionic, Binder, JNI, Framework APIs, and compatibility tests.

The QEMU prototype validates a bounded APK/DEX/resource/layout subset and original Android Framework startup through a signed APK's software-rendered View hierarchy. The SDK Paint Activity, Google Clock stopwatch and OpenCalc calculator also run from their original signed APKs. It does not yet provide a general Android runtime or a physical-phone product.

## 2. Architecture principles

1. Split processes when authority, recovery, real-time requirements, or third-party ABIs differ.
2. Split crates when dependency direction, reuse, or independent testing requires it.
3. Give each product fact one owner. Android adapters query native services instead of duplicating permission, package, window, networking, or media databases.
4. Keep scheduling, memory, IPC, handles/capabilities, interrupts, and minimal hardware mechanisms in the kernel; put product policy in userspace.
5. Centralize public wire types and versions in one ABI layer. Use ordinary Rust types internally.
6. Establish semantic equivalence and regression evidence before consolidation or deletion; apply the removal criteria below.
7. Reuse established upstream Android runtime implementations. Do not grow the bounded interpreter into a second complete ART, Bionic, or Framework implementation.

## 3. Target architecture

### Protection domains

These are responsibility boundaries, not a requirement for one crate or repository per component.

| Domain | Responsibility and isolation rationale |
| --- | --- |
| Kernel | Memory, scheduling, IPC, capabilities, interrupts, and minimal device mechanisms; keep privileged code small and auditable |
| Init / Supervisor | Boot, identities, dependency order, restart budgets, degradation, and shutdown; must survive other service failures |
| Runtime Broker | Service discovery, endpoint publication, identity binding, and revocation |
| Core System | Package catalog, permission policy, application lifecycle, account/settings coordination |
| Display Server | Surfaces, window tree, composition, animation, VSync, screenshots, and secure display policy under one frame owner |
| Input Server | Device-event normalization, focus routing, gestures, and IME interfaces |
| Storage Server | Block I/O, journal, app data, package blobs, and durable recovery under one storage-write authority |
| Device Hosts | Driver families isolated by authority and fault domain |
| Network / Media | Network policy, audio, cameras, and codecs with separate untrusted-data and real-time boundaries |
| AndroidBox | Per-app Android sandboxes, runtime, and Binder/Framework adaptation |
| Shell / Apps | Launcher, System UI, Settings, and normal apps with distinct identities |

Early QEMU builds may temporarily host inactive Network/Media control modules in Core System while keeping interfaces and capabilities separate. Before admitting real networking, codecs, camera, or microphone data, move processing into independent domains or restricted workers.

### Planned crate consolidation

This is a proposed migration, not an instruction to rename crates immediately.

| Target | Existing code and intended treatment |
| --- | --- |
| `bndr-abi` | Retain as the public wire, error-code, and version owner |
| `bndr-loader` | Generalize `bndr-elf`; keep Android parsing separate |
| `bndr-runtime` | Consolidate `bndr-sm` and shared registry, generation, supervisor, and restart state machines |
| `bndr-graphics` | Consolidate `bndr-ui` and `bndr-compositor`; share scene/layout/raster/composition |
| `bndr-input` | Retain device parsing; reuse shared graphics geometry for hit testing |
| `bndr-persistence` | Consolidate storage, appdata, and package-store libraries around shared transaction/recovery primitives |
| `bndr-androidbox` | Retain compatibility code using public ABI, loader, graphics, and persistence interfaces |

Library consolidation must not change process authority. Sharing transaction code does not give Android applications StorageServer handles.

### Service consolidation

Window management, composition, VSync, animation, screenshots, and secure display are DisplayServer modules sharing one frame transaction. Driver discovery, startup, and recovery belong to Init/Supervisor; drivers retain DeviceHost isolation. Package, permission, and application control belong to typed CoreSystem modules with separate schemas and checks. Audio, media, and camera control may share a Media service while untrusted processing stays in restricted workers. Logs, traces, and audits share event/timestamp formats with distinct access and retention policies. Shell applications share UI components and tokens but retain separate identities.

Never merge kernel and product/runtime policy, supervisor and untrusted parsers, application and input authority, storage-write authority and package control, DisplayServer and application renderers, or the address spaces/data/permissions/Binder identities of separate applications. AndroidBox maps CoreSystem permission decisions rather than maintaining an independent authority.

## 4. Android compatibility route

Use upstream Android runtime components plus a Bndroid adaptation layer. Keep the strict APK/DEX/Resources implementation for admission, format validation, test oracles, and minimal recovery UI. Select a frozen Android API/AOSP baseline before integrating ART, Bionic, the linker, userspace Binder, core Framework, and resources.

The AndroidBox personality supplies required syscall, memory, thread, signal, file, time, and shared-memory semantics. The Android Service Bridge maps Package/Activity/Window/Input/Permission/Connectivity/Media APIs to native services. Each Android app has a separate UID, process, data directory, and capability set; JNI and native libraries remain in its sandbox.

Decide versions, licensing, disk/build resources, updates, and maintenance costs before acquiring external components. AOSP downloads, large third-party imports, and local SDK modification require explicit authorization. Google Play services and proprietary components require separate licensing and distribution decisions.

### Acceptance levels

- [x] A0: Repository-owned bounded APK signing, installation, resources, DEX subset, and QEMU UI loop.
- [x] A1: ART and a real ActivityThread running an offline Java APK through [Application.onCreate](docs/milestones/androidbox/APK_BINDING.md). Window and Activity lifecycle coverage is tracked under A4.
- [x] A2: Binder transaction/reply/death, original ServiceManager, and a minimal Framework service loop with an authenticated application manager. Broader service policy remains under P4.
- [x] A3: Bionic, dynamic linking, JNI, and a signed [Counter APK with an arm64 native library](docs/milestones/androidbox/APK_PREVIEW.md).
- [ ] A4: General Resources/View, lifecycle, intents, permissions, scoped storage, networking, and media.
- [ ] A5: A target-API compatibility matrix and a set of real, non-customized applications.
- [ ] A6: Product-level performance, power, background policy, security, and upgrade compatibility.

Before A5, describe only the validated subsets. Required capabilities include ART/GC/JIT or AOT, DEX/OAT, ActivityThread, Bionic/TLS/signals/JNI, Binder identity propagation, Framework/resources/graphics, service bridges, API/ABI tracking, crash attribution, and per-app kill switches. These remain necessary even when deferred.

## 5. Product work

Tasks follow dependencies, not optimistic calendar dates. Each stage requires code, tests, appropriate QEMU or device evidence, failure paths, and documented limits.

### P0: Establish the baseline

- [x] Record ABI 69 Layout Mixed-19 host tests, parent-profile regressions, QEMU evidence, and screenshots.
- [ ] Inventory crate, binary, feature, wire, and persistent-schema dependencies.
- [ ] Record every runtime process's owner, authority, inputs, outputs, restart policy, and resource bounds.
- [x] Make this file the only forward-looking task list.

### P1: Consolidate without changing behavior

- [ ] Introduce shared runtime generation/registry/supervisor state machines.
- [ ] Share scene geometry across layout, rasterization, hit testing, and composition.
- [ ] Share journal/checksum/dual-slot/recovery primitives before migrating appdata and package store; preserve disk formats initially.
- [ ] Move echo and milestone-only binaries into test/fixture profiles outside product images.
- [ ] Retain thin compatibility facades until the full migration gates pass.

### P2: Consolidate protocols and builds

- [x] Use one Rust workload selector for building and packaging. Assemble Bionic and ART catalogs, compile platform permission parcels and validate the reusable launch policy in Rust.

- [ ] Migrate milestone feature chains toward `product-phone`, `android-compat`, and `qemu-ci` profiles.
- [ ] Retain old feature aliases until parent ABI and disk-recovery gates pass.
- [ ] Use a stable envelope with capability negotiation; change ABI versions for wire changes.
- [ ] Generate codecs, length assertions, and compatibility matrices instead of duplicated constants.
- [ ] Parameterize repeated fixture builds, QEMU launches, screenshots, and log checks.
- [x] Provide an offline mobile demo entry with a temporary disk, guided interaction, headless smoke checks, isolated logs/screenshots, and bounded QMP failure handling.

### P3: Phone experience

- [x] Share Rust pull-down and notification gesture rules in the Android launcher. Resume a countdown, open Notes from its current alert, and verify that dismissal also clears the Android notification.

- [x] Switch virtual lenses, capture a JPEG and review it in the SDK camera. Pass large videos to a signed external player, pause and verify moving frames.

- [x] Bring the Prism background to the offline Rust desktop. Show a live stopwatch on the AndroidBox Home screen and support return to Clock.
- [x] Add grouped app browsing, launcher controls, live widgets, adjustable glass and reduced motion. Use shared visual assets and input-queue-aware gesture holds in AndroidBox.
- [x] Use real Android launcher shortcuts. Open successive read-only files and share text with a chosen app in the running temporary device.
- [x] Install additional verified applications on a running SDK device. Preserve shortcut order and check paging and cross-language search.
- [x] Rotate the SDK editor and keyboard, retain draft and photo state and verify four-script input in landscape.

- [x] Open a read-only file, link, text share or search in a chosen SDK app and export one confirmed share through Android's chooser.
- [x] Provide a one-click SDK demo with local APK verification, stream large split sets, customize Home shortcuts and preview a photo as wallpaper.
- [x] Add a separately selectable [Android 16 SDK device](docs/milestones/androidbox/ANDROID_SDK.md) with Bndroid Home, trusted APK installation, a multilingual keyboard and independent evidence.

- [x] Implement a four-language Android Home and controls with live clock and calendar icons, wallpaper selection, brightness, display cover and Android system-bar insets.
- [x] Browse two stopped Android tasks by touch, redact protected previews, switch directly along the handle and recover the original editor and counter state.
- [ ] Restore or relaunch tasks after process death. Extend accessibility, focus navigation and measured motion latency to the Android shell.

- [x] Add a shared mountain wallpaper, launcher artwork, Control Center and [real gesture captures](docs/DEMO.md) on temporary disks.
- [x] Park and resume the current Android Activity through its own manager callbacks and verify a typed draft after restoration.

- [x] Give Launcher/App two mapped 720x1600 backings each in mobile and bounded DEX0 profiles, with producer RW and SurfaceServer RO mappings.
- [x] Use exact logical slots and Present/Discard transactions, up to two canonical non-overlapping regions in 64-byte BufferPresent v6, and v5 decoding compatibility.
- [x] Share one software frame clock: a 100 Hz logical timer divided by two provides nominal 50 Hz grants; accepted commits acquire one consecutive epoch and cancelled frames consume none.
- [x] Support depth-two asynchronous one-ahead frame transactions, with QEMU checks for dual queueing, in-flight frames, and publication.
- [x] Force Full for first frames, focus-baseline changes, and Discard; use clipped raster, regional copy, and matching compositor damage for supported changes.
- [x] Bound pressed-target damage to shared control geometry, including scrolling, notification displacement, package selection, and Android scene buttons.
- [x] Plan up to two semantic regions for clocks, Phone/Calculator output plus keys, and real APK text/button callbacks without writing the intervening gap.
- [x] Publish SurfaceServer-owned minute-clock revisions after bounded PL031 rereads; recorded QEMU evidence covers 09:41 to 09:42 and 122,336 pixels across two clock regions.
- [x] Render/copy compact Android content regions and independently cache system chrome; preserve layer ownership, generations, and complete-source XRGB validation.
- [x] Keep written and presented scene baselines separate so cancelled frames recover correctly. Fall back to Full for dynamic-scene structure/identity/geometry changes, text overflow, or excess region count.
- [ ] Measure P50/P95/P99 frame times, input latency, and memory before choosing mapped multi-slot layers or triple buffering; define mapping rights and lifecycle first.
- [ ] Integrate hardware vblank/page-flip feedback and GPU/display hosts while retaining one compositor and frame clock.
- [x] Share semantic dark/light palettes, typography roles, spacing, radii, and bounded elevation across shell and projected Android UI.
- [x] Implement Ocean/Violet dynamic color v2 with contrast gates and unchanged hit/damage geometry.
- [x] Implement Accessibility appearance v3: two semantic text sizes, explicit high contrast, one UiAppearance session owner, shell/Android synchronization, and bounded text ellipsis.
- [ ] Migrate remaining hard-coded spacing/radii and complete Unicode shaping, broader font scaling, locale/RTL, and semantic accessibility.
- [x] Implement single-card Overview dismissal with identity-qualified authorization; retain no process-kill, background-task, thumbnail, or Activity-pixel authority.
- [x] Bind recent-card icons to validated catalog/session/package-generation/APK-digest identities, with explicit unavailable or metadata-derived fallback behavior.
- [x] Reserve the Overview top 120 pixels for Quick Settings gestures and restore the underlying Overview pixels on close.
- [x] Implement session-local lock notification swipes: 8-pixel quantization, exact restoration at 159 pixels, dismissal at 160 pixels, and no navigation/unlock on tap.
- [ ] Complete multi-card history, actual task/process lifecycle, persistent recovery, memory-pressure handling, transitions, and accessible gestures.
- [x] Implement grouped Settings, Display, dark/accent/software-dimming controls, explicit unavailable states, and guard-stack regression checks.
- [x] Add the Display-to-Accessibility page and synchronized visual preferences without new service/device rights.
- [ ] Connect sound, networking, peripherals, permissions, storage, privacy, security, screen-reader semantics, and updates only when the responsible services and capabilities exist.
- [ ] Complete IME, Unicode shaping, locale, RTL, dynamic fonts, and the accessibility semantics tree.
- [ ] Establish measured 60 Hz and 120 Hz paths, latency distributions, peak memory, and cold-start measurements.
- [ ] Automate screenshot/pixel, semantic, keyboard/touch, and rotation regressions.

### P4: AndroidBox A1 through A4

- [x] Load the SDK image's public C++ runtime, open a local PDF in MuPDF mini and check forward and backward page rendering.
- [x] Validate main and patch OBB files in XAPK archives. Read them through Android on both runtimes and verify two localized image transitions.
- [x] Select the 2 GiB RAM map for larger custom-kernel images and restore an expanded signed four-part APKS through an eleven-step bill flow.

- [x] Open one user-selected, read-only file using ACTION_VIEW and ContentResolver. Verify a notebook round trip and [a third-party image viewer](docs/milestones/androidbox/APK_MATRIX.md#read-only-png-and-task-restoration).

- [x] Establish a restricted Linux arm64 entry foundation: NDK static ELF, validated startup stack/program headers, isolated syscall dispatch, checked user copies, and two native process exit/reap cycles (ABI 70). This does not include Bionic startup or ART.
- [x] Run unmodified local NDK Bionic static startup and a no_std Rust program with ELF TLS, Scudo allocation, stdio, constructors/destructors, sparse anonymous mappings, tagged pointers, host entropy, and complete process mapping cleanup. This does not include ART or general APK execution.
- [x] Execute an NDK PIE with unmodified local Android linker/shared Bionic, dynamically loaded plugin TLS, bounded immutable runtime files, shared descriptor offsets, private file mappings, and normal/fault cleanup. APK JNI loading and ART remain open.
- [x] Run real Bionic pthreads with shared process ownership, private TLS, futex synchronization, join/detach, timed waits, leader-first exit, worker group exit, and worker-fault cleanup. Later ART-profile signal/requeue work is recorded below.
- [x] Record the initial local-prebuilt baseline, source strategy, provenance/distribution boundaries, update gates, and resource envelope in [ADR 0001](docs/decisions/0001-android-runtime-baseline.md). No AOSP download or repository binary import is part of this decision.
- [x] Boot minimal ART/Bionic userspace and test a restricted Linux ABI personality with two standard DEX interpreter launches and complete process/thread cleanup. This does not complete ActivityThread/APK acceptance.
- [x] Load unmodified local ART through its own `dalvikvm64` frontend, verify two normal help/cleanup cycles, and validate low-address/shared memory prerequisites. This does not complete A1.
- [x] Supply real process/VM snapshots and accounting, stack guards, large reads, shared read-only runtime files, private anonymous remapping and bounded log transport; load ICU/core/OpenJDK native libraries using verified Android linker namespaces.
- [x] Implement real AArch64 signal actions, alternate stacks, queued/synchronous delivery, safe return, interrupted waits, futex requeue and RTC-backed realtime deadlines; pass the unchanged Java gate and signal fault-containment gates with complete cleanup.
- [x] Run packaged APK DEX/JNI through upstream ART/linker with Java threads/monitors/interruption, moving GC/weak references, attached native threads, isolated library namespaces and complete cleanup; implement anonymous discard/demand-zero memory and wall/CPU clocks. This command-line APK entry does not complete A1 or the full JNI-APK gate.
- [x] Load the original app_process/AndroidRuntime frontend twice with complete cleanup; inventory the source Framework boot/runtime set, support CFI shadow fixed relocation and immutable Bionic boot-property reads. Shared memfd code-cache backing, runtime-loaded TrafficStats JNI and Binder transport now let the Java entry complete Parcel/Bundle/Looper checks and normal VM shutdown; complete service integration remains open.
- [x] Verify context-manager Binder byte transactions/replies, ordered one-way work, death notifications, read-only receive pools, interrupted reads and descriptor reuse between two concurrent native Bionic processes, with complete cleanup. This does not complete A2.
- [x] Integrate the frozen image’s upstream Framework/ActivityThread dependencies and connect Application startup to Binder and native service bridges.
- [ ] Complete timezone/properties, writable runtime storage, directory/proc/scheduling interfaces, shared/file paging and broader managed-runtime/API stress before general APK claims.
- [x] Extend Binder with strong/weak objects, connection-scoped handles, reference acknowledgment/release, per-node one-way ordering, nested callbacks and descendant failure cleanup. This bounded native transport does not complete A2.
- [x] Transfer flat Binder FDs with receiver consent, source-close lifetime, atomic destination installation/rollback, failed-request resuspension and cross-process memfd resize/seal safety.
- [ ] Complete Binder identity and capability mapping: add SG/FD-array ownership, Binder-device transfer lifecycle, service-manager registration/lookup, per-app identities, scheduler/security-context policy and native capability/permission enforcement; retain stale-handle and failure-path coverage.
- [x] Supply real eventfd/epoll readiness, blocking, wake, timeout, signal-mask/restart and descriptor-lifetime semantics for upstream Looper; pass both cross-thread wake/delayed-callback Framework generations with normal VM shutdown and complete cleanup.
- [x] Separate Binder/hwbinder/vndbinder context managers and close-flush returns; keep in-flight ownership while letting the upstream pool detach. Fit complete Framework proc-map snapshots within a declared text bound without truncation.
- [x] Connect Binder to epoll with process/thread-specific readiness, nested/edge/one-shot notification, non-consuming snapshots and close cleanup.
- [x] Add Init-selected Linux launch profiles with distinct UID/GID, matching auxiliary-vector/signal/Binder identities and explicit context-manager domain authority.
- [x] Add timerfd expiration accounting and event waits; supply bounded ppoll readiness for existing files, timers, Binder and epoll.
- [x] Start the original ServiceManager with Init-issued service grants, authenticated Binder security contexts and a live shared readiness property; verify original NDK lookup/ping, denied property spoofing and full teardown.
- [x] Register an owned native runtime provider with the original ServiceManager; verify real calls/caller identity, distinct maintenance authority, death notifications, stale references and rediscovery after Init reaps/restarts the provider.
- [x] Run the original Framework Java client stack against a native provider using a reusable Java binding, authentic caller identity, denied maintenance/replacement, Binder-worker-to-main-Looper death delivery, rediscovery and normal VM cleanup; bound per-process mapping metadata for concurrent ART/services.
- [x] Enter original ActivityThread, admit its IApplicationThread through native UID/profile/sequence policy, dispatch a main-Looper callback, reject foreign attachment and reclaim the supervised process after real Binder death.
- [x] Verify the original Framework parser, installed package queries, application shared memory, main-Looper binding, and the signed Counter application's own DEX and Chinese resource lookup on a temporary disk.
- [x] Accept [VIEW, SEND and SEARCH requests](docs/milestones/androidbox/APK_PREVIEW.md#open-an-app-with-a-request) through a signed APK's public DEFAULT filters. Check delivery before onCreate, open the original SDK contact detail and verify a shared note across save, clear and restore.
- [x] Launch the installed MAIN/LAUNCHER with a platform client transaction, supervise Activity callbacks and exercise its View hierarchy with a software preview and virtual tablet input.
- [x] Verify app-specific emulated storage, quota, Android volume discovery and isolation of external files, cache, OBB and media.
- [x] Track up to [96 APK worker threads](docs/milestones/androidbox/APK_BINDING.md#thread-capacity) with bounded Binder client records, wide wake masks, high-water diagnostics and cleanup.
- [x] Dispatch [explicit manifest broadcasts](docs/milestones/androidbox/APK_PREVIEW.md#explicit-manifest-receivers) in the current process, preserve PendingIntent identifiers and allow plain sends to absent peer packages to finish without delivery.
- [x] Support single-user restriction queries, fixed UI mode and an empty widget host. Widget installation, RemoteViews and device policy management remain open.
- [x] Implement immutable, session-local PendingIntent broadcasts with identity, updates, cancellation, one-shot delivery and inexact AlarmManager deadlines.
- [x] Dispatch package-local unordered broadcasts to dynamic receivers with scalar extras, deduplicated actions, and unregister cleanup.
- [x] Report a battery-free guest and verify fixed external power through BatteryManager and sticky broadcasts.
- [x] Support [opt-in saves across fresh boots](docs/milestones/androidbox/APK_PREVIEW.md#keep-files-between-launches) for the same signed installation. Verify SQLite revisions and the original OpenCalc history in a second guest.
- [x] Send virtual keyboard events to focused Android editors from an interaction script tied to the installed APKs. Verify the display updates and resulting text.
- [x] Provide a temporary package-private volume in the supervised app process and verify Android files, atomic replacement and SharedPreferences reload.
- [x] Read signed APK assets through the public NDK AssetManager and verify file changes, renames and cleanup through Android FileObserver on the temporary volume.
- [x] Apply [target SDK permission splits](docs/milestones/androidbox/APK_BINDING.md#target-sdk-permission-splits) from verified factory flags. Expose implicit declarations without granting access and compare signed APKs targeting API 32 and 36.
- [x] Read [factory Aconfig flags](docs/milestones/androidbox/APK_BINDING.md#factory-feature-flags) from the verified SDK for APK sessions. Check platform and APEX lookups with Android APIs and separate history by configuration digest.
- [x] Compare local APK receipts, capture hashes and observed API gaps with the offline report.
- [x] Admit a directory of signed base and configuration APKs and verify language and density resources plus an arm64 library loaded from three splits.
- [x] Support [install-time code modules](docs/milestones/androidbox/APK_BINDING.md#install-time-feature-modules), dependency and configuration validation, isolated class loaders and a feature-owned MAIN Activity.
- [x] Read a [preselected APKS, XAPK or unencrypted APKM](docs/milestones/androidbox/APK_BINDING.md#single-device-archives) through the same bounded split verification and installation checks as a folder.
- [x] Run a same-process [service, receiver and provider in verified code features](docs/milestones/androidbox/APK_BINDING.md#reproduce-the-isolated-loader-example) and restore a single in-session bill draft after editing.
- [x] Select [indexed APKS variants](docs/milestones/androidbox/APK_BINDING.md#indexed-apks) by SDK, ARM64 ABI, density and locale, then verify signed split names, required types and the installation digest.
- [ ] Extend split support to conditional features, asset delivery, on-demand module lifecycle and other targeting dimensions.
- [x] Inspect local APK identity, code, permissions and launcher candidates before boot and check the selected digest again at build time.
- [x] Install same-process private providers before Application startup, validate publication, and query local data through ContentResolver.
- [x] Admit same-process exported provider metadata without cross-app access. Support session ContentObserver callbacks, dynamic action-only receiver registration and TextClock attachment.
- [x] Deliver a one-shot elapsed alarm to the main Looper after cancellation and replacement. Check partial wake-lock ownership, thermal status callbacks, package-local process queries and foreground HandlerThread priority.
- [x] Provide foreground-only JobScheduler and ShortcutManager behavior. Decline submissions, report empty lists and verify namespace queries and cancellation.
- [x] Verify explicit same-process service starts and bindings, repeated starts, stopSelfResult, shared and null Binder publications, rebind and session teardown.
- [ ] Add process-independent alarm delivery, long-lived background policy, foreground services and cross-process service connections.
- [x] Add a [local touch keyboard](docs/milestones/androidbox/APK_PREVIEW.md#touch-keyboard) to Android editors and exercise mixed typing, correction and candidate selection through virtual tablet gestures.
- [x] Connect software windows to Android 16 editor focus, restart and dismissal. Verify [application-controlled keyboard visibility](docs/milestones/androidbox/APK_MATRIX.md#app-controlled-keyboard) in the notebook and original SDK Contacts.
- [x] Compose [Japanese romaji and Korean two-set input](docs/milestones/androidbox/APK_PREVIEW.md#japanese-and-korean) through Android InputConnection. Publish the docked keyboard height to attached Views and verify app-visible inset changes and multilingual text inside the notebook.
- [x] Offer offline Mandarin Pinyin selection, paging and cancellation in ordinary Android text editors, with mixed Chinese and English clipboard and SQLite coverage.
- [x] Route physical keyboard input to focused Android editors and exercise typing, correction, save, clear and restore in a signed API 35 notebook.
- [x] Complete ordered pause, stop and destroy with Android Back and Activity.finish for a single resumed foreground task.
- [x] Implement [copy-on-write file mappings](docs/milestones/androidbox/APK_PREVIEW.md#private-file-mappings) for app data and memfd. Verify Java FileChannel views, JNI, system call writes, seals, discard, truncation and regrowth.
- [x] Exercise Android SQLite WAL transactions, rollback, reopen and version navigation with single-process byte range locks and shared non-executable private file mappings.
- [x] Admit explicit same-package Activity launches, retain the stopped root, close a child with Android Back and restore the original window and count.
- [x] Queue a same-process launch during onCreate, validate a forwarded MAIN Intent, destroy the finishing entry before replacing the root and distinguish an app closing before the first frame from a visible run.
- [x] Pass bounded scalar Intent extras to the child, verify caller identity and deliver both cancellation and a successful Activity result to the originating root.
- [x] Resolve the selected icon through its installed MAIN filters and query plain explicit same-package destinations without granting launch authority.
- [x] Resolve same-process explicit service, receiver and provider queries through typed Android results. Keep component discovery separate from execution rights.
- [x] Keep a bounded stack of stopped Activities, deliver results to the immediate caller and restore keyboard focus, selection and state on return.
- [x] Pass a [local content address](docs/milestones/androidbox/APK_PREVIEW.md#local-content-addresses) with scalar extras to an explicit child Activity. Read the saved record, copy fields inside the session and restore the parent.
- [x] Resolve a [package-directed Activity action](docs/milestones/androidbox/APK_PREVIEW.md#package-directed-activities) from verified default filters, preserve scalar extras and caller identity and reject ambiguous destinations.
- [x] Reuse a live [singleTask root](docs/milestones/androidbox/APK_PREVIEW.md#returning-to-the-task-root) on explicit or package-directed requests. Compare the delivered flags and UI against the Android SDK.
- [x] Deliver a [new Intent to the foreground Activity](docs/milestones/androidbox/APK_PREVIEW.md#reusing-the-foreground-activity) through singleTop or an explicit flag. Preserve the same task token, window and original result recipient.
- [x] Retire the caller of a pending same-task Activity launch and promote its successor after ordered lifecycle callbacks.
- [x] Open and browse a read-only [temporary album](docs/milestones/androidbox/APK_PREVIEW.md#temporary-photo-album) through MediaStore and file paths in Fossify Gallery.
- [ ] Support broader Intent resolution, additional launch modes, multiple tasks and lifecycle recovery after process death.
- [x] Expose the virtual keyboard and touch device through Android InputManager, supply a queryable US key map for platform menus and editors, and verify input metadata before the first frame.
- [x] Serve a session-only Android plain-text clipboard with change listeners. Verify copy, cut, paste, undo and redo through the real editor.
- [x] Post and replace opt-in Android notifications, inspect active records, invoke same-package immutable broadcast actions and dismiss by gesture.
- [x] Supply visible display bounds for anchored menus and edit an existing local copy through the original TextPad overflow menu.
- [x] Return ordered read-only files via the system picker. Create, rewrite, reopen and export one temporary document in the original TextPad editor.
- [ ] Support folders, cross-session grants, more document providers and additional notification actions and styles.
- [x] Admit bounded, ungrouped notification channel metadata and verify list, readback and deletion. Block posting and bypass-DND requests in the unprivileged foreground profile.
- [x] Render Android text toasts in the software preview, deliver callbacks after presentation and check cancellation and expiry.
- [x] Report a full-screen window frame, dispatch Android insets and verify keyboard focus, button activation and touch handoff on the software display.
- [x] Composite application PopupWindow decor trees on the software display and check focused Back, confirmation by touch and restoration of underlying Activity content.
- [x] Account for APK, split and native-library installation sizes and select a bounded larger guest archive only when required.
- [x] Load immutable rootfs file pages on demand for large APK-session mappings. Keep eager verifier windows and report file page faults separately from anonymous refaults.
- [x] Propagate a validated Android time zone and locale through system properties, package parsing, Activity launch and capture receipts.
- [ ] Complete window registration, native surfaces, frame scheduling, focus, input dispatch and IME integration.
- [x] Compare host and Framework signer sets, expose verified certificates, device features and self-only package identity, and deliver an asynchronous denied permission result for the offline profile.
- [x] Support Android offline connection-state, default-network callbacks, zero-traffic statistics and AppOps checks. Enforce the declared ACCESS_NETWORK_STATE grant separately from Internet access.
- [x] Support a [single user with no accounts](docs/milestones/androidbox/APK_PREVIEW.md#user-profile), asynchronous account discovery, no cross-profile targets, permission-checked sync state and per-session component settings.
- [ ] Extend service grants into CoreSystem-owned dynamic application policy and integrate managed Framework providers with resident supervision and application lifecycle.
- [x] Support anonymous pipes and AF_UNIX socket pairs, readiness, EOF, worker wakeups and Android ParcelFileDescriptor error delivery.
- [x] Connect Android INTERNET permission decisions to [process-private IPv4 and IPv6 stream sockets](docs/milestones/androidbox/APK_BINDING.md#process-private-loopback). Confirm Java client/server exchange, undeclared permission denial and unreachable external destinations.
- [x] Allow an authorized APK to reach [one explicit TCP service](docs/milestones/androidbox/APK_BINDING.md#one-tcp-service) through virtio. Check both sides of a [live HTTP exchange](docs/milestones/androidbox/APK_PREVIEW.md#local-message-board) with a temporary loopback server.
- [x] Support [one pinned service name](docs/milestones/androidbox/APK_BINDING.md#host-names-and-https) through Android getaddrinfo, expose the local SDK's Conscrypt system roots and verify HTTPS, SNI and rejection of an unmapped name in a temporary guest.
- [x] Allow up to 16 [explicit service mappings](docs/milestones/androidbox/APK_BINDING.md#multiple-services) and check a [cross-host HTTPS redirect](docs/milestones/androidbox/APK_MATRIX.md#https-redirect-and-android-traffic-counts) against Android TrafficStats, kernel and host counters.
- [x] Publish the [mapped Android test network](docs/milestones/androidbox/APK_BINDING.md#virtual-android-network) to authorized apps, deliver default callbacks and verify [Network.openConnection](docs/milestones/androidbox/APK_MATRIX.md#default-network-callbacks-and-explicit-https-sockets) through both legs of an HTTPS redirect.
- [x] Bind a verified APK identity to fixed launch permissions at boot so compatible sessions can reuse the kernel across apps. Record the boot identity, launch policy and kernel digests.
- [x] Support select and pselect through the arm64 pselect6 ABI, including signal masks and remaining-time writeback for pselect6 and ppoll.
- [ ] Extend readiness to other devices and implement clock-change cancellation, alarm wakeups and native power policy.
- [x] Run an unmodified managed APK through ActivityThread and Framework. The local Android 16 SDK Paint Activity installs its two private providers, draws its own canvas and receives a tablet stroke.
- [x] Run [original OpenCalc 3.2.1](docs/milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts), check both live and committed results and offer package-bound scripts for other trusted offline APKs.
- [x] Run unmodified Google Clock 7.5 from the SDK product partition. Check the local time screen, stopwatch start, elapsed time, pause and reset, timer keypad and lifecycle completion.
- [x] Attach one software-rendered decor hierarchy to the original Android 16 ViewRootImpl, deliver focus and MotionEvents, and verify detachment. System composition and IME remain open.
- [x] Run a JNI/native-library APK with W^X, RELRO, randomized library mapping and process-level failure isolation checks on fresh guests.
- [ ] Bridge packages, permissions, windows/input, storage, networking, and media in order.
- [x] Build a local API-gap index from verified package receipts and guest behavior. Group diagnostics by target API and keep failures alongside successful attempts.
- [x] Serve [role and spell checker queries](user/android-runtime/manager/README.md#roles-and-spelling) for the single offline user. Check dialer availability and membership, enabled checkers, current checker and subtype.
- [x] Add an [opt-in temporary address book](docs/milestones/androidbox/APK_PREVIEW.md#temporary-address-book) with manifest-based permission checks, transactional provider operations and observer delivery.
- [x] Split large verified installation records across bounded Binder transactions and validate a three-part handoff for the original SDK Google Contacts APK.
- [x] Run [original SDK Contacts](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts) with an empty temporary provider. Exercise the main list and Organize tab through the QEMU tablet.
- [x] Import [temporary vCards](docs/milestones/androidbox/APK_PREVIEW.md#import-selected-vcards) transactionally and check search and clear in SDK Contacts with Android keyboard input.
- [x] Open a sample contact in the original SDK app, verify the name, phone and email are rendered, and use Back to return to the list.
- [x] Provide [temporary AppSearch](user/android-runtime/manager/README.md#temporary-appsearch) and exercise prefix search, paging, ID lookup and selection of an older [notebook revision](docs/milestones/androidbox/APK_PREVIEW.md#find-a-saved-version).
- [x] Check PhoneLookup aggregate IDs and removal of stale normalized numbers after edits and deletion.
- [x] Record [eight Android 16 workflows](docs/milestones/androidbox/APK_MATRIX.md) with the same Framework and launch policy, two kernel archive capacities, package versions, target SDKs, tested actions and remaining blockers.
- [ ] Expand the versioned compatibility matrix with additional unmodified APKs and reproduce the remaining gaps across device builds.

### P5: Platform capabilities

- [ ] Networking: IPv4/IPv6, DNS, TLS, Wi-Fi, VPN, hotspot, firewall, and per-app accounting.
- [ ] Media: audio focus, recording/playback, codecs, cameras, Bluetooth audio, and permission indicators.
- [ ] Telephony: SIM/eSIM, modem interfaces, calls, SMS, emergency calling, and regulatory requirements.
- [ ] Power: suspend/resume, DVFS, thermal policy, background freezing, alarms, and battery accounting.
- [ ] Security: verified boot, file-based encryption, Keystore/hardware keys, policy enforcement, vulnerability response, and secure OTA.
- [ ] Data: multiple users, backup/recovery, quotas, media library, uninstall erasure, and privacy export.

### P6: Hardware and release

- [ ] Select the first development device explicitly before planning BSP, bootloader, device tree, HAL, display/GPU, touch, storage, networking, audio, cameras, sensors, and modem support.
- [ ] Obtain authorization before connecting, unlocking, flashing, or modifying physical devices.
- [ ] Implement recovery, A/B OTA, rollback protection, factory reset, and unbricking procedures.
- [ ] Validate power, thermals, standby, calls, cameras, network switching, and actual power-loss recovery on hardware.
- [ ] Define a daily-use release only after security review, soak testing, compatibility, performance, and upgrade matrices pass.

## 6. Single-owner interfaces

| Product fact | Owner | Native/Android access |
| --- | --- | --- |
| App identity and package version | Core System catalog | Native API / Package bridge |
| Permission decision | Core System policy | Capabilities / Permission bridge |
| Windows and surfaces | Display Server | Native / Android Surface APIs |
| Input focus | Input Server | Events / Input bridge |
| Application data | Storage Server | Storage API / Scoped-storage bridge |
| Network policy | Network service | Socket policy / Connectivity bridge |
| Audio and camera state | Media service | Native / Android media APIs |
| Logs and audit timeline | Runtime observability | Shared event format with separate access policies |

A second writable copy requires an ADR explaining consistency, recovery, and authority. Prefer querying or referencing the owner.

## 7. Consolidation and removal criteria

Remove an old module, feature, protocol, or implementation only when all conditions hold:

1. Success and failure semantics are fully covered.
2. Capabilities, identities, resource bounds, and durable recovery remain intact.
3. Old profiles, parent ABIs, disk recovery, and at least one negative security gate pass.
4. Observable outputs have an explicit migration mapping and faults remain diagnosable.
5. No product binary, fixture, or documentation still needs the old interface.
6. The removed code is duplicate implementation, a compatibility facade, or test scaffolding, not required product functionality.

Candidates include duplicated gate logic, disconnected historical demos, migrated state-machine/checksum/recovery code, obsolete milestone aliases, and redundant planning templates. Preserve security-negative tests, crash/power-loss recovery tests, compatibility evidence, required decoders within their support window, isolation boundaries, Android runtime semantics, and hardware boot/BSP/HAL requirements.

## 8. Definition of done

- Code and documentation agree on interfaces, ABI versions, and capability boundaries.
- Relevant host tests, static checks, and QEMU/device gates pass.
- At least one failure path is verified; security work includes permission-denial and identity-spoofing negatives.
- Persistent work covers reboot/torn-write/power-loss models; UI work covers screenshots, semantics, and hit testing.
- Evidence paths, commands, summaries, and limitations are recorded without presenting a subset as general compatibility.
- External dependencies, network/AOSP acquisition, SDK modifications, and physical-device operations have explicit authorization.
