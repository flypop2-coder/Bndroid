# Bndroid host tools

The host has a separate [Cargo workspace](Cargo.toml) and lockfile.
Choose the local desktop triple explicitly because the repository
defaults to bare metal. No host crate links into the kernel.

~~~sh
host="$(rustc -vV | awk '/^host:/ {print $2}')"
export CARGO_TARGET_DIR="$PWD/target/bndroid-tools"
cargo test --locked --manifest-path tools/bndroid/Cargo.toml --target "$host"
cargo clippy --locked --manifest-path tools/bndroid/Cargo.toml --target "$host" --all-targets -- -D warnings
~~~

## Source ownership

| Binary | Responsibility | Platform boundary |
| --- | --- | --- |
| [launch](src/bin/launch/main.rs) | Parse the public CLI, Finder drops and four-language menu | Resolves one typed operation before a guest starts |
| [package-host](src/bin/package-host.rs) | Parse SDK levels, stage a signed application, select an indexed package set or copy a snapshot | Reads one JSON request. Uses local Build Tools for certificate verification and manifest inspection |
| [sdk-image](src/bin/sdk-image.rs) | Check GPT and logical metadata, copy one named partition | Inherits the open image on stdin, publishes a new output only on success |
| [sdk-demo](src/bin/sdk-demo.rs) | Select and verify SDK Paint, Clock or Contacts, then run the custom guest | Reads a fixed member through dump.erofs, scopes the launch environment to the selected app |
| [rootfs](src/bin/rootfs.rs) | Assemble the verified Bionic or ART image and seal the launch policy | No device discovery or input acquisition |
| [boot-host](src/bin/boot-host.rs) | Compile kernel launch records, role-specific manifests and Android defaults | Accepts bounded values and table bytes over a local pipe |
| [build-shell](src/bin/build-shell.rs) | Build the AndroidBox processes, DEX entry point and Android example APKs | Uses the installed SDK and JDK, plus Rust's linker for the launcher library |
| [framework-contract](src/bin/framework-contract.rs) | Read DEX interfaces and validate AIDL transaction IDs | Reads the local framework JARs against a reviewed schema |
| [check-clock](src/bin/check-clock.rs) | Verify the SDK stopwatch state and visible digits | Checks six touch pairs, frame ordering and matching elapsed time across pause and reset |
| [check-pair](src/bin/check-pair.rs) | Replay carousel movement, typed drafts, shared attachments and sender thumbnails | Verifies the hash and exact scanout bytes of each named frame before comparing content |
| [check-windows](src/bin/check-windows.rs) | Validate ordering and ownership of window changes | Reads receipts from an AndroidBox run |
| [check-navigation](src/bin/check-navigation.rs) | Check clear-top, `--reorder`, `--reset` or `--single-task` on the custom kernel or the `--sdk` device | Checks callbacks, depths, frame content and teardown |

The [architecture tests](src/architecture.rs) check component direction and
keep host and SDK dependencies out of the platform-independent Rust crates.
Built-in Android apps live in their own packages under `user`.
The SDK route calls the libraries in this workspace directly. AndroidBox
scenario scripts invoke the command-line tools for custom guest images.

## Front door

Both `.command` files call the same Rust executable. The second shortcut adds
the Android SDK selection and keyboard when opening dropped files. The
[argument grammar](src/bin/launch/options.rs) and [routing rules](src/bin/launch/route.rs)
are shared by both shortcuts. All 35 menus use the same operation table
and a [label catalog](src/bin/launch/labels.tsv) with four columns.

For a custom guest, the Python adapter receives a single JSON plan
through an unlinked descriptor.
The descriptor closes before the adapter starts any guest process.
This keeps the original standard input available for interactive choices
and keeps the plan out of the adapter's argument list. Command history
and the original command line can still contain the user's input.

## AndroidBox builds

The [host entry](host.sh) resolves the native Rust toolchain once.
[build-shell](src/bin/build-shell.rs) maps the existing Android build
arguments to typed requests. The [APK builders](src/apps) compile, align,
sign and verify each example against the local SDK. A [small selector](src/apps/selection.rs)
separates guest scenario flags from the SDK's Notes configuration.
The Rust [class writer](../../user/android-runtime/loader/src/lib.rs)
produces the declaration-only entry point directly. The SDK's D8 compiles
those declarations into DEX. No precompiled bootstrap is stored here.

The [runtime planner](src/runtime.rs) selects only the requested Android
ABI packages, enables pairing or pointer capture only for matching roles,
and supplies the verified Framework codes to Cargo. The Android workspace
keeps its own cross-compilation settings. The handset library for the
SDK-only route still uses the Rust linker and requires no NDK.
The native workloads are built in Rust. Java apps and test DEX clients
exercise the Android runtime. The custom guest uses Python and shell
for scenario selection, application overlays, QEMU control and reporting.

