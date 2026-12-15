# Supervised APK startup

The `framework-apk` profile runs one local application in an isolated Bndroid VM.
The default mode stops after the Application lifecycle check. The optional
[Activity and preview modes](APK_PREVIEW.md) continue into the launcher.
The mobile UI demo uses a separate AndroidBox path.

## Running the profile

The [Rust userspace workspace](../../../user/android-runtime/README.md)
links the manager, controller and package stage against the Android ABI.
Rustup installs `aarch64-unknown-none` and `aarch64-linux-android` through
`rust-toolchain.toml`. To repair an existing toolchain use
`rustup target add aarch64-unknown-none aarch64-linux-android`.
The host reads the SDK's Binder interfaces directly from verified DEX files.
The kernel workspace has no JNI dependency.

The command uses existing SDK files on the host. It needs the repository's
Rust toolchain, QEMU AArch64, Python 3.10+, a JDK, Android platform 36,
build-tools 36.1.0, NDK 27.1.12297006, the arm64 API 36.1 Play Store system
image, and the extraction tools in [the fixture guide](../../../fixtures/art-runtime/README.md).
The first preparation also needs the SDK emulator, adb, EROFS utilities
(`dump.erofs`, `fsck.erofs`) and `debugfs`. Set `ANDROID_SDK_ROOT` if the SDK
is outside `~/Library/Android/sdk`. Run one build at a time from the repo root.

```sh
scripts/run-android-apk.sh
scripts/run-android-apk.sh /absolute/path/to/local-signed.apk
```

On Apple Silicon, QEMU builds with HVF support can run the same check with
the host CPU and the virtual timer.

```sh
BNDROID_ART_ACCEL=hvf scripts/run-android-apk.sh
```

If the Framework and services are already available, the runner only
extends missing APK inputs. In particular standard View clicks use
StatsLog to classify gestures. The local extraction includes the source
statsd APEX's libstats_jni.so and checks the ELF dependency graph even
though Android loads the entry point by name. No telemetry service or
network endpoint is added.

The APK closure also includes the platform's SoundPool, media and
audio-effect JNI bridges. The system image supplies the public Camera2
NDK, AAudio, OpenSL ES, OpenMAX AL, Media NDK and Vulkan client libraries.
The launcher verifies the source and dependency graph before exposing
public names. Loading a client library does not provide a working HAL.
See [the current device checks](CHENFENG.md).

With no supplied APK, the script compiles the small [Counter app](../../../fixtures/art-runtime/app)
and signs it with the repository's test-only key. The app uses public SDK
APIs. Its Application callback checks a localized resource, installed package
and launcher information, UID, APK code path, class loader and main Looper.
The optional preview also runs the launcher Activity and its controls.

