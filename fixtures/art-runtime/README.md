# Local ART bring-up

This fixture invokes the installed image's unmodified `dalvikvm64` and `libart.so` on Bndroid. The default `java` gate runs the standard DEX program twice, including collections, strings, arithmetic and a caught exception, and verifies normal exits and complete resource cleanup. The `help`, `memory` and `signals` gates separately verify the ART frontend and native kernel prerequisites. These are not APK, ActivityThread or Framework acceptance gates.

[Rust build selection](../../tools/bndroid/src/apps/abi.rs) accepts
an explicit list of ART workloads. It builds only the requested native
probe. Each Java test compiles in its own scratch directory so old
class files cannot enter a later DEX. The [managed JNI library](native-probes/jni/src/lib.rs)
uses a scoped native thread, a global class reference and the worker's
own VM attachment. No activity, service or AndroidBox installation
depends on the ABI probe workspace.

The `managed` gate loads DEX and an aligned JNI library directly from an owned, signed APK. Its command-line entry validates Java threads/monitors/interruption, moving GC and weak references, JNI arrays/exceptions and an attached native thread. It verifies classloader namespace isolation and complete cleanup in two generations. This exercises APK contents through ART and the linker; ActivityThread, package installation and app graphics remain separate work.

Prerequisites are the existing arm64 SDK system image, emulator/ADB, NDK r27b, SDK build-tools 36.1.0, JDK, Rust and QEMU. Runtime acquisition uses the installed SDK. The optional service extension also requires host erofs-utils. [ADR 0001](../../docs/decisions/0001-android-runtime-baseline.md) records the frozen baseline and local-only distribution boundary.

```sh
python3 scripts/extract-bionic-runtime.py \
  --system-image "$HOME/Library/Android/sdk/system-images/android-36.1/google_apis_playstore/arm64-v8a" \
  --output .bndroid/runtime-inputs/art --include-art
BNDROID_ART_MODE=help scripts/check-art-runtime.sh
BNDROID_ART_MODE=memory scripts/check-art-runtime.sh
BNDROID_ART_MODE=memfd scripts/check-art-runtime.sh
BNDROID_ART_MODE=binder scripts/check-art-runtime.sh
BNDROID_ART_MODE=poll scripts/check-art-runtime.sh
BNDROID_ART_MODE=properties scripts/check-art-runtime.sh
scripts/check-art-signals.sh
scripts/check-art-runtime.sh
BNDROID_ART_MODE=managed scripts/check-art-runtime.sh
```

The extraction destination must not already exist. Set `BNDROID_ART_RUNTIME_DIR` for another receipt directory, including an existing `target/android-runtime-inputs/art` cache. The helper uses an isolated, read-only, offline temporary AVD, pins its own serial and identity, copies only the selected runtime/core-Java inputs, retains notices and provenance, and terminates its owned process. It never operates existing AVDs or physical devices. The measured extraction has 66 named inputs / 74,543,749 bytes, including resolved symlink sources and dependencies from the ART, runtime, i18n and statsd APEXes and platform shared libraries. APEX identities, linker configuration, boot-classpath environment and hashes remain beside the files under ignored `.bndroid/runtime-inputs/`. Receipts predating namespace metadata must be re-extracted into a new directory; the builder rejects missing or altered configuration hashes.

Runtime inputs and new gate evidence live outside Cargo's `target/`: inputs in
`.bndroid/runtime-inputs/`, logs/receipts/disks in `.bndroid/art-runtime/check.*/`.
Compiler caches still use `target/art-build`. Cargo cleanup must not be used to
manage acquired inputs or retained evidence. These local directories are ignored
by Git; remove a specific old run only after retaining any evidence you need.