## Guest images

The [inventory](src/rootfs/inventory.rs) verifies hashes and the dependency
closure of the selected [workload](src/boot/work.rs). AndroidBox uses
the extracted namespace files and boot jars. The factory certificate store
only enters an image with an explicit TCP mapping. Expected Binder JARs
come from the same identifiers as [contract extraction](src/contract/mod.rs).

The [application assembler](src/rootfs/application.rs) compiles a typed
[split-permission list](src/boot/permissions.rs) from the verified platform
XML. A [scenario adapter](../../scripts/android_session_files.py) returns
numbered APK input snapshots and their hashes. Each package gets its own
file namespace and metadata. Only identical staging DEX and permission
bytes may be shared across tasks. The primary and peer properties both
include the same verified factory-flag sample.

The [USTAR writer](src/rootfs/ustar.rs) checks the available catalog slots,
file and link names and padded byte count before publication. A final
receipt records the archive digest. The [policy command](src/rootfs/art.rs)
verifies the size, launch and app identity again before caching by policy
hash. The kernel size profile follows the padded archive. The app identity
still arrives separately. Only Rust produces the archive. The original
`build-art-rootfs.py` and `build-bionic-rootfs.py` entry points forward
arguments for callers that use them directly.

```sh
# Run the executable and write to a new local session, from the project root
bash tools/bndroid/host.sh rootfs --help
./scripts/check-bionic-dynamic-runtime.sh
BNDROID_ART_MODE=managed ./scripts/check-art-runtime.sh
./Bndroid.command --demo pair --locale zh-CN --capture
```

## Read a local system image

