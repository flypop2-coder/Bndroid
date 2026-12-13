# Project milestones

This index follows the milestone locations established on GitHub. English pages summarize historical scope; original multilingual evidence remains available in the [source archive](docs/archive/README.md). For the former long-form overview, see [the complete original milestone log](docs/archive/originals/PROJECT_MILESTONES.txt).

[TODO.md](TODO.md) is the sole forward-looking roadmap. [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) summarizes implemented behavior. Historical evidence does not imply that an old preview process is still running or that every historical gate was rerun for the latest publication.

## Current UI and graphics

- [Settings, Display, and Accessibility](docs/milestones/ui/SETTINGS_DISPLAY_UI.md): grouped settings, appearance, contrast, and guarded-stack regression.
- [Mapped buffers and region rendering](docs/milestones/ui/MOBILE_MAPPED_BUFFERQUEUE.md): mapped double buffering, BufferPresent v6, copied-layer savings, chrome reuse, and cancellation recovery.
- [Current session interactions](IMPLEMENTATION_STATUS.md#session-owned-interactions): minute clocks, lock notifications, and Overview gestures/icons.

## AndroidBox history

| Milestone | Recorded scope |
| --- | --- |
| [ActivityThread startup](docs/milestones/androidbox/ACTIVITY_THREAD_0.md) | Original application-thread registration, native launch admission, main-Looper callback and supervised death cleanup; APK binding remains open |
| [Local APK](docs/milestones/androidbox/ANDROIDBOX_LOCAL_APK.md) | Local APK ingestion and early compatibility evidence |
| [APK Install-0](docs/milestones/androidbox/ANDROIDBOX_APK_INSTALL_0.md) | Durable bounded package installation |
| [APK Update-0](docs/milestones/androidbox/ANDROIDBOX_APK_UPDATE_0.md) | Persistent package updates |
| [APK Uninstall-0](docs/milestones/androidbox/ANDROIDBOX_APK_UNINSTALL_0.md) | Persistent removal and recovery |
| [Restart-0](docs/milestones/androidbox/ANDROIDBOX_RESTART_0.md) | Authorized AndroidApp worker recovery, ABI 48 |
| [Scene-RPC-2](docs/milestones/androidbox/ANDROIDBOX_SCENE_RPC_2.md) | Bounded scene transfer, ABI 49 |
| [MultiAction-3](docs/milestones/androidbox/ANDROIDBOX_MULTIACTION_3.md) | Two real APK callbacks, ABI 50 |
| [APK Envelope-4](docs/milestones/androidbox/ANDROIDBOX_APK_ENVELOPE_4.md) | Bounded common APK ZIP envelopes, ABI 51 |
| [Runtime Uninstall-1](docs/milestones/androidbox/ANDROIDBOX_RUNTIME_UNINSTALL_1.md) | Settings-driven removal, ABI 52 |
| [Runtime Install-2](docs/milestones/androidbox/ANDROIDBOX_RUNTIME_INSTALL_2.md) | Confirmed install/update/reinstall, ABI 53 |
| [Manifest Catalog-3](docs/milestones/androidbox/ANDROIDBOX_MANIFEST_CATALOG_3.md) | Component and permission catalog, ABI 54 |
| [MultiPackage-4](docs/milestones/androidbox/ANDROIDBOX_MULTIPACKAGE_4.md) | Two-package storage and recovery, ABI 55 |
| [Icon Resources-5](docs/milestones/androidbox/ANDROIDBOX_ICON_RESOURCES_5.md) | Verified APK icons, ABI 56 |
| [Activity UI-6](docs/milestones/androidbox/ANDROIDBOX_ACTIVITY_UI_6.md) | Clean application content and Settings diagnostics |
| [Density Icons-7](docs/milestones/androidbox/ANDROIDBOX_DENSITY_ICONS_7.md) | mdpi selection and normalization, ABI 57 |
| [DEX Methods-8](docs/milestones/androidbox/ANDROIDBOX_DEX_METHODS_8.md) | Bounded static helper calls, ABI 58 |
| [DEX Instance-9](docs/milestones/androidbox/ANDROIDBOX_DEX_INSTANCE_9.md) | Private instance helper calls, ABI 59 |
| [Activity Fields-10](docs/milestones/androidbox/ANDROIDBOX_ACTIVITY_FIELDS_10.md) | Retained TextView references, ABI 60 |
| [Activity State-11](docs/milestones/androidbox/ANDROIDBOX_ACTIVITY_STATE_11.md) | Retained integer state, ABI 61 |
| [String Text-12](docs/milestones/androidbox/ANDROIDBOX_STRING_TEXT_12.md) | Literal String text updates, ABI 62 |
| [String Builder-13](docs/milestones/androidbox/ANDROIDBOX_STRING_BUILDER_13.md) | Dynamic counter strings, ABI 63 |
| [Layout Row-14](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_ROW_14.md) | Horizontal layout rows, ABI 64 |
| [Layout Weight-15](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_WEIGHT_15.md) | Integer-weighted Buttons, ABI 65 |
| [Layout Spacing-16](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_SPACING_16.md) | Uniform dp padding/margins, ABI 66 |
| [Layout Directional-17](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_DIRECTIONAL_17.md) | Per-side padding/margins, ABI 67 |
| [Layout Size-18](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_SIZE_18.md) | Exact positive integer dp dimensions, ABI 68 |
| [Layout Mixed-19](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_MIXED_19.md) | Fixed-and-weighted horizontal Buttons, ABI 69 |
| [Linux arm64 entry](docs/milestones/androidbox/LINUX_ARM64_ENTRY.md) | NDK static ELF, Linux startup/syscall subset, native process cleanup, ABI 70; no Bionic or ART startup |
| [Bionic Static-0](docs/milestones/androidbox/BIONIC_STATIC_0.md) | Unmodified NDK Bionic startup, ELF TLS, Scudo, sparse memory, stdio and exit handlers; no ART or general APK execution |
| [Bionic Dynamic-0](docs/milestones/androidbox/BIONIC_DYNAMIC_0.md) | Upstream Android linker, shared Bionic, plugin loading and immutable runtime files |
| [Bionic Threads-0](docs/milestones/androidbox/BIONIC_THREADS_0.md) | Real pthreads, futexes, shared ownership and thread-group cleanup |
| [ART Frontend-0](docs/milestones/androidbox/ART_FRONTEND_0.md) | Unmodified ART frontend and low-address memory prerequisites |
| [ART Process-0](docs/milestones/androidbox/ART_PROCESS_0.md) | Process/VM metadata, stack guards, remapping, runtime files and namespace-based native initialization; managed startup still incomplete |
| [ART Signals-0](docs/milestones/androidbox/ART_SIGNALS_0.md) | Real AArch64 signals, futex requeue, realtime clocks and two managed Java execution/cleanup cycles; APK/Framework acceptance remains incomplete |
| [ART Managed-0](docs/milestones/androidbox/ART_MANAGED_0.md) | Signed APK DEX/JNI loading, Java threads, GC, native callbacks and real anonymous discard/demand-zero memory; ActivityThread/Framework remain incomplete |
| [Framework Frontend-0](docs/milestones/androidbox/FRAMEWORK_FRONTEND_0.md) | Original app_process/AndroidRuntime frontend, CFI-compatible fixed relocation and immutable boot properties; managed Framework entry still fails at code-cache initialization |
| [Binder Transport-0](docs/milestones/androidbox/BINDER_TRANSPORT_0.md) | Concurrent Bionic byte transactions/replies/death, read-only receive buffers and complete cleanup; Framework reaches Parcel/Bundle, while Looper and service integration remain incomplete |
| [Framework Looper-0](docs/milestones/androidbox/FRAMEWORK_LOOPER_0.md) | Real eventfd/epoll, isolated Binder device domains, close-flush semantics and complete proc maps; two upstream Framework Parcel/Looper/cross-thread wake cycles with normal VM shutdown |
| [Binder Objects-1](docs/milestones/androidbox/BINDER_OBJECTS_1.md) | Strong/weak object translation, connection-scoped handles, reference/death ownership and nested callbacks; FD/service integration remains open |
| [Binder Files-2](docs/milestones/androidbox/BINDER_FILES_2.md) | Flat FD transfer, atomic receive/rollback, cross-process memory-file lifetime and Binder epoll readiness; service/policy integration remains open |
| [Service Bootstrap-0](docs/milestones/androidbox/SERVICE_BOOTSTRAP_0.md) | Init-selected executables/identities, Binder manager authority, timerfd/ppoll and verified original service inputs; original ServiceManager acceptance remains open |
| [Service Policy-1](docs/milestones/androidbox/SERVICE_POLICY_1.md) | Original ServiceManager startup, native service authority, authenticated Binder SIDs and shared property publication; original lookup/ping and denied spoofing |
| [Service Bridge-2](docs/milestones/androidbox/SERVICE_BRIDGE_2.md) | Supervised native service provider with caller identity, authorization, death and restart |
| [Framework Service-3](docs/milestones/androidbox/FRAMEWORK_SERVICE_3.md) | Android Java Binder client on the main Looper and native service rediscovery |
| [ActivityThread attachment](docs/milestones/androidbox/ACTIVITY_THREAD_0.md) | Authenticated app attachment and original handler acknowledgement |
| [APK binding](docs/milestones/androidbox/APK_BINDING.md) | Signed package admission, Application startup and private content providers |
| [APK preview](docs/milestones/androidbox/APK_PREVIEW.md) | SDK Paint and Clock, SQLite notes, arm64 JNI, keyboard input, launch handoff and nested Activity results |
| [Third-party APK interaction](docs/milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts) | Original OpenCalc, digest-bound tap sequences and TextView checks |
| [Android APK compatibility matrix](docs/milestones/androidbox/APK_MATRIX.md) | Eight workflows on one Android 16 build with four unmodified applications, four repository examples and separate permission and Play services diagnostics |
| [Components in Android features](docs/milestones/androidbox/APK_BINDING.md#reproduce-the-isolated-loader-example) | Independent feature contexts for a private provider, explicit service and manifest receiver with a complete draft save and restore |
| [Package-directed Activities](docs/milestones/androidbox/APK_PREVIEW.md#package-directed-activities) | Verified manifest filters, unique destination selection, live component settings and nested result delivery |
| [Touch keyboard](docs/milestones/androidbox/APK_PREVIEW.md#touch-keyboard) | Android editor connection, touch-only Latin and Chinese typing, correction, gesture capture and keyboard dismissal |
| [APKS device selection](docs/milestones/androidbox/APK_BINDING.md#indexed-apks) | Compare SDK, ABI, language and density targets with the temporary guest, then verify selected APKs and required split types |
| [Single-device APK archives](docs/milestones/androidbox/APK_BINDING.md#single-device-archives) | Host inspection of APKS, XAPK and APKM, plus an end-to-end four-APK install from APKS |
| [Local demo launcher](Bndroid.command) | Chinese menu for interactive and captured sessions, supplied APKs and offline evidence review |

## Historical OS design records

- [Bndroid OS 3000](docs/milestones/Bndroid_OS_3000.md)
- [Bndroid OS 10000](docs/milestones/Bndroid_OS_10000.md)
- [Bndroid OS 30000](docs/milestones/Bndroid_OS_30000.md)
- [Bndroid OS 120000](docs/milestones/Bndroid_OS_120000.md)

These records contain both historical proposals and implementation evidence. Use the current roadmap to determine future priorities, and reproduce the relevant profile's gate before claiming a new validation result.