Managed mode also uses the existing Android 36 platform jar, aapt2, zipalign and apksigner. It signs the owned `org.bndroid.runtimeprobe` APK with the repository's public test-only AndroidBox key, verifies APK v2 signing and alignment, and retains `managed.apk`, `apk-signature.txt` and `apk-badging.txt`. The root contains the APK and an intentionally inaccessible system-library copy for the namespace negative check, with no loose managed DEX or extracted application library. The root receipt includes the APK hash. No production signing material or upstream runtime binary is imported.

The ART-only gates build a verified immutable USTAR root, a standard DEX program, native probes, and a separate `art-runtime` kernel. QEMU receives 512 MiB RAM, one CPU, a temporary writable disk overlay, and fresh host entropy. A supervisor retains `serial.log`, input receipts, build logs and `summary.json`, then stops only its QEMU process. Tracing is off by default; `BNDROID_ART_SYSCALL_TRACE=1` enables per-syscall/abort diagnostics, which add substantial overhead and can interleave console output. ART has a 90-second guest limit and a 120-second default host timeout. A missing proof, unexpected exit, fault, panic or timeout fails the command.

The [signal workload](native-probes/src/bin/signals-probe/main.rs)
checks the ARM64 signal context and alternate stack. Rust owns
[worker waits and clock checks](native-probes/src/bin/signals-probe/waits.rs).
The [short register sequence](native-probes/src/bin/signals-probe/registers.S)
is linked through Rust's integrated assembler. `scripts/check-art-signals.sh`
runs normal delivery and the five isolated termination checks.

The [memory workload](native-probes/src/bin/memory-probe/main.rs) checks
[proc and log transport](native-probes/src/bin/memory-probe/process.rs),
[paging and accounting](native-probes/src/bin/memory-probe/pages.rs)
and [mapping moves](native-probes/src/bin/memory-probe/remap.rs).
The independent [memfd workload](native-probes/src/bin/memfd-probe.rs)
uses aliases, seals, private mappings and a 64 MiB ART-style cache layout.
It leaves peak memory and resource cleanup to the kernel's own counters.

The [identity workload](native-probes/src/bin/launch-probe)
keeps [timer and signal interactions](native-probes/src/bin/launch-probe/timers.rs),
[service policy](native-probes/src/bin/launch-probe/policy.rs) and
[Binder messages](native-probes/src/binder.rs) independent. Run
`BNDROID_ART_MODE=framework-identities scripts/check-art-runtime.sh`
for the two native roles, or substitute `framework-services` to check
lookup and ping against the SDK's original service manager.

The [poll workload](native-probes/src/bin/poll-probe.rs) uses
[owned descriptors](native-probes/src/lib.rs) for Bionic eventfd,
nonblocking I/O, epoll, vectors, contention, timeout and nested waits.
A worker deliberately stays blocked through process exit. The kernel
receipt must show the wait and descriptor were reclaimed. Waits that
exercise close and reuse pass numeric descriptors without borrowing a
Rust file beyond its lifetime.

The [two Rust Binder peers](native-probes/src/bin/binder-probe) separate
[driver events](native-probes/src/bin/binder-probe/events.rs),
[object translation and death](native-probes/src/bin/binder-probe/objects.rs)
and [file transfer](native-probes/src/bin/binder-probe/files.rs).
The independent tests derive ioctl numbers from the NDK's LP64 header.
The guest kernel does not provide the decoder used by these clients.