[The image reader](src/sdk_image/mod.rs) checks both GPT copies, the
super partition, the two [liblp](https://android.googlesource.com/platform/system/core/+/refs/heads/main/fs_mgr/liblp/include/liblp/metadata_format.h)
geometry copies and the two metadata copies for slot zero. It requires a
single backing device with read-only linear extents. Partition copies
have a 2 GiB limit, use a 1 MiB buffer and keep sparse zero runs.
No mount or source write is needed. The Android SDK emulator path
does not need this partition reader.

Use `bash tools/bndroid/host.sh sdk-demo --app clock --inspect` to
verify a pinned application without starting a guest. Replace `clock`
with `paint` or `contacts` for the other two. The [originals table](src/sdk_image/originals.rs)
provides the partition, application path, byte limit, SHA-256 and
entry point. Only a single contiguous partition is accepted for
direct EROFS reads. A vCard or query is forwarded only to Contacts.
`scripts/run-android-sdk-demo.py` remains a compatibility entry.

## Native object builds

[The native builder](src/apps/native.rs) compiles one no_std Rust object per
target and uses the installed NDK to select the exact CRT, API and page layout.
Each build uses a private object path, including variants from concurrent
sessions. [The checks](../../fixtures/README.md) run with temporary storage.
The Counter APK and its ABI split both use the [same JNI source](../../fixtures/art-runtime/app/native/lib.rs).

## ART workloads

`BNDROID_ART_MODE=managed scripts/check-art-runtime.sh` runs a signed
APK containing a [Rust native library](../../fixtures/art-runtime/native-probes/jni/src/lib.rs).
[The workload builder](src/apps/abi.rs) assembles the DEX and native
library in stored ZIP entries, aligns the APK, requires a verified v2
signature and records the SDK's manifest dump. Each variant uses fresh
class directories. The host selects a specific target from a closed list
before invoking the NDK, Cargo or the SDK.

## AndroidBox launch policy

The [boot module](src/boot/mod.rs) validates a five-field identity and
selects the public NDK libraries available to an app. [Profiles](src/boot/profiles.rs)
assign each role its own process arguments, service grants and property
access. The parser sees its DEX class path. Only the broker gets display
and input devices. A reusable kernel gets a fixed slot in place of the
package-specific fields. Its manifest is identical for a matching screen
session whether the host captures frames or opens a window.

The [property compiler](src/boot/properties.rs) writes a single 128 KiB
[Bionic property area](https://raw.githubusercontent.com/aosp-mirror/platform_bionic/android16-release/libc/system_properties/include/system_properties/prop_area.h).
It validates the API level, selects the profile's readiness keys, checks
the selected locale and restricts the zone name to the guest tzdata
index. The receipt and area come from the same property map. Input
names never become host file paths. [An independent Rust process](../../fixtures/art-runtime/native-probes/src/bin/properties-probe.rs)
reads the image through Bionic, waits for a serial change with a
timeout and checks that the mapping stays read-only.

The [factory reader](src/boot/flags.rs) takes four length-prefixed files
per [container](src/boot/android16-flags.tsv). It checks every link in
the package and flag maps, associates every boolean with one name and
emits the sorted Android API samples and digests. The rootfs adapter
supplies only the table bytes and installs the returned data. No file
paths from an app are opened by the reader.

## Package staging

[Snapshots](src/packages/snapshot.rs) open regular files without following a
final symlink, compare size and modification time and compute SHA-256 during
a bounded copy. The caller supplies an empty per-package directory, discards
it on failure and installs only the returned paths. Member names never form
destination paths. A separate module handles each of these steps.

1. [Container](src/packages/container.rs) reads a single APK, a directory,
   APKS, APKM or XAPK. Outer archives allow up to 128 entries. The
   [ZIP reader](src/packages/archive.rs) checks classic single-disk ZIP
   counts before accepting the archive. ZIP64 input is unsupported.
2. [Index](src/packages/index.rs) decodes a bounded build result from
   `toc.pb` with a dedicated [wire reader](src/packages/wire.rs).
   [Targeting](src/packages/target.rs) handles Android 16, arm64-v8a,
   320 dpi and the selected locale. Unrecognized targeting fails closed.
3. [SDK inspection](src/packages/sdk.rs), [signers](src/packages/signers.rs)
   and [manifests](src/packages/manifest.rs) check signed identities, versions
   and split relationships. AndroidBox rechecks the package with the guest
   Framework. An APK signature does not authenticate external OBB data.

The AndroidBox profile allows up to 128 MiB packed, 384 MiB unpacked and
160 MiB including extracted libraries, subject to the remaining image space.
The SDK profile allows 1 GiB per application and 3 GiB unpacked. The desktop
limits an SDK session to 16 external packages and 2 GiB of installation input.
Use only trusted applications and files. See the [input guide](../../docs/milestones/androidbox/APK_BINDING.md).

## Session ownership

[Configuration](src/avd/config.rs) defines a private AVD directory, a random
device name and a free console pair. [Startup](src/avd/setup.rs) waits for
Android and the package manager, checks API 36, applies the locale and
confirms gesture navigation. By default it also checks offline settings
before the first install. The original SDK image is opened read-only.

[Transport](src/avd/transport.rs) selects the session serial explicitly
and checks the matching AVD name before issuing a command. ADB remains
a local SDK dependency. The client cannot provide an emulator executable
or change the serial. The [session](src/avd/mod.rs) owns the emulator
directly. The bridge returns binary data for screenshots and content
and accepts input streams only for the Transfer provider.

The [child owner](src/avd/process.rs) reaps its own emulator before
discarding the disk on normal exit, error or handled interruption. This does not
guarantee cleanup after a host crash or forced termination of the supervisor.
Only the user-requested exports, host build cache and reports persist.
See [the SDK device guide](../../docs/milestones/androidbox/ANDROID_SDK.md)
for launch commands and Android-specific behavior.

## Android SDK route

The [Rust coordinator](src/phone/mod.rs) has two phases. Preparation
validates one request, snapshots the input and builds the selected apps
before the emulator starts. Interaction operates on the owned session.
The SDK mode does not need a Python interpreter.

| Component | Owns |
| --- | --- |
| [Preparation](src/phone/prepare.rs) and [samples](src/phone/samples.rs) | Fixed demo identities, local assets and user selection |
| [Apps](src/apps/mod.rs) | Deterministic Android source sets and SDK build steps |
| [Catalog](src/phone/install.rs) | Install budget, existing package checks and verified OBB delivery |
| [Device](src/phone/device.rs) | Focus, activity resolution, intents, orientation and IME |
| [Console](src/phone/console.rs) | Foreground terminal commands that reuse the current catalog and content budget |
| [Content](src/phone/content.rs) and [export](src/phone/export.rs) | Read-only file grants, immutable request slots and one user-confirmed output |
| [UI](src/phone/ui.rs) and [flows](src/phone/flow.rs) | Bounded accessibility snapshots, target identity and per-step assertions |
| [Checks](src/phone/checks) and [media](src/phone/media.rs) | Stock app journeys, camera, video, PDF and expansion checks |
| [Report](src/phone/report.rs) and [image](src/phone/image.rs) | Validated screenshots, ordered gallery and JSON receipts |

The [device boundary tests](src/phone/tests.rs) use scripted replies, so
partial installation, a failed digest, a changed foreground window and
a lost export acknowledgement can be reproduced without an emulator.
Live checks exercise a fresh temporary device separately.