Each run gets a new directory under `.bndroid/art-runtime/check.*`, including
`rootfs.json`, `rootfs.launch`, `serial.log`, `qemu.log` and `summary.json`.
The default [reusable kernel](#reusable-apk-kernel) also records `rootfs.identity`.
The storage device uses a temporary overlay.
[App-private files](APK_PREVIEW.md#temporary-application-files) live in
guest memory and expire with the app by default. A [named profile](APK_PREVIEW.md#keep-files-between-launches)
can restore saved files in a new app process. Android [FileObserver](APK_PREVIEW.md#watching-application-files)
can watch these paths. The APK class loader can use the verified
[NDK asset API](APK_PREVIEW.md#native-library-checks) in libandroid.so.
The APK cache imports libjnigraphics.so and its dependency graph from
the same verified system image. The public NDK library list also exposes
the already verified native window, EGL and GLES libraries for app JNI
dependencies. Display composition remains software-only.
The runner compares the base
image before and after execution. By default the runner releases the generated
rootfs archive and temporary disk on exit. Set `BNDROID_KEEP_RUNTIME_IMAGES=1`
to retain both for debugging. The verified SDK inputs, example APK and logs
remain local. Generated artifacts are excluded from Git.
Use only trusted local applications on this experimental kernel.


The [APK SDK policy](../../../crates/bndr-sm/src/android_sdk.rs) distinguishes
[minimum and target API levels](https://developer.android.com/guide/topics/manifest/uses-sdk-element).
The custom guest requires a minimum no higher than 36 and accepts numeric
targets up to 37. An app targeting 37 keeps that value in its launch record
and still runs against the API 36 Framework. Calls requiring API 37 will
need an appropriate fallback in the application.

## Factory feature flags

APK sessions use the SDK image's Android 16 Aconfig version 2 defaults.
On the first launch after upgrading, the runner extends the existing
Framework cache. It checks the source image and runtime anchors, extracts
the tables locally and validates them before replacing the receipt.
Keep the SDK image, `dump.erofs` and `debugfs` available for that step.
Temporary partition copies can take several GiB during extraction.
The SDK image is opened read-only. The new cached data files total
184,646 bytes on build BP41.250916.009.A1.

The [input list](../../../tools/bndroid/src/boot/android16-flags.tsv)
and [Rust decoder](../../../tools/bndroid/src/boot/flags.rs)
cover the system, system_ext, product and vendor partitions and 23
active factory APEX modules that supply boot jars and flag tables.
The scheduling and sdkext boot modules have no such tables on this
build. Only the four named Aconfig files are admitted from each of
the product and vendor partitions. Guest copies use the original
bytes at the paths read by the Framework.

| Source name | Read-only guest location |
| --- | --- |
| `package.map` | `/metadata/aconfig/maps/<container>.package.map` |
| `flag.map` | `/metadata/aconfig/maps/<container>.flag.map` |
| `flag.val` | `/metadata/aconfig/boot/<container>.val` |
| `flag.info` | `/metadata/aconfig/boot/<container>.info` |

The host checks container names, types, lengths, offsets, record chains,
package references, flag indices and boolean encodings. It selects both
enabled and disabled values where available in each container, including
the Conscrypt and profiling packages previously absent during startup.
The [package parser](../../../user/android-runtime/stage/src/lib.rs)
reads each sample through Android's `AconfigPackage` before parsing the
APK. It supplies the opposite fallback value so a missing flag cannot
pass. For this SDK, 26 enabled and 19 disabled samples must agree with
the host. The `PACKAGE_STAGE_OK` record includes the count and sample
digest. The report compares the APEX package mappings logged by the
staging and application processes before attachment. Each must cover
the same 23 modules and the same package names.
The report also verifies the combined digest of all 108 sources and
their guest paths. The kernel catalog reserves 640 entries for normal APK
launches and 896 for the optional TCP profile with system certificates. The archive byte limits and temporary disk size are unchanged.

These are factory defaults. There is no runtime flag daemon, server
override or OTA staging. The phone image has no `android.xr` package
in these tables, so its missing-package warning remains visible. Device
feature declarations and permission grants are separate.

## Target SDK permission splits

For each APK session, the runner uses the verified factory values to
select the `split-permission` rules in the SDK's `platform.xml`. The
manager supplies them to Android's manifest parser in their original
order through `IPermissionManager.getSplitPermissions()`. Android
applies a rule only below its target SDK threshold. The package service
preserves the parser's `implicitPermissions` in the public
`PackageInfo.REQUESTED_PERMISSION_IMPLICIT` bits. An explicit declaration
stays explicit even if a split would also add it.

On this image the replacement of body sensor permissions is enabled.
The local network flag has no entry. An APK declaring only
`BODY_SENSORS` and `INTERNET` therefore has the following behavior.

| Target SDK | Implicit sensor declarations | Granted sensor permissions |
| --- | --- | ---: |
| 32 | `BODY_SENSORS_BACKGROUND`, `health.READ_HEART_RATE`, `health.READ_HEALTH_DATA_IN_BACKGROUND` | 0 |
| 36 | None | 0 |

The first row depends on a chain. Android adds background sensors below
API 33, then uses both sensor declarations for the API 36 rules. No
`ACCESS_LOCAL_NETWORK` permission is added in either case. Missing flags
are skipped. Permission metadata alone gives no sensor access.

Run `scripts/check-android-permission-splits.sh` to build the
[two test APKs](../../../fixtures/art-runtime/permissions) and start
each on a separate temporary disk. The same application class reads
its own package record and checks all four denials through both
`Context.checkSelfPermission` and `PackageManager.checkPermission`.
The host checks the APK digest, application process ID, target version
and normal launch evidence for each run.

## Configuration APKs

Use a folder containing `base.apk` and up to 16 matching configuration or
[feature APKs](#install-time-feature-modules) in total. Put only the APKs for one installation in that folder.
The files must be regular files directly in the folder. Names other than
`base.apk` are arbitrary. The runner reads each split name from its own
binary manifest. Supply the required configurations for US English,
320 dpi and arm64-v8a. The launcher does not select device variants from
a bundle or download missing resources.

```sh
./Bndroid.command --inspect /absolute/path/to/folder
./Bndroid.command --apk /absolute/path/to/folder
```

Per application, the total APK input limit is 128 MiB and the declared
uncompressed limit is 384 MiB. APKs and extracted native libraries together
must fit in 160 MiB. The final read-only archive includes runtime files,
installations, input files and padding. The host chooses the smallest
capacity that fits and verifies the guest's receipt.

| Actual archive | Capacity | RAM for one app | RAM for two apps |
| --- | --- | --- | --- |
| Up to 320 MiB | 320 MiB | 1 GiB | 2 GiB |
| Above 320 through 352 MiB | 352 MiB | 1 GiB | 2 GiB |
| Above 352 through 640 MiB | 640 MiB | 2 GiB | 2 GiB |

The largest configuration shares the paired profile's RAM map. Only
a paired launch enables the second application and cross-task services.
The single-application resident page cap remains 608 MiB. The host
checks matching package names, versions, signer sets and unique split
names. Base configurations use the `config.*` prefix. The host rejects DEX
files and extra components in configuration APKs, duplicate libraries
and symlink members. Each inspected file has a SHA-256
digest. A separate digest covers the base digest and ordered split names
and hashes. The launcher rechecks both before boot.

Android PackageParser reads the installed directory and verifies the
signatures of the complete package. The staging process checks the split
paths, order and absence of executable DEX flags on configuration APKs.
ActivityThread receives the split resource paths. The app sees the original resource qualifiers and the
guest uses the verified arm64 library directory. The offline report
checks the base, split records and guest's computed installation digest.

Run `python3 scripts/check-android-expanded.py` for a repeatable
large-archive check. The builder adds a 56 MiB uncompressed asset to
the local Chinese resource split **before signing it**. It creates a
temporary four-part APKS, starts the custom kernel and checks all eleven
bill steps, including draft restoration, together with the capacity
receipt. No expanded package or extra payload ships in the repository.
The normal bill demo uses the small fixture.

To build a reproducible example, run the following from the project root.

```sh
mkdir -p target
work=$(mktemp -d "$PWD/target/counter.XXXXXX")
BNDROID_ART_PROBE_DIR="$work" bash fixtures/art-runtime/build-app.sh --split-counter
./Bndroid.command --apk "$work/split-counter" --capture
```

The base contains DEX and fallback strings. Two AAPT2 resource packages
supply the English title and an xhdpi density marker. A fourth package
supplies `libcounter.so`. The fixture checks these resources, package
metadata and its JNI function during startup. A successful run writes
`COUNTER_SPLIT_OK` to the session log. As with other local APKs, capture
saves the first screen and sends no automatic taps.

## Indexed APKS

When an unencrypted `.apks` contains a root `toc.pb`, the launcher
[selects APKs](../../../tools/bndroid/src/packages/index.rs) for Android API 36,
arm64-v8a, 320 dpi and one locale. This works offline with existing SDK
tools. No additional bundletool installation or Android device is needed.
Use the same locale for inspection, execution and any package-bound flow.

```sh
./Bndroid.command --inspect /path/to/app.apks --locale zh-CN
./Bndroid.command --apk /path/to/app.apks --locale zh-CN
```

The default is `en-US` unless `BNDROID_ANDROID_LOCALE` is set.
An explicit `--locale` wins. Supported tags are `en-US`, `zh-CN`, `ja-JP` and `ko-KR`. Inspection shows the variant number,
selected and skipped counts and the selected installation digest.
The selector decodes a bounded subset of bundletool 1.18.1's
`BuildApksResult`. It compares SDK minima and alternatives, matches
the guest ABI, uses the preferred resource density and matches the
language or its fallback. The highest matching variant number wins.
A standalone APK or a base plus install-time modules may be selected.
Modules marked on-demand are skipped. Missing dependencies, unknown
targeting dimensions and malformed indexes fail before installation.
There is no automatic fallback to installing every file in the archive.

The index is limited to 512 KiB. All archive members still count against
the outer limits below, including APKs for other devices. Only selected
APKs are unpacked, checked with apksigner and installed. Their package
name, split IDs, version, signing certificates, required split types
and dependencies come from their own manifests and verification results.
The launcher compares the index's package and split IDs against these
results, then repeats selection and checks the install digest at build
time. A different locale can change that digest. A standalone base
declaring required split types also needs the matching configuration
files outside indexed mode.

Instant, SDK and asset modules, texture formats, device groups,
countries and multi-ABI conditions are outside this profile.
For unsupported targeting, provide a preselected device set instead.
Direct AAB installation and encrypted containers remain unsupported.
[Preselected XAPK inputs](#xapk-expansion-files) can include expansion files.

## Single-device archives

Use option 7 to inspect and option 4 to open an **unencrypted ZIP**
with the extension `.apks`, `.xapk` or `.apkm`. You can also run the
following from the repository root.

```sh
./Bndroid.command --inspect /path/to/selected.apks
./Bndroid.command --apk /path/to/selected.apks --capture
```

For APKS without an index, XAPK and APKM, supply one universal APK or one already selected set with a base and
up to 16 matching splits, all at the same directory level. Paths such as
`splits/base-master.apk` and `splits/base-en.apk` are accepted.
When the base has an arbitrary filename, the [reader](../../../tools/bndroid/src/packages/container.rs)
looks for a unique manifest with no split name. The regular SDK tools
verify every APK again. Container metadata is never an authority for
package identity, signatures, permissions, or module dependencies.

The reader limits the outer file to 132 MiB and 128 entries. Only stored
and deflated entries are accepted. The 128 MiB APK and 384 MiB inner data
limits still apply. Ignored JSON, XML, text, PB, ID signature and image
files may total at most 4 MiB. Members with unsafe paths, symlinks, case
collisions, encryption or unknown payloads are rejected.
The reader uses generated filenames in a private temporary directory.
Only XAPK supports the two optional expansion members described below. Repacking or renaming unchanged APKs keeps the same installation
digest. The [interaction script](APK_PREVIEW.md#opencalc-and-local-interaction-scripts)
therefore works with the same signed files in a folder or an archive.

For these preselected inputs, supply the intended language, 320 dpi
and arm64-v8a set. Only indexed APKS use automatic variant selection.

## XAPK expansion files

Both launchers accept an unencrypted single-device XAPK with a verified
base APK, any matching splits and up to two opaque [Android expansion
files](https://developer.android.com/google/play/expansion-files).
Each nonempty file has a single permitted location. For a package named
`org.bndroid.expansion` with version code 3, the archive can look like this.

~~~text
base.apk
Android/obb/org.bndroid.expansion/main.2.org.bndroid.expansion.obb
Android/obb/org.bndroid.expansion/patch.3.org.bndroid.expansion.obb
~~~

Each role occurs at most once. The version is a positive decimal integer
up to 2,147,483,647 and at most the signed app's version. A reused main
file may have a lower number. The package must match the verified
manifest in both the directory and the filename. Duplicate paths,
symbolic links, other layouts and free-standing OBB inputs are rejected.
The launcher ignores instructions in the container metadata. OBB files
are outside the APK signature. Treat them as untrusted application data
unless you have verified their provenance. The launcher records and
rechecks SHA-256 digests for consistency.

~~~sh
./Bndroid.command --inspect /path/to/trusted.xapk
./Bndroid.command --apk /path/to/trusted.xapk
./Bndroid.command --demo postcards --locale zh-CN --capture
./Bndroid-Android.command --demo postcards --locale ja-JP --capture
~~~

The custom kernel counts APKs and expansions together against the
128 MiB package budget and 160 MiB including extracted native libraries.
Each data blob has a fixed USTAR key with a separate path record. The
[kernel](../../../kernel/src/linux_fs/expansions.rs) checks both against
the package and version at boot, replaces the short keys in the immutable
catalog and exposes the full names under the application's OBB directory.
The `/sdcard` and `/storage/self/primary` aliases address the same files.
The directory is read-only, with no writable checkpoint or second task.
No data is downloaded or unpacked from inside the expansions. The app
can read them directly, including by using `Context.getObbDir()`. Encrypted
volume mounting and the Google Play downloader service are outside this path.

The [SDK device](ANDROID_SDK.md#xapk-expansion-files) has a larger
budget and Android's native shared-storage behavior. Menu **35** builds
[Postcards](../../../fixtures/art-runtime/expansion/Postcards.java) from
source and places the two original wallpapers in the main and patch
files. The app checks the content hashes and decodes both before showing
the first page. The capture driver selects the coast, returns to the
mountains and checks both localized titles and changing image pixels.

## Install-time feature modules

The same folder can contain signed install-time features. Use
`./Bndroid.command --inspect /path/to/folder` to see the ordered
modules, dependencies, total DEX count and launcher candidates. Option
4 can find a public MAIN Activity declared in a feature even when the
base has no launcher. To select an entry explicitly, use
`--apk /path/to/folder --component org.example.FeatureActivity`.
The Android guest decides whether that entry is eligible.

The [host reader](../../../tools/bndroid/src/packages/manifest.rs) requires a base
with standard DEX, ordinary files with matching versions and current
signers, unique split names, and no duplicate arm64 libraries. Features
must declare `android:isFeatureSplit="true"`. Supported feature names
start with a letter and have up to 64 ASCII letters, digits and underscores.
A feature may depend on one other feature through `uses-split`.
A configuration named `feature.config.qualifier` must target that feature
through `configForSplit`. Missing targets, cycles, configurations used as
parents and DEX in code-free modules are rejected. Code modules require
`classes.dex` and consecutive secondary DEX names. Features may contain
activities, aliases and metadata. Code features can also declare providers,
services and receivers. The host rejects a component that assigns one of
these callbacks to a different split. The guest validates the installed
split name, APK paths, code flag and UID for each enabled callback with
a split owner. The usual process, permission and entry rules still apply.

[SplitStage](../../../user/android-runtime/stage/src/splits.rs) compares
Android's PackageLite dependencies, parsed package, DEX flags, installed
paths and module digests before binding. The installation digest for
feature sets includes each name, hash, type and parent and the base's
isolation mode. Sets containing only base configurations retain the
previous digest format. The Framework supplies its own class loaders
and resource paths. No module is installed after Application startup.

### Reproduce the isolated loader example

Run `./Bndroid.command --demo bill --capture` or choose option 11
to use the keypad yourself. The [source](../../../fixtures/art-runtime/bill)
builds four APKs signed with the repository test certificate and launches
them through a temporary single-device APKS archive. No SDK
or application binary is added to the repository.

| APK | Parent | Function |
| --- | --- | --- |
| base.apk | none | Application, resource IDs and isolated loading policy |
| amount.apk | base | Integer-cent division, private draft provider and save notification receiver |
| bill.apk | amount | Exported MAIN Activity, interactive UI and private save service |
| zh.apk | bill | Chinese title in the feature's configuration assets |

The base fails startup if it can resolve either feature class. The
Activity checks the two parent class loaders and reads the configuration
asset. Seven tablet presses check ¥100.00 split between two, a one-cent
remainder with three people, and ¥100.02 split evenly between three.
Version 2 adds four presses. Save the draft (暂存), clear the amount
(清空), subtract one participant (−) and restore (取回). The final
breakdown must again show a total of ¥100.02 for three people.

The [provider](../../../fixtures/art-runtime/bill/amount/DraftProvider.java)
starts before Application.onCreate. The [service](../../../fixtures/art-runtime/bill/bill/DraftService.java)
receives a snapshot, updates the provider and sends a private explicit
broadcast before stopping itself. The [receiver](../../../fixtures/art-runtime/bill/amount/SavedReceiver.java)
queries the provider and checks the saved contents before notifying
the Activity's ContentObserver. Restore reads a separate copy through
ContentResolver. Editing the screen cannot change the stored draft.
One save replaces the previous draft and exiting the app removes it.
Android loads each component from its own feature on the main thread.
There is no persistent database, external storage or background worker.

Use `--suite --with-bill` to include these operations in the gallery.
The keypad accepts up to six whole digits, two fractional digits and
2–99 people. Clear preserves the group size.

To examine the individual inputs, use a fresh local build directory.

```sh
mkdir -p target
work=$(mktemp -d "$PWD/target/bill.XXXXXX")
BNDROID_ART_PROBE_DIR="$work" bash fixtures/art-runtime/build-app.sh --bill
./Bndroid.command --inspect "$work/packages"
./Bndroid.command --apk "$work/packages"
```

## Reusable APK kernel

The default runner builds the [Rust launch policy](../../../tools/bndroid/src/boot/profiles.rs)
once per matching configuration. Cargo still checks its normal inputs.
The linker, executable names, UIDs, GIDs, Binder roles, service rights,
device grants, class paths, memory settings and control permissions stay
in the kernel build. `rootfs.launch` contains a single placeholder in
the manager arguments. Capture and window sessions use the same broker
policy. The host decides whether QMP supplies input. Non-display profiles,
the larger archive, tracing and different CPU settings can require their
own builds. Each launch still stages and verifies its APK, builds a fresh
read-only archive and boots a separate guest.

Before any process starts, QEMU supplies a second, host-only fw_cfg file
named `opt/bndroid/apk-identity`. Its contents match the local receipt
`rootfs.identity`. The [kernel decoder](../../../kernel/src/linux_apk.rs)
accepts up to 512 ASCII bytes with a version line, package, launcher class,
base APK SHA-256, target API and version code. It requires canonical
names, lowercase digest, bounded decimal numbers, exact line terminators,
and a nonempty regular base APK under the named directory in the archive.
Missing or ambiguous input prevents launch. This format cannot supply new
policy fields, arguments, environment entries or executable paths.

The kernel publishes the checked fields only as manager arguments and
as the private directory name of the application profile. Both the entry
stack and `/proc/self/cmdline` see the same arguments. The normal package
parser still verifies the actual digest, certificate, splits, component,
SDK and version before the app runs. The host remains trusted. The firmware
record does not authenticate a hostile boot environment.

The rootfs JSON retains the effective per-app profiles, the policy digest
and the identity digest. The host records the kernel image SHA-256 in the
session summary before invoking QEMU. Replaying a new receipt also checks
the boot files, the kernel's identity message and the registered package.
Older static receipts have no such fields. To reproduce the prior per-APK
kernel workflow, set `BNDROID_APK_STATIC_LAUNCH=1`. A static profile
rejects a supplied boot record.

## How admission works

* The host bounds archive size and paths, rejects duplicate entries, checks
  DEX and arm64 payloads, and invokes SDK signature verification and badging
  on a snapshot of the bytes included in the guest. For version 3.1 key
  rotation, the verifier may report several ranges. The host requires
  disjoint intervals and one current signer covering guest API 36. Source
  stamps do not participate in the app signer set. Signer and content
  digests identify the package. The certificate does not authorize services.
* Original ServiceManager starts under UID 1000. The native application
  manager runs under UID 1001 and owns one immutable launch permit. Only
  Init can spawn or terminate the other processes.
* An independent `app_process64` parser, UID 1003, verifies the APK digest,
  reads the binary manifest, verifies the APK with the frozen Framework,
  compares the current signer SHA-256 set with the host's verified set,
  and checks a matching enabled, exported, permission-free MAIN/LAUNCHER
  component. An explicit component can select an eligible MAIN Activity
  without a LAUNCHER category. For a [launch request](APK_PREVIEW.md#open-an-app-with-a-request)
  the parser instead requires a matching DEFAULT filter on the selected
  Activity and runs Android's IntentFilter.match on the action, MIME type,
  scheme and URI. No entry grants read or write permissions on a URI.
  The parser and
  manager agree on the package, target SDK, version, launcher, UID and digest.
  Its DEX is absent from the target application's classpath.
* The manager supplies the original platform split-permission metadata
  through the permission service, including [rules enabled by the
  SDK image](#target-sdk-permission-splits). The parser uses the original AIDL proxy to
  serialize the bind request, including a read-only application shared
  memory descriptor populated with the session's device features.
  Binder duplicates that descriptor into the manager. The manager retains
  the original parcel bodies so the parser can shut down normally.
* After Init reaps the parser, original ActivityThread starts under UID
  10000. It must attach, service a main-Looper ping, receive the package
  bind transaction and reply to the manager through the synchronous
  finish-attach transaction. The manager checks the complete peer identity,
  launch sequence and a positive Application creation timestamp. A controller
  under UID 1002 tries foreign attach and finish calls and checks the final
  state. Only preview mode grants it the display endpoint and device access.
  Readiness writes stay with the manager.
* Init terminates the supervised app after the observation. The manager
  revokes readiness on real Binder death and exits. The check requires five
  reaped children, three normal exits, two supervised kills, and full thread,
  Binder, descriptor, page, table and event cleanup. Parser and application
  can reuse a Linux PID slot. Their generation-qualified log IDs must differ.

### Large package handoff

For a package whose component metadata, provider records and task
templates exceed 512 KiB, the [parser](../../../user/android-runtime/stage/src/lib.rs)
splits the handoff between complete records. The manager checks the
parser identity, offset, total extent and launch state before joining
each part. Only a complete, validated handoff installs the package.
The limit is 2 MiB across at most eight parts. Individual records retain
their 256 KiB bound. Binder references and the feature cache descriptor
survive the parser's exit. The original SDK Contacts installation sent
1,119,372 bytes across three transactions.

## Session package queries

The Android 16 package service exposes one installed package for user 0,
its UID, its target SDK, its install source with no installer of record,
and its signing information. Verification happens before publication.
A single signer can have a verified history. Multiple current signers
are compared as a set. The catalog holds up to 16 certificates of up to
16 KiB each. Both X.509 bytes and SHA-256 digests are queryable. A different
package or UID has no visible signing record. This small catalog reuses
the installed PackageInfo snapshot across query flags.

The same device feature list feeds Android's shared cache and Binder APIs.
Preview exposes single-touch, basic pointing and portrait screens. No
additional hardware is advertised for application-only launches. Up to
128 permission descriptions come from requested declarations in the
frozen framework-res manifest and the app's own namespaced definitions.
ACCESS_NETWORK_STATE, INTERNET, WAKE_LOCK, READ_SYNC_SETTINGS and READ_SYNC_STATS
are grantable. Each requires a manifest request and a normal permission
definition in the platform catalog. These grants apply to the admitted app on the default device.
A local APK can separately opt into [temporary contact permissions](APK_PREVIEW.md#temporary-address-book)
for this run. The profile has no grant UI or camera service. The platform Activity posts
the normal asynchronous denial callback. Counter v4 and later declare an optional
camera, check its protection level and call requestPermissions on resume.
The guest must deliver one denial and leave checkSelfPermission unchanged.
The demo also checks both matching and incorrect certificate inputs.

For discovery the parser matches the selected public MAIN Activity against
the actual INFO and LAUNCHER filters. It serializes the resulting implicit
queries with and without a package name, plus plain explicit Intents for the
root and a list of up to 24 eligible same-process destinations. The
list can include the root itself. An eligible destination uses standard
or [singleTop](APK_PREVIEW.md#reusing-the-foreground-activity) mode.
A [package-directed action](APK_PREVIEW.md#package-directed-activities)
can also resolve to a single eligible Activity. The parser checks the
default filters on every declared Activity for a no-data match, including
aliases and ineligible destinations when checking ambiguity. It retains
at most 16 action records within 64 KiB. More than 256 distinct candidate
actions disable this optional lookup for the entire package.
The same catalog accepts plain explicit service, receiver and provider
Intents for enabled components in the same process. It stores a maximum
of 16 per kind within a shared 96 KiB budget, in provider, service and
receiver order. Extra records have no match. The manager distinguishes
component kinds even when the serialized Intents have identical shapes.
A service may also resolve to a single ResolveInfo. Other implicit
queries for these kinds return an empty list or null.
The native manager checks the complete typed query and MATCH_DEFAULT_ONLY.
Unsupported selectors, data, other packages and nonzero users yield no match.
Discovery does not widen the task manager's separate launch policy.
The [session component settings](APK_PREVIEW.md#user-profile) are applied
when resolving activities, querying individual components and handling new
launches. Installation snapshot queries still return the parsed manifest.

Archived runs without signer evidence retain their original labels. Current
runs require an exact signer set from the parser's log generation. The new
Counter also requires the app's own identity, feature, resolution and
permission checks. The offline report rechecks those records.

## Offline system services

The launcher uses QEMU without a network adapter. By default, an
application with ACCESS_NETWORK_STATE sees a disconnected guest.
ConnectivityManager returns no networks or proxies. Users can opt in to
a [virtual network](#virtual-android-network) by mapping TCP services.
TrafficStats excludes private loopback and reports [mapped stream bytes](#traffic-accounting).
Sessions without a mapping return zero.

The Counter checks a declared normal permission, queries current and
legacy network APIs and registers and releases two callbacks. The Notes
capture checks that the same network read throws SecurityException
without a declaration. AppOpsManager checks ownership of the installed
package. Operations controlling unavailable resources are ignored, and
phone number and device ID access are denied. This service subset has
no mutation, monitoring or operation-history APIs.

The build checks Binder methods, signatures and transaction numbers in
the frozen framework.jar and both connectivity libraries. Their digests
are checked again when constructing the guest and reviewing captures.

## Process-private loopback

An application declaring the normal INTERNET permission can use
[stream sockets](../../../kernel/src/linux_poll/local/inet.rs)
between its own threads. The package parser consults the platform
permission definition and the installed manifest. The application
manager passes its decision once using the private
`SET_APP_LOOPBACK` prctl after authenticating the attached ActivityThread
and its Looper. Only the manager profile can do this for the application
profile. Each decision lives in the target process's file table. A fresh
process has no grant until its own binding. Access to network status
uses ACCESS_NETWORK_STATE independently.

The default endpoints are 127.0.0.1, ::1 and the IPv4-mapped form
of 127.0.0.1. An unspecified local bind still accepts only loopback
connections. Unmapped destinations fail before any external I/O. Server
lookup requires the exact same process generation. Binder cannot
transfer these descriptors to another process. The kernel has no DNS
resolver, UDP endpoint, packet path, host forwarding or external
network adapter in this profile.

The [syscall adapter](../../../kernel/src/scheduler/linux_threads/io/inet.rs)
handles local bind, listen, connect, accept, accept4, local and peer
addresses, half-close, timeouts, FIONREAD and poll/epoll readiness.
Each endpoint uses a 16 KiB receive queue. Listeners own up to 16
pending endpoints. Closing the listener discards its pending queue
and preserves already accepted streams. A process reserves one local
port per bind across both address families. Privileged ports are
unavailable. A successful connection completes synchronously, including
on nonblocking descriptors. Full backlogs return connection refused.
SO_REUSEADDR, TCP_NODELAY and SO_KEEPALIVE retain option values.
There is no TIME_WAIT, retransmission, keepalive traffic or Nagle delay
on this in-memory transport.

The [Counter check](../../../fixtures/art-runtime/app/LoopbackCheck.java)
uses java.net on worker threads for IPv4 and IPv6. Each client sends
41 and closes its write side. The server observes EOF, replies with
42, and ends the stream. An attempted connection to a documentation
address must return ENETUNREACH. Notebook has no INTERNET declaration
and must receive EACCES at socket creation. The local report checks
the manager decision, attached application PID, accepted connection
counts, and all poll resource closures.

## One TCP service

For a trusted application with INTERNET, opt in for one launch. Start
your own test service on the Mac at 127.0.0.1 port 8080 first. The app
must connect to 10.0.2.2 port 8080 in this example.

```sh
./Bndroid.command --apk /path/to/trusted.apk --tcp 10.0.2.2:8080=127.0.0.1:8080
```

The syntax is `--tcp guest-host:port=target-ip:port`. For a numeric
guest IP, omitting the equals sign and right side uses the same endpoint
on both sides. [A name](#host-names-and-https) can also select the endpoint.
Only grant a service the app may fully read and write. The permission
covers every request on that connection. The launcher does not filter
URLs, apply encryption or prevent a service from relaying requests.
Use a disposable test service without sensitive data. Do not expose
administrative ports. A saved profile can contain data from earlier
sessions. The launcher rejects temporary contacts and vCards together
with this option. Logs and reports retain the chosen endpoints and byte
counts. The guest sees only its virtual endpoints.

## Multiple services

Repeat `--tcp` for each endpoint used by the application, including
redirects and separate asset servers. The following example assumes
two development services on the Mac. Both appear on port 443 in
Android. Configure each service with the matching TLS host name.

```sh
./Bndroid.command --apk /path/to/trusted.apk \
  --tcp api.example.test:443=127.0.0.1:8443 \
  --tcp static.example.test:443=127.0.0.1:9443
```

There are up to 16 mappings. Each distinct name receives a virtual
IPv4 address starting at 10.0.2.2, skipping the guest's 10.0.2.15
address and all explicitly mapped IPs. Multiple ports on one name
share its address. The launcher rejects duplicate guest endpoints.
Unknown names and unlisted ports fail locally. Private loopback
continues to work independently.

The launcher checks the manifest and verifies the install before boot.
The [kernel socket layer](../../../kernel/src/linux_poll/local/bridge.rs)
also requires the normal manager grant at socket creation. In an
`apk-tcp` boot with one route, six bytes identify the guest IPv4 address
and port in network order, followed by the optional ASCII name. A
multi-route boot uses the marker `ff 42 52 32`, a one-byte count,
then one record per slot. Each record has the same six address bytes,
a one-byte name length and that many name bytes. The kernel validates
the entire table before publication. Matching IPv4-mapped IPv6
connections also work on dual-stack sockets.

A [virtio console](../../../kernel/src/linux_tcp.rs) carries bounded
records with stream IDs. The [host process](../../../scripts/android_tcp.py)
connects only to preselected numeric targets. QEMU still runs with
`-nic none`. Normal launches omit this console, policy and helper process.

The private BN1 stream header is 16 bytes. It contains the three ASCII
bytes BN1, a one-byte kind, a little-endian 64-bit open-description ID
and a little-endian 32-bit body size. OPEN (1) has an empty body for
one mapping or a single zero-based slot byte for multiple mappings.
The stream retains its slot until close. CONNECTED (2), FIN (5) and
CLOSE (6) have no body. DATA (3) contains raw stream bytes.
CREDIT (4) and ERROR (7) carry one little-endian 32-bit window increment
or Linux errno. The host rejects out-of-range slots. The guest
reassembles split records and ignores late replies to a closed ID.
Both sides discard the channel on invalid framing. This protocol is
private to the optional console and adds no Android syscall numbers.

The guest shares eight simultaneous streams across all mappings. Each direction
uses a 16 KiB flow-control window and up to 4,080 data bytes per record.
The bridge implements blocking and nonblocking connection completion,
poll readiness, SO_ERROR, backpressure, half-close and EOF. The host
limits connection attempts to ten seconds each. The offline report
compares the guest's permission, policy, connection and byte counters
with the host record. Closed sockets may leave data in flight.
A verified mapping with no traffic does not establish an exchange.

## Virtual Android network

With one or more mappings, a trusted app declaring INTERNET and
ACCESS_NETWORK_STATE can query the session through ConnectivityManager.
Android exposes one metered virtual test network (ID 100). Its link
properties list `bntcp0`, the local address 10.0.2.15/32 and a /32
route for each distinct virtual service address. App code sees no host
addresses behind a mapping. The kernel separately enforces the exact
ports. There is no default IP route, proxy or system DNS server. The
network claims neither INTERNET nor VALIDATED. Apps that require those
capabilities or a particular radio type can still stay offline.

The [package stage](../../../user/android-runtime/stage/src/network.rs)
uses the installed Android classes to encode the active network,
NetworkInfo, NetworkCapabilities and LinkProperties. Current and legacy
queries read the same snapshot. Null, unknown or mismatched network
and type lookups yield no match. The service checks the calling UID
for per-UID queries. Without ACCESS_NETWORK_STATE, connection-state
queries and listener registrations remain denied. INTERNET alone
continues to allow authorized socket access.

Up to 16 simultaneous default listeners can register. Each receives
a distinct NetworkRequest. In mapped sessions the manager sends
CALLBACK_AVAILABLE by IMessenger with the matching request, network,
capabilities and link properties. Android's callback handler delivers
availability, capabilities, link properties and unblocked status.
Unregister compares the full request and drops both retained Binder
objects. Remaining listeners expire at teardown. The network lasts
for one guest session. There is no handover, radio discovery, active
network acquisition or validation probe.

Both the default resolver and Network.getByName use the same table.
Network.openConnection can use Network.getSocketFactory to bind a
TCP socket. The [socket selector](../../../kernel/src/linux_fwmark.rs)
accepts the Android 16 libnetd_client request over a private fwmarkd
control socket. It interprets one descriptor from the calling process,
records the selected network on that socket and rejects other network
IDs. No descriptor is transferred to a host process. The actual connect
still has to match the immutable route table.

## Traffic accounting

The app manager's Android netstats service reads one kernel snapshot
per query through a private `GET_APP_TRAFFIC` prctl. The kernel checks
the manager profile and credentials. Binder checks the caller UID for
per-UID queries. The current guest runs a single Android app, so the
device and app byte totals refer to the same streams. The counters
include TLS records and exclude private loopback, DNS lookups and
virtio headers. They count outgoing stream bytes submitted by the
kernel and incoming bytes accepted into the guest. There is no IP
layer to count packets. Packet counts in each direction return zero
before transfer and TrafficStats.UNSUPPORTED once bytes are present.

The broker independently counts bytes written to and read from each
server. The offline report checks every slot and its sum, including
unused endpoints. It permits bytes in flight at close. The history
keeps different mapping tables in separate groups.

## Host names and HTTPS

A trusted APK can use its normal service name, including for HTTPS.
Replace the example domain with the host your app uses. The second
form directs a test name to a local development server. The server
certificate must match the name in the app's URL and chain to an
issuer the app trusts.

```sh
./Bndroid.command --apk /path/to/trusted.apk --tcp api.example.com:443
./Bndroid.command --apk /path/to/trusted.apk --tcp api.example.test:443=127.0.0.1:8443
```

With no explicit destination the launcher asks the Mac's resolver for
the absolute name once and selects the first public unicast IPv4 result.
It passes the numeric target to the broker. For local and private servers
use an explicit numeric destination. That form skips the host lookup.
Names must have at least two ASCII labels. Use the ASCII form of
internationalized names. The launcher records the normalized name,
guest address and fixed destination. A single service may still serve
several sites, and the app can connect to its virtual IP directly.
The mapping controls the destination socket, not the content of requests.

In the mapped profile Bionic can connect to `/dev/socket/dnsproxyd`
with the same INTERNET decision as stream creation. The
[resolver](../../../kernel/src/linux_dns.rs) handles a bounded
getaddrinfo exchange on the implicit or selected network. It returns each configured
name’s virtual address and loopback addresses for localhost. All other names
fail locally. The guest cannot initiate a host DNS lookup. The bridge
still checks the destination port separately. Reverse DNS, UDP, general
IP routing, discovery and alternate networks are unavailable.

The launcher imports the [system CA directory](../../../scripts/android_cacerts.py)
from the same local factory Conscrypt APEX as the boot jar. It records
the image, payload, file names, sizes and digests and publishes the
original read-only files at `/apex/com.android.conscrypt/cacerts` in
mapped sessions. The phone SDK supplies the roots. There is no import
from the Mac's keychain or remote certificate update. The transport
carries TLS as ordinary stream data. Android handles server validation,
the application's trust policy, SNI and the encrypted connection. The
[message board](APK_PREVIEW.md#local-message-board) uses a fresh
[domain-specific test issuer](../../../fixtures/art-runtime/relay/res/xml/network_security_config.xml)
for both local names and checks the system store separately.

## Session power and time

The manager accepts up to 16 partial wake-lock tokens from the current
app. It denies undeclared access, alternate identities and unsupported
display or wake modes. A partial lock holds only a guest object. The
foreground VM already stays awake. No token controls the Mac's power
policy. Android constructs PowerManager with both the power and thermal
endpoints. The thermal status reflects the guest's absence of throttling.
No sensor readings are available. The manager also reports the caller's process and package, an empty exit
history and no active posted notifications. ServiceInfo lookup uses the
app's manifest. Explicit same-package [started and bound Services](APK_PREVIEW.md#local-android-services)
run inside the attached process.

The AlarmManager adapter accepts up to 32 one-shot OnAlarmListener alarms.
It tracks wall or elapsed time, updates the next wait when a listener is
replaced or cancelled, and passes completion to Android's listener wrapper.
An app can use a listener while its session is alive. No scheduled alarm
survives exit. [Immutable broadcast PendingIntents](APK_PREVIEW.md#deferred-broadcasts)
support inexact one-shot alarms. Automatic restart, repeating alarms and
exact-alarm permission grants remain unsupported.

## Display memory and stacks

Display profiles set the boot property `dalvik.vm.heapsize` and the
app_process arguments to 40 MiB. The package parser and target ART VMs
run one at a time. The preview reports Runtime.maxMemory() so offline
review can check the effective ceiling. On the SDK Contacts build,
setting the command line alone left the app with 16 MiB.

Each process in an `apk-display` guest receives a 1 MiB initial user
stack, bounded by the original guard pages. The same limit feeds address
space validation and RLIMIT_STACK. This accommodates deeply nested
interpreted View layouts. Clone stacks, kernel stacks and non-display
profiles retain their existing limits.

## Thread capacity

APK guests share 96 additional Linux worker contexts across all native
processes. Process leaders have separate slots. Other dynamic profiles keep
their original 32 worker contexts. A bounded 128-bit wake mask covers the
complete scheduler table, including the process and kernel slots. Futex
wake, requeue, expiry, signal interruption, Binder and file readiness all
use the same context numbers. The manager creates no additional process
or memory privilege for a worker.

Each Binder connection can track calls from one leader and every available
worker, with a separate maximum of 32 requested service loopers. The
kernel allocates a private exception stack on each successful clone and
reclaims it before allowing reuse. LINUX_THREAD_POOL records the high
water mark of allocated worker slots and the number of exhausted requests.
The host rejects exhausted or inconsistent records even if the app exits
normally. History reports earlier libc thread creation failures separately.

## Same-process providers

The parser builds the installed provider list with metadata for unlocked
user 0. It accepts up to 16 enabled providers in the app's own process.
Exported and multiprocess declarations are preserved. A provider marked
multiprocess may install its local copy in the default app process, including
AndroidX lifecycle initialization providers. No second instance or remote
provider endpoint is created. Authorities must be unique, including aliases separated by a
semicolon. The read-only settings authority is reserved. ActivityThread
installs the list in descending initOrder before Application creation.
Equal priorities preserve the original list order. The package service
supports queries by exact component and by individual authority for user 0.

Only the retained application thread can publish providers while binding.
The manager compares every ProviderInfo against the parser's immutable
parcel, requires a remote endpoint and the local-holder flags, rejects
duplicates and waits for the complete list before finishing the bind.
Provider handles stay in the app. Its own ContentResolver handles queries
locally. There is no cross-app endpoint discovery or permission delegation.
The Counter's provider reads a resource ID from manifest metadata. Its
Application queries a MatrixCursor for the localized label and owner PID.

### Observing content changes

Applications can register a ContentObserver on a local provider or on the
read-only settings authority. The service supports exact and descendant
matches, self-notification filtering and batches of up to 16 changes.
It checks every URI against the installed package before callbacks.
Calls that try to publish changes to settings or another app are rejected.
Encoded URIs must fit in 1024 bytes. The decoder accepts canonical content
authorities and UTF-8 paths with percent escapes. There is no remote sync.

## Recorded evidence

The Android 16 input set consists of 371 files (310,864,217 bytes) from the
verified local system image. Its SHA-256 is
`99a1987edb6714ea7cdd8a43d0c8ed691097788bbfa94294c9693e5fd58fe9ef`.
The framework.jar digest used to derive the Binder method numbers and parameter
types is `d034b45d297fd6a113ed320ba39362e92acd93dcab2f9e49f14ce5cb2ebcd1d4`.

The December 13 HVF runs used one CPU, 1 GiB RAM, disabled networking and a
temporary 8 MiB storage overlay. Both returned `framework-apk-passed`.

| Check | Counter | AndroidBox Resources |
| --- | ---: | ---: |
| Local evidence directory | `check.v8h51K` | `check.K7qVLV` |
| Target SDK / version | 36 / 1 | 36 / 2 |
| Application class | CounterApplication | android.app.Application |
| Guest Linux calls | 222,622 | 222,204 |
| Unsupported syscall numbers encountered | 0 | 0 |
| Peak resident pages charged to the Linux runtime | 131,641 | 131,588 |
| Binder requests / replies / one-way | 43 / 38 / 5 | 42 / 37 / 5 |
| Threads created and reaped | 17 | 17 |
| Storage base unchanged | yes | yes |

The Counter APK SHA-256 was
`1afa00651e7093a7fd32db13d24c10c0b93bf543fbd5fecf90f8d4f3e08d885c`.
The checked-in Resources APK used
`2cf96bb6a0de3bba9b981539014c29d2c0adcc17cc9738b24f69cf3046ce4ac7`.
Only the Counter run verifies a custom Application callback. A successful
bind alone does not show execution of a launcher Activity's DEX.

An earlier run exhausted the 131,072-page Framework budget during font
initialization. Only the APK profile raises the budget to 155,648 pages and
uses a larger kernel heap. All profiles use ordered resident-page lookup.
The ABI supports single-CPU affinity, private expedited memory barriers,
per-thread nice values −2 through 19, and shared socket shutdown state.
A foreground HandlerThread can request −2. Scheduling weights are compared
only between runnable threads of the same process. Requests below −2 return
EACCES, and RLIMIT_NICE is 22. The BoringSSL execute-only protection
request, optional tracing and platform configuration files, optional services,
and optimization telemetry still produce diagnostics. Results are specific to
these workloads. The CPU uses interpreter mode without a compiled boot image.

## Current limits

Admission covers one signed application, one user, one default application
process and one selected initial Activity. Providers that require a different
process, shared-user installation, on-demand feature delivery, custom
split class loaders, automatic variant selection and direct AAB
input remain unsupported.
Guest archive and catalog limits still apply. Native-library
extraction is limited to arm64. Package queries expose the installed record
and selected launcher, with a fixed set of metadata fields. Arbitrary query
flags, grants, full package visibility, other services and native dependency
coverage remain incomplete. A pass is specific to the recorded APK and input
hashes. `full_android_apps` remains false.