The `binder` mode adds matching `binder-runtime` kernel/init features and launches
two concurrent native Bionic peers instead of two sequential generations. One
registers as context manager; the other sends real byte transactions through
`/dev/binder`. The probe verifies authenticated identity, replies, ordered one-way
messages, an 8,201-byte payload, interrupted blocking reads, descriptor close/reuse,
read-only mapping faults, invalid user buffers, an outstanding call at service
close and death notification/acknowledgment. It requires both zero-status exits,
matching kernel process identities and zero live connections, transactions,
buffers, threads, waits, pages, tables and file descriptions.
The object phase adds strong/weak exports, nonzero handles, object round trips,
reference acknowledgments, two nested callbacks, per-object one-way ordering,
malformed-transfer rollback and two additional death subscriptions. The verifier
also requires zero live nodes, handle references and synchronous call frames.
`binder_transport_verified` covers these bounded native transport operations.
The FD phase also transfers actual memfd/eventfd descriptions, checks shared
offsets and CLOEXEC, shrinks and regrows foreign shared and private mappings,
verifies isolated edits on both sides of a Binder transaction, enforces cross-process
seals, exhausts both recipient tables, retries a failed blocking receive and
retains a file after peer exit. Nested epoll drives nonblocking Binder reads.
SG/FD-array transfer, ServiceManager and app permission/capability policy remain
open. See [Binder Files-2](../../docs/milestones/androidbox/BINDER_FILES_2.md).

The `poll` mode runs two native generations through actual eventfd/epoll objects.
It tests counter/semaphore behavior, vectored I/O, nested/edge/one-shot watches,
timeouts, blocked-descriptor reuse, competing readers, invalid/unmapped buffers,
signal interruption/restart, atomic temporary masks and exit with a waiting
sibling. `event_poll_verified` requires kernel wait/wake/timeout counters and full
resource cleanup. Epoll currently supports eventfd, timerfd, Binder and nested epoll targets;
other device readiness remains separate work.

Binder now has independent framework/hardware/vendor device domains. Descriptor
close flushes waiting reads with BR_NOOP while retaining their original open file;
the reply test continues through a surviving duplicate. This lets the original
Framework pool detach during normal shutdown. See
[Framework Looper-0](../../docs/milestones/androidbox/FRAMEWORK_LOOPER_0.md).

Java mode currently uses ART's interpreter option, a 4 MiB initial / 16 MiB maximum heap, matching core-library DEX jars, and no image compiler. These diagnostic limits reduce initial memory demand; they are not the final app runtime configuration. The program must produce its collection/arithmetic/exception marker in two distinct process generations before `managed_java_verified` becomes true.

The `framework-identities` mode uses two Init-selected profiles (UID/GID 1000 and
10000), authenticates their auxiliary-vector/signal/Binder identities, denies
application context-manager registration, and checks timerfd/ppoll waits and
complete cleanup. `framework-services` instead launches the original
ServiceManager and a client using the original libbinder_ndk lookup/ping path.
The daemon now starts with Init-issued native service permissions, authenticated
Binder SIDs and its own live readiness-property publication. The client verifies
lookup/ping and denied property spoofing/unknown-service access. Init reaps the
client and terminates/reaps its owned daemon. ActivityThread and broader provider
integration remain open. See [Service Policy-1](../../docs/milestones/androidbox/SERVICE_POLICY_1.md)
for current limits/evidence and [Service Bootstrap-0](../../docs/milestones/androidbox/SERVICE_BOOTSTRAP_0.md)
for offline input preparation.

`check-art-signals.sh` runs one positive handler/synchronization gate and five deliberately failing programs. They test corrupt PSTATE, kernel PC, malformed FPSIMD data, an inaccessible alternate stack and group SIGKILL with a waiting sibling and full realtime queue. Negative modes pass only when the expected group fault is followed by complete cleanup. They can be selected individually with `BNDROID_ART_MODE=signals`, `signal-bad-frame`, `signal-bad-pc`, `signal-bad-fp`, `signal-guard` or `signal-default`. Run ART gates sequentially: they share a build directory but own separate disks and QEMU processes.

The root includes verified global/ART linker namespace policy and canonical Bionic aliases; it no longer uses a global diagnostic library search path. The memory probe also covers process snapshots/accounting, stack guards, large reads, shared read-only files, anonymous remapping and the bounded Android log endpoint.

