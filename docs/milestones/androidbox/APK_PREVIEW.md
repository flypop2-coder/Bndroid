# Android Activity preview

The [APK runner](../../../scripts/run-android-apk.sh) opens one signed APK on
Bndroid in QEMU. It uses the [local SDK inputs and package admission checks](APK_BINDING.md).
Run one guest build at a time. Use trusted APKs on this experimental system.
The runner saves its receipts, screenshots and logs in a local
`.bndroid/art-runtime/check.*` directory. Avoid sharing that directory.

## Quick start

On Apple Silicon with HVF support, try the following from the repository root.
Remove the environment variable for QEMU's slower TCG path.

```sh
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --window
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --capture --native
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --capture fixtures/androidbox-resource-demo/androidbox-resource-demo.apk
```

Wait for the Android screen. QEMU on macOS scales the portrait display
to fit the desktop. Set BNDROID_QEMU_DISPLAY to select another QEMU
display backend. The first build prepares the runtime, then two
separate VMs start in the guest. In the Counter, **加一** increments the number
and **清零** resets it. Give the QEMU window focus and press F12 to finish
the session (Fn-F12 on some keyboards). The preview also expires after about
ten minutes. Closing QEMU directly interrupts the cleanup checks.

| Option | Last observed operation |
| --- | --- |
| No mode | Application creation and synchronous finish-attach reply |
| `--activity` | MAIN/LAUNCHER through start and an ordered main-thread callback |
| `--window` | Resume, software display and interactive pointer input |
| `--capture` | Resume, capture the guest scanout and stop via a virtual F12 |
| `--native` | Use the Counter build containing `libcounter.so` with any mode |

Pass a path to a signed monolithic APK in place of `--native` to try a
different app. The original file is never rewritten. With no path, the
runner builds a Java Counter by default. The two Counter variants differ in
how they compute an increment.

A successful run prints `framework-apk-passed` and the evidence directory.
Open `summary.json` for the package name, APK hash, selected checks, resource
cleanup, disk hash comparison and diagnostics. Capture saves `activity.png`.
Only the built-in Counter example also gets automated taps, `increment.png`
and `reset.png`. The screenshots are taken from QEMU's RAM framebuffer.
Hashes in the receipt refer to the saved PNG files. A single uniform image
cannot pass the capture check. The check rejects a process crash even after
a successful first frame.

## Compare local runs

Use the directories printed by the runner. The offline report reads only
the supplied evidence directories and skips other ART profiles. It checks
the APK and Framework identities against the rootfs receipt and verifies
stored capture hashes. A failed run retains its status and diagnostics
without receiving any passing checks. Missing or inconsistent evidence
produces a nonzero exit. These local receipts assume a trusted host.

```sh
python3 scripts/android_apk_report.py .bndroid/art-runtime/check.{H29EwN,LIEw3e}
python3 scripts/android_apk_report.py --json .bndroid/art-runtime/check.{H29EwN,LIEw3e}
```

Replace the example IDs with your own. The table distinguishes binding,
private file checks, JNI, Activity start, frame presentation and verified
taps. The JSON includes full hashes, target SDK, build fingerprint and
Linux call count where available. Diagnostics group observed Binder calls,
syscalls, missing services, fatal exceptions and signals. Some calls are
optional. The report omits raw app messages. It still identifies packages
and builds, so review it before sharing.

## Implementation and limits

* A short-lived parser running the original Framework builds an explicit
  MAIN/LAUNCHER intent, ActivityInfo, configuration, task bounds and a
  ClientTransaction with launch, start and optional resume items. The
  native manager retains its own live token and Binder endpoints after
  the parser exits. It guards launch with the finished bind, credential
  checks, launch sequence and an ordered IApplicationThread callback.
* The platform AIDL proxy serializes the request. Binder preserves the
  original local node flags when a handle is passed back to its owner.
  The display is a single 720 × 1600, 320 dpi device. The product supports
  selected display, user, window and task queries, read-only settings and
  default scale values. The launcher uses a copy of ActivityInfo with
  GPU acceleration disabled. Installed metadata retains the manifest flags.
* Only the two display modes load the separate, locally signed
  [Instrumentation APK](../../../user/app-manager/preview). Its target comes
  from the verified package snapshot. The app's ActivityThread runs the
  Activity on its main Looper. The adapter keeps the decor detached from
  the compositor, measures and lays it out, and draws Android's Views into
  a software Bitmap through Canvas. A size-sealed shared memory descriptor
  crosses Binder. A separate broker checks caller profile, UID and PID
  and owns the kernel display and input grants.
