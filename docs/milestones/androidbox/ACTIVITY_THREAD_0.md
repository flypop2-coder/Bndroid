# Original ActivityThread registration

The application profile now enters the frozen Framework's
`android.app.ActivityThread` through original `app_process64` and ART. A native
application manager accepts `IActivityManager.attachApplication`, retains the
original `IApplicationThread`, and sends `schedulePing(RemoteCallback)`. The
original handler processes that message on the application's main Looper.

This is application-thread startup, not an APK launch. No APK is bound, no
Application object is created, and no Activity window is displayed. A1–A6 remain
open. The integration packages no repository-owned Java entry or DEX.

## Native ownership and original contracts

The allocation-free application lifecycle in `crates/bndr-sm` owns the launch
permit, authenticated UID/native profile, start sequence and retained endpoint.
The same Rust implementation is linked into `user/app-manager` through an
internal FFI adapter. Binder exposes this state without maintaining a separate
permission or process database. Only Init holds native process creation and
termination authority.

The application manager registers the original `activity` service and an owned
control endpoint through the unmodified ServiceManager. A product service-context
overlay declares only the control endpoint. The original service-context files
and `activity_service` label are unchanged. An unauthorized controller attachment
is rejected before it can consume the application's launch permit.

The manager transitions from AwaitingAttach to Attached only after checking the
native UID/profile and launch sequence. A per-launch callback becomes Responsive
only after authenticating the returning Binder identity. Oneway callbacks carry
PID zero; they are tied to the retained synchronous-attach PID through UID,
profile, callback capability and sequence. Actual endpoint death transitions the
binding to Dead. Old callback/death events cannot affect a later launch, even if
its PID and endpoint token are reused.
The manager clears the shared readiness property on death; acceptance requires
the authenticated revocation before the terminal lifecycle record.

Selected AIDL transaction numbers and method descriptors are extracted from the
SHA-verified frozen Framework DEX during the build. Missing, duplicate or changed
contracts fail before packaging. The adapter implements only these operations;
other calls return unknown transaction. Upstream
[ActivityThread](https://raw.githubusercontent.com/aosp-mirror/platform_frameworks_base/android16-release/core/java/android/app/ActivityThread.java)
defines the original attach and main-handler ping path. The source
[app_process entry](https://raw.githubusercontent.com/aosp-mirror/platform_frameworks_base/android16-release/cmds/app_process/app_main.cpp)
resolves the entry class before invoking its main method. ActivityThread is
already on the boot classpath, so no application CLASSPATH is added.

The current native manager accepts one immutable launch permit per process.
The policy library supports a new sequence after death, but resident supervision,
dynamic package-derived launch grants and APK binding are not yet connected.
The default manager remains resident after death; `--exit-on-death` is used only
for the bounded integration run.

## Verified Conscrypt acquisition

ActivityThread initializes certificate providers before attaching. The first
run, `check.HylMtd`, reaches the original entry but fails because
`libjavacrypto.so` is missing. All four native processes and nine workers are
reaped, with no remaining pages, tables, files or Binder/poll resources. This
failure remains recorded.

`scripts/extract-activitythread-inputs.py` adds the original Conscrypt JNI closure
from the same installed SDK image. It verifies the previously recorded whole
image hash, package properties, original app_process and Conscrypt-jar anchors.
GPT/liblp extraction, EROFS reads, bounded compressed-APEX ZIP extraction and
read-only ext4 debugfs operate on temporary copies without mounting or modifying
the SDK. The receipt records the image and unwrapped APEX payload hashes.

All 354 prior input records remain unchanged. Four original APEX libraries
(`libjavacrypto`, `libcrypto`, `libssl`, `libc++`) bring the local set to 358 files
and 269,557,677 bytes. The source linker namespace policy is unchanged; Conscrypt
loads in its original isolated namespace. Packaging refuses a missing JNI graph.
These binaries and local runtime evidence are ignored by Git.

```sh
python3 scripts/extract-activitythread-inputs.py \
  --runtime .bndroid/runtime-inputs/framework \
  --system-image "$ANDROID_SDK_ROOT/system-images/android-36.1/google_apis_playstore/arm64-v8a"
BNDROID_ART_MODE=framework-activitythread scripts/check-art-runtime.sh
```

## Execution and acceptance

Init launches original ServiceManager (UID 1000), the native application manager
(1001), original ActivityThread (10000), and the owned controller (1002).
The controller proves denied foreign attachment, waits for original Bionic
property/futex readiness, and checks native Responsive state. Init reaps the
controller and terminates/reaps its application; the manager observes actual
Binder death and exits normally. Init finally terminates/reaps its daemon.

Acceptance distinguishes two normal exits from two forced exits. It requires
ordered attach/Looper/client/death records with matching native identity,
two oneway messages, four Binder participants, and complete process, worker,
memory, file, Binder and event reclamation. It does not claim normal application
VM shutdown: this application is intentionally terminated by its supervisor.

`check.7v15Yp` reaches the complete actual lifecycle and zero-resource cleanup,
but the initial parser incorrectly expects five Binder opens from the earlier
provider-restart mode. The new graph has four participants and no restart; the
check now requires four, with a negative case for three. The old failure receipt
is preserved. That run also reveals duplicate Framework DEX extraction from
putting a boot jar in the application classpath. The launcher now uses only the
verified boot classpath for this boot-class entry, avoiding the redundant load.

The final run `check.SN2x7W` passes with readiness revocation. It records 17
Binder submissions, 15 replies, two oneway calls, 15 authenticated security
contexts and one death. All four child processes and nine workers are reaped.
There are 97,154 Linux calls, 112,760 peak private pages and 180,830 reclaimed
pages. No live pages, tables, files, Binder objects or event watches remain.
The temporary disk is unchanged. The native bridge regression `check.vsIIpv`
also passes with complete cleanup. Both AArch64 Clippy builds pass with warnings
denied, including the syscall tracing configuration.

RAM, native heap and guest/host deadlines retain the existing Framework limits.
The main remaining integration is package-derived ApplicationInfo and original
bindApplication, followed by Application/Activity lifecycle, data, resources,
permissions, windows and input. `full_android_apps` remains false.
