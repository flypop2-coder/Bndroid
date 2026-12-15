# Android userspace on the Bndroid kernel

The supervisor, package preparer, application manager, display controller
and runtime service are Rust. The kernel and Init build for
`aarch64-unknown-none`. Android ABI processes build for
`aarch64-linux-android` with the NDK linker. The toolchain selects both
targets. The latter name describes the ABI the kernel implements.

## Ownership

| Component | Responsibility | Inputs and lifetime |
| --- | --- | --- |
| [Init](../init/src) | Creates permitted processes and reaps them | Launch record, one boot |
| [Domain logic](../../crates/bndr-sm/src) | Lifecycle, registration, payload checks and service policy | Rust values and bounded buffers, no Binder dependency |
| [Private ABI](../../crates/bndr-abi/src/android.rs) | Installer messages, display geometry, clipboard and transfer operations | Shared by kernel and userspace, no SDK or allocation dependency |
| [Binder](binder/src/lib.rs) | Strong references, parcels, death callbacks and authenticated identity | A polling thread owns each endpoint and its handles |
| [Package preparer](stage/src/lib.rs) | Manifest, signatures, split graph, permissions, device description and Android parcel encoding | Profile 4, UID 1003, one verified package per process |
| [Application manager](manager/README.md) | Admission, app-local service directory and task control | Profile 1, UID 1001, one live launch permit |
| [Display controller](controller/src/main.rs) | Sealed frame memory, input decoding, focus and rendering to the display | Profile 3, UID 1002, attached client only |
| [Runtime service](service/README.md) | Boot and caller facts, supervised shutdown | Separate Framework service profiles |
| [Handset](handset/src/lib.rs) | Primitive JNI calls into the [platform-independent handset crate](../../crates/bndr-handset/src) | Home or Preview process, no Binder handles or global state |
| [Host tools](../../tools/bndroid/README.md) | Device supervision, APK selection, builds, DEX contract extraction and evidence | Host build only, outside the guest |

In a paired boot the second lane has distinct processes and Binder
capabilities. Only the display brokers can request ownership changes.
A second card is composited by the kernel without exporting its pixels
to the other APK. A failed parser cannot publish a partial installation.
Before the target starts, Init must observe a successful parser exit.
The manager clears its readiness property after the application dies.
The current profile ends the session after teardown. It has no automatic
application restart or physical phone support.

## Android boundary

The host [contract reader](../../tools/bndroid/src/contract/mod.rs)
checks four SDK JARs against the extracted manifest. It reads DEX class
definitions, including v041 containers, and matches 360 declared methods
and their transaction fields against [Android 16](../../tools/bndroid/src/contract/android16.tsv).
The Binder build imports only validated numeric transaction IDs.
A changed interface requires reviewing the corresponding decoder.

Android's `app_process` needs a DEX entry point. The [Rust loader](loader/src/lib.rs)
emits a class with a Binder constructor, two native declarations and
a `main` that loads `libbndroid_stage.so` and calls the preparation function.
D8 produces the small DEX. The preparer uses JNI to invoke the installed
Framework parser, verifier and typed parcel writers. Only the parser
profiles can open the bootstrap and the staging library. The
[application manager](manager/src/main.rs) holds no JVM reference.
Only its [kernel adapter](manager/src/kernel.rs) permits unsafe Rust.

The SDK supplies the original ART, Framework, Bionic, libbinder and
ServiceManager binaries from local, verified inputs. The separate
[Android SDK device](../../docs/milestones/androidbox/ANDROID_SDK.md)
boots Google's Android image and uses its system services.

The three Java source trees under `user` each build an actual Android APK.
[Preview](../android-preview/AndroidManifest.xml) is test instrumentation
for the software display, [Home](../android-home/AndroidManifest.xml)
is an Android launcher and keyboard, and [Transfer](../android-transfer/AndroidManifest.xml)
is an optional document and share target. The application and Preview
share a VM. Only use trusted APKs with imported files.

Home and Preview include `libbndrdesk.so`. The release library has no
standard library dependency. The SDK loads it from the installed APK.
For AndroidBox with system bars, the image builder adds a read-only
copy in the target's temporary native library directory. It refuses
a name collision. The target APK bytes and signing identity stay intact.