* The broker consumes virtio absolute pointer packets. For clickable Views
  the adapter checks press and release targets and calls their real
  `performClick()` listeners. Other touches go to `dispatchTouchEvent()`.
  Detached views cannot rely on ViewRoot's deferred click queue. The
  Counter capture checks the app's count logs and the changed pixels above
  the buttons. The adapter unmaps and closes the buffer before the broker
  exits. Init terminates the app under supervision.
* Full ViewRootImpl attachment, SurfaceFlinger, GPU surfaces, native input
  channels, complex gestures, keyboard text entry, IME, multiple Activities,
  background execution, unrestricted services and networking remain open.
  Detached view invalidation, animations and custom touch behavior can
  differ from an attached window. Apps requiring providers, split APKs or
  other missing services may fail. `full_android_apps` stays false.

## Temporary application files

The target Application runs as UID 10000. Its immutable launch profile names
the admitted package. Only that process has the two package directories
under /data/user/0 and /data/user_de/0. The /data/data alias refers to the
first directory. Both directories belong to one in-memory volume with an
8 MiB page budget and 256 entries including the default directories. The
volume uses charged guest pages and disappears when the app exits. The
separate 8 MiB disk overlay still protects the guest's base image.

Files support independent opens, shared duplicate offsets, append, truncate,
sync to guest memory, directory queries, rename, deletion and readback
through already-open descriptors. The package root cannot be removed.
Paths with parent traversal are rejected. Private file handles cannot be
sent to another process or mapped as executable code. These limits also
exclude file mappings for databases, shared storage and persistence across
guest launches. There is no Android lock screen or data encryption here.

The Counter exercises Android file I/O, append, sync, atomic replacement,
directory listing, unlink and SharedPreferences XML reload. It reopens the
count file after every change before updating its label. A new run starts
at zero. The runtime checks the disk base before releasing the generated
rootfs and storage images. Set BNDROID_KEEP_RUNTIME_IMAGES=1 to keep them.

## Native library checks

The native build packages a 16 KiB-aligned NDK arm64-v8a library in the signed
APK. Admission extracts the verified library under the app's read-only
`lib/arm64` directory. `System.loadLibrary` runs through the app class loader
and the original Android linker. The example checks the library path with
`dladdr`, JavaVM identity, UID, function result, executable code, writable
data, read-only relocated data inside PT_GNU_RELRO, and rejection of an RWX
mapping. The app uses the JNI function when its increment button is tapped.

```sh
BNDROID_ART_ACCEL=hvf python3 scripts/check-android-apk.py
```

This grouped check compares library addresses in two fresh guests using the
same signed APK. Each APK profile gets an independent high mmap offset from
host entropy. Fixed layouts, the initial linker, the stack and explicit hints
remain outside this randomization. The middle run builds a separate negative
fixture which sends SIGKILL to its own app from JNI. The ordinary runner must
report failure. The check requires the fault to belong to that application
generation, full thread and resource reclamation, and an unchanged base disk.
Each guest boots independently. There is no in-session app restart yet.

## Local evidence from December 13, 2026

The Android 16 HVF runs used a single CPU, 1 GiB of RAM, a fresh 8 MiB base
with a temporary writable overlay and no network device.

| Observation | Native Counter | Existing Resources APK |
| --- | ---: | ---: |
| Local capture directory | `check.Dy58Fa` | `check.VR1krU` |
| Frames presented | 5 | 1 |
| Guest Linux calls | 253,799 | 254,319 |
| Binder submissions / replies / one-way calls | 149 / 135 / 14 | 138 / 124 / 14 |
| Threads created and reaped | 19 | 19 |
| Temporary disk base unchanged | yes | yes |

Counter displayed 0, 1, then 0. The initial and final PNGs had identical
SHA-256 digests. Resources showed its own title and the XML TextView
“AndroidBox resource-backed view”. That capture exposed three unsupported
socket-option calls during startup. After adding local socket timeout
handling, a follow-up run in `check.Tw0q2u` returned the same PNG hash
with 254,435 Linux calls, zero unknown syscall numbers and zero bad addresses. The native termination check in
`check.0Ytcsn` returned `apk-application-exit` with one faulted application,
five reaped processes, 17 reaped threads and zero live pages, tables or file
descriptions. The application and its parser reused PID slot 4 with different
generation numbers.

The same signed native Counter APK (SHA-256
`c0fd95a8f1d074882ee47ac736c338be86370567ccb648d5d18a0334116f0353`)
loaded the library at `0xd959c7000` in the capture and `0xeae9e3000` in the
subsequent uninstrumented Application run `check.8PL9Dl`. These two observations
check relocation across launches. They do not measure entropy strength.
