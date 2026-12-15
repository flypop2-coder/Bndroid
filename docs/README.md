# Documentation

Public Markdown documentation is maintained in English. Paths already established on GitHub remain the canonical locations for historical milestones.

## Start here

- [Project overview](../README.md)
- [Desktop, gestures and smoke checks](DEMO.md)
- [Android Control Center and task restoration](milestones/androidbox/APK_PREVIEW.md#phone-gestures)
- [Signed Android APKs, temporary disks and local app demos](milestones/androidbox/APK_PREVIEW.md)
- [Open a read-only file in an Android app](milestones/androidbox/APK_PREVIEW.md#open-a-read-only-file)
- [Start an APK with VIEW, SEND or SEARCH](milestones/androidbox/APK_PREVIEW.md#open-an-app-with-a-request)
- [Package-directed Activity lookup, launch and results](milestones/androidbox/APK_PREVIEW.md#package-directed-activities)
- [Reusing the foreground Activity with singleTop](milestones/androidbox/APK_PREVIEW.md#reusing-the-foreground-activity)
- [Android 16 factory feature flags](milestones/androidbox/APK_BINDING.md#factory-feature-flags)
- [Private file mappings in Java and native code](milestones/androidbox/APK_PREVIEW.md#private-file-mappings)
- [Find and restore a saved note](milestones/androidbox/APK_PREVIEW.md#find-a-saved-version)
- [Touch keyboard, Chinese candidates and editor shortcuts](milestones/androidbox/APK_PREVIEW.md#touch-keyboard)
- [Android APK compatibility matrix and reproducible workflows](milestones/androidbox/APK_MATRIX.md)
- [Original SDK Google Contacts](milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts)
- [Import a local vCard file for one run](milestones/androidbox/APK_PREVIEW.md#import-selected-vcards)
- [Keep Android app files between launches](milestones/androidbox/APK_PREVIEW.md#keep-files-between-launches)
- [Xiaomi Civi 4 Pro, Camera2 and the hardware demo](milestones/androidbox/CHENFENG.md)
- [Temporary contacts and the contact card](milestones/androidbox/APK_PREVIEW.md#temporary-address-book)
- [Feature APKs and the four-APK bill splitter](milestones/androidbox/APK_BINDING.md#install-time-feature-modules)
- [Automatic APKS selection for API 36, arm64, density and locale](milestones/androidbox/APK_BINDING.md#indexed-apks)
- [Single-device APKS, XAPK and APKM archives](milestones/androidbox/APK_BINDING.md#single-device-archives)
- [Host names and HTTPS](milestones/androidbox/APK_BINDING.md#host-names-and-https), [local message board](milestones/androidbox/APK_PREVIEW.md#local-message-board), [multiple TCP services](milestones/androidbox/APK_BINDING.md#multiple-services) and [Android network callbacks](milestones/androidbox/APK_BINDING.md#virtual-android-network)
- [Application-local IPv4 and IPv6 streams](milestones/androidbox/APK_BINDING.md#process-private-loopback)
- [Third-party OpenCalc and interaction scripts](milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts)
- [Whitepaper](../WHITEPAPER.md)
- [Roadmap](../TODO.md)
- [Implementation status](../IMPLEMENTATION_STATUS.md)
- [Milestone index](../PROJECT_MILESTONES.md)

## Directory layout

| Location | Contents |
| --- | --- |
| Repository root | Project entry points, contribution policies, licenses, and build configuration |
| `docs/milestones/` | Historical OS design milestones |
| `docs/milestones/androidbox/` | AndroidBox compatibility milestones |
| `docs/milestones/ui/` | Mobile UI and graphics evidence summaries |
| `docs/assets/` | Published documentation images |
| `docs/decisions/` | Current architecture and integration decisions |
| `docs/archive/originals/` | Verbatim original-language historical records in text format |
| `crates/bndr-ui/assets/` | UI font binary asset |
| `target/` (ignored) | Local build outputs, logs, and generated evidence |
| `.bndroid/` (ignored) | Acquired runtime inputs and new ART/Bionic evidence, independent of Cargo cleanup |

## Current UI and compatibility work

- [Settings, Display, and Accessibility](milestones/ui/SETTINGS_DISPLAY_UI.md)
- [Mapped buffering and region rendering](milestones/ui/MOBILE_MAPPED_BUFFERQUEUE.md)
- [AndroidBox Layout Mixed-19, ABI 69](milestones/androidbox/ANDROIDBOX_LAYOUT_MIXED_19.md)
- [Native arm64 entry and Linux ABI subset, ABI 70](milestones/androidbox/LINUX_ARM64_ENTRY.md)
- [Real static Bionic startup and native runtime checks](milestones/androidbox/BIONIC_STATIC_0.md)
- [Android dynamic linker, shared Bionic, and runtime files](milestones/androidbox/BIONIC_DYNAMIC_0.md)
- [Bionic threads, futex synchronization, and group cleanup](milestones/androidbox/BIONIC_THREADS_0.md)
- [ART frontend loading and low-address memory](milestones/androidbox/ART_FRONTEND_0.md)
- [ART process metadata, runtime files and native initialization](milestones/androidbox/ART_PROCESS_0.md)
- [ART signals, synchronization and first managed Java execution](milestones/androidbox/ART_SIGNALS_0.md)
- [ART managed threads, garbage collection and JNI from an APK](milestones/androidbox/ART_MANAGED_0.md)
- [ART shared code-cache backing and boot metadata](milestones/androidbox/ART_MEMFD_0.md)
- [Framework runtime JNI dependencies](milestones/androidbox/FRAMEWORK_JNI_0.md)
- [Initial Binder byte transport and Framework Parcel progress](milestones/androidbox/BINDER_TRANSPORT_0.md)
- [Framework Looper, event notification and normal VM shutdown](milestones/androidbox/FRAMEWORK_LOOPER_0.md)
- [Binder objects, handle ownership and nested callbacks](milestones/androidbox/BINDER_OBJECTS_1.md)
- [Binder file transfer, shared-memory ownership and epoll](milestones/androidbox/BINDER_FILES_2.md)
- [Original ServiceManager, native service grants and live readiness properties](milestones/androidbox/SERVICE_POLICY_1.md)
- [Original ActivityThread registration and native launch admission](milestones/androidbox/ACTIVITY_THREAD_0.md)
- [System-service launch identities, timerfd and ppoll](milestones/androidbox/SERVICE_BOOTSTRAP_0.md)

Historical pages report their original profile and validation date, not universal compatibility or a fresh test run. See [the archive policy](archive/README.md) for source preservation.