For local search, the APKs share [Unicode folding and aliases](../android-preview/AppSearch.java).
The AndroidBox [finder](../../crates/bndr-handset/src/finder.rs) receives
only 12 four-bit ranks, orders them and maps taps to the same coordinates
used for rendering. An empty slot cannot activate a task. Search has its
own [bounded input connection](../android-preview/FinderInput.java).
No text, Android object or Activity pointer crosses these JNI calls.
The Android views own touch events, accessibility and canvas drawing.
The Rust crate owns gesture decisions, time arithmetic, motion curves,
unit conversions and preference encoding. The [pull-down policy](../../crates/bndr-handset/src/shade.rs)
uses coordinates, duration and boolean flags. Only the Home APK receives
the user's notification access state or displays notification content.
The SDK Notes provider shares one current version number and timestamp
with the paired launcher. Its signature permission and provider are
absent from AndroidBox boot images.

The independent [Rust probe workspace](../../fixtures/art-runtime/native-probes)
checks Bionic properties, Binder transport, event queues, timers, signal
delivery, memory mapping, process metadata and JNI. Its JNI library belongs to
the signed managed workload. No native probe is installed in a
`framework-apk` application image.
A separate [no_std workspace](../../fixtures/Cargo.toml) supplies the Linux
entry, Bionic CRT, dynamic loading, pthread and Counter JNI workloads.
The Java fixtures are Android applications or DEX clients of the upstream
VM and Framework. The [runtime build planner](../../tools/bndroid/src/runtime.rs)
and [APK builders](../../tools/bndroid/src/apps) select the target
toolchains, generate application configurations, compile the DEX entry
point and publish the needed Android ABI artifacts. The
[Rust guest image builder](../../tools/bndroid/src/rootfs) assembles the
read-only files, checks runtime hashes and selects the launch policy.
Shell and Python still coordinate application scenarios, guest launch
and evidence collection.

## Run and verify

Use the [SDK and NDK setup](../../docs/milestones/androidbox/APK_BINDING.md#running-the-profile)
and run these commands from the repository root.

~~~sh
./Bndroid.command --check
./Bndroid.command --demo gestures --locale zh-CN --capture
./Bndroid.command --demo pair --locale ja-JP --capture
./Bndroid.command --apk /path/to/trusted.apk
~~~

The host and Android workspaces have independent lockfiles. The Android
manager and controller require the contract from an installed SDK.
The host checks below need no SDK. The navigation run needs the same
inputs as a regular foreground APK.

~~~sh
host="$(rustc -vV | awk '/^host:/ {print $2}')"
cargo test --locked --target "$host" -p bndr-sm -p bndr-handset --lib
cargo test --locked --manifest-path tools/bndroid/Cargo.toml --target "$host"
cargo test --locked --manifest-path user/android-runtime/Cargo.toml --target "$host" -p bndroid-stage -p bndr-binder
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation -- --reorder
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation -- --single-task --sdk
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation -- --single-task
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation -- --reset --sdk
cargo run --locked --release --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin check-navigation -- --reset
~~~

The [navigation APK](../../fixtures/art-runtime/navigation/Library.java)
visits a library, album and photo. It returns to an existing library,
recreates an album, returns a second time, then replaces the root both
from a child and from the root itself. The check compares thirteen
rendered text values, Android callbacks, manager depths, window removal
and final shutdown. The second run verifies sixteen steps that move a
middle Activity and the root to the foreground, preserve stopped windows,
reuse a visible Activity, and give clear-top precedence. Append `-- --sdk`
to the first command or `--sdk` after `--reorder` to check the same
rendered text values on the stock SDK device. Only the custom kernel
check reads the manager and lifecycle logs.

The `--reset` sequence checks six complete task replacements over
fourteen taps. The test Activity verifies `isTaskRoot()`, the delivered
component and flags each time. The guest also checks the exact creation
and destruction order and that new children return to the new root.

The `--single-task` variant changes the launcher declaration in a
temporary manifest. It reuses the original library from an album, a
photo and the library itself. Fourteen taps check explicit calls,
package actions, effective flags, page values and the root left after
Back. The custom-kernel run also checks every pause, stop, destruction
and resume in the six deliveries.

The original application suite and its inputs are
listed in the [compatibility matrix](../../docs/milestones/androidbox/APK_MATRIX.md).