The memory probe now checks actual anonymous discard/RSS reduction, user/kernel demand-zero faults, retained protections and process/thread CPU clocks across sleep and thread reaping. Discard also covers private mutable files and deferred private archive pages. Shared discard and general file remapping remain unsupported. The managed workload retains a 16 MiB Java heap and performs 64 MiB allocation turnover per generation; this is a measured integration workload, not a broad app-memory guarantee.

The `memfd` gate checks real shared physical backing, positional/shared-offset I/O,
descriptor reuse, mapped lifetime after close, truncate/SIGBUS and zero growth,
write/grow/shrink/future-write seals, and generated AArch64 code through separate
RW/NX and R/X aliases. Each generation must return from four deliberate faults.
These cover a write to RX, execution from RW and loads from shared and detached
private pages beyond truncated EOF. All eight signal frames and all process
resources must be reclaimed. The kernel must count copies on both application
stores and system calls. The private views also check discard and writes after
sealing and descriptor reuse. See [the memfd checks](../../docs/milestones/androidbox/ART_MEMFD_0.md#private-file-mappings).
Single RWX mappings remain forbidden.
[ADR 0002](../../docs/decisions/0002-linux-abi-release-and-code-cache.md) explains
the partial ABI release string, code publication model and unchanged memory bounds.

See [ART Managed-0](../../docs/milestones/androidbox/ART_MANAGED_0.md) for current APK/GC/JNI evidence and limits. [ART Signals-0](../../docs/milestones/androidbox/ART_SIGNALS_0.md), [ART Process-0](../../docs/milestones/androidbox/ART_PROCESS_0.md) and [ART Frontend-0](../../docs/milestones/androidbox/ART_FRONTEND_0.md) retain earlier milestones. Missing timezone/proc/tracing data and unsupported optional scheduler/directory calls remain visible in the summary; `full_android_apps` remains false.

## APK Application startup

Run the signed Counter app with [the APK runner](../../scripts/run-android-apk.sh).
It prepares required local inputs, verifies the application, creates a temporary
disk, and runs the headless Framework lifecycle. The [preview guide](../../docs/milestones/androidbox/APK_PREVIEW.md)
covers interactive windows, headless capture, private providers and files,
the optional arm64 JNI app, the API 35 [SQLite notebook](notes/) and the original
Android 16 SDK Paint Activity.
The [SDK demo helper](../../scripts/run-android-sdk-demo.py) uses only the
local, read-only system image and a temporary signed application copy.
See [the setup and supported subset](../../docs/milestones/androidbox/APK_BINDING.md)
before trying another APK.

## Framework entry

`BNDROID_ART_MODE=framework-activitythread scripts/check-art-runtime.sh` enters
the original `android.app.ActivityThread`, registers its application thread with
the native application manager, verifies the original main-handler callback and
reclaims the supervised process after Binder death. It requires the additional
verified Conscrypt inputs described in [ActivityThread startup](../../docs/milestones/androidbox/ACTIVITY_THREAD_0.md)
and [the manager guide](../../user/android-runtime/manager/README.md). There is no owned Java
entry or application DEX in this mode. This does not bind an APK or create an
Activity window; `full_android_apps` remains false.

Extract the full source boot classpath, platform resources, timezone data and the recursive native dependencies of unmodified `app_process64` into a separate receipt directory:

```sh
python3 scripts/extract-bionic-runtime.py \
  --system-image "$HOME/Library/Android/sdk/system-images/android-36.1/google_apis_playstore/arm64-v8a" \
  --output .bndroid/runtime-inputs/framework --include-framework
BNDROID_ART_MODE=framework-help scripts/check-art-runtime.sh
BNDROID_ART_MODE=framework scripts/check-art-runtime.sh
```

The measured input set contains 349 files / 265,085,778 bytes and 46 boot jars, including the source netbpfload version metadata read by libmeminfo and `libframework-connectivity-tiramisu-jni.so`, loaded dynamically by TrafficStats. The JNI library retains its original Tethering APEX path and has its own recursive ELF dependency inventory. All 66 earlier ART inputs retain their original hashes. Required libraries are selected from the active Android APEX/platform inventory; the original global and ART namespace policy remains in force. This does not acquire Google applications, Play services or vendor APKs. Inputs/notices stay local and are not included in Git.

If the Framework extension is interrupted after its ART receipt was produced, repeat extraction with `--resume-framework --include-framework` and the same output. This also upgrades an older completed receipt missing the version metadata or runtime JNI dependency. The helper checks source identity, existing file/metadata hashes and each saved progress entry. It atomically checkpoints successful pulls and replaces the final receipt only after dependencies resolve. A completed receipt containing all required metadata and the entire runtime JNI dependency graph returns without starting an emulator. Each actual extraction still uses and stops its own temporary offline AVD.

The current full attempt loads the JNI library through the unchanged Tethering
namespace, opens/maps Binder, starts its pool and enters the Java probe through
`RuntimeInit.nativeFinishInit`. The gate now passes: both cold launches perform
Parcel/Bundle round trips, wake a sleeping Looper from another Java thread,
execute a delayed callback, return normally, destroy the VM and exit zero.
All 16 workers and process resources are reclaimed. This is a command-line
Framework entry, not an Activity, system-service loop or full-app acceptance.
[Framework Looper-0](../../docs/milestones/androidbox/FRAMEWORK_LOOPER_0.md)
records the evidence and remaining scope.

APK sessions select `apk-large-rootfs` when the actual archive exceeds
320 MiB and fits 352 MiB. Larger archives select `apk-expanded-rootfs`
with a 640 MiB limit and a 2 GiB guest. The latter shares only the RAM
geometry with the paired configuration. The single-app resident allocation
cap remains 608 MiB. The host and guest both record the selected capacity.

Framework modes select `framework-runtime`: one CPU, 1 GiB guest RAM, a 320 MiB immutable archive / 512-entry catalog, 512 file descriptors, 4,096 mapping regions, a combined 512 MiB physical budget for private pages and memfd backing, and 512 page-table pages. Shared aliases do not allocate a second physical copy. The ART-only bounds remain unchanged. The Framework guest/host timeouts are 300/360 seconds because loading and reclaiming hundreds of libraries exceeds the earlier two-launch bound. The source boot and compiler boot classpaths are supplied through the startup environment. No alternate Java/Framework implementation or global library search override is supplied.

`framework-help` requires authenticated AndroidRuntime start/zero-exit and ART help records from both process generations, followed by complete native cleanup. Help is logged through AndroidRuntime's `vm-printf` hook rather than standard output. It proves native loading and argument parsing, not Java VM or Activity startup. `framework` is a separate integration gate: both authenticated Parcel/Bundle/Looper sequences, actual cross-thread wakeups, delayed callbacks, Binder flush returns and normal exits are required. A missing stage remains failure; `full_android_apps` stays false when this narrower probe passes.

Framework proc-map snapshots have a 512 KiB text bound, proportional to that
profile's larger VMA allowance; ART-only snapshots retain 128 KiB. The complete
teardown scan exceeds the earlier bound. The existing kernel heap and physical
budgets remain in force, and snapshot failure never publishes truncated maps.

The read-only boot-property area contains declared public ABI, native-bridge and Bndroid product values, plus the version metadata of the frozen API 36.1 / Android 16 inputs. The builder rejects a different API source instead of guessing its build version. These values describe the supplied Framework libraries and do not claim full application compatibility. Unmodified Bionic reads its supported pre-split binary format; there is no writable property service or private property namespace. `properties` independently verifies lookup, callbacks, all 13 properties, real timed waiting, CLOCK_BOOTTIME advancement across that wait, and rejected file/shared-map writes. The memory gate additionally verifies fixed-address anonymous relocation, including equal-size/shrink/growth, preserved read-only access, destination replacement, neighboring mappings and atomic failure.
