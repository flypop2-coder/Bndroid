# Implementation status

This page records implemented behavior and validation, with a September 9, 2026 platform baseline and dated updates below. Historical test counts belong to the indicated development runs; they are not a claim that every historical gate was rerun during publication. The [complete original status log](docs/archive/originals/IMPLEMENTATION_STATUS.txt) preserves detailed evidence and earlier milestones. Future tasks belong only in [TODO.md](TODO.md).

## Civi 4 Pro and Android service support — December 15, 2026

The [Civi 4 Pro preview](docs/milestones/androidbox/CHENFENG.md) passed
installation, package digest and foreground checks on the connected
Android 15 handset. The stock launcher remained selected. Hardware
checks on the disposable SDK device (`run.Q58HKj`) exercised the new
Camera2 front and rear capture, JPEG review and release, AAC recording
and playback, one synthetic location and a virtual ringing, active and
idle call sequence. The test did not call a carrier.

[Additional APKs](docs/milestones/androidbox/APK_MATRIX.md#larger-applications-and-permission-boundaries)
exposed missing volume stats and player registration, a widget refresh
with no hosts and a parent resuming under a pending shutdown.
The 369-method Android 16 contract was extracted from verified SDK
jars. The host passed 121 tests, handset rules 23, service manager 147,
kernel 509 and script suite 324. The Rust runtime and host passed Clippy.

## Six additional signed releases — December 15, 2026

The [compatibility matrix](docs/milestones/androidbox/APK_MATRIX.md#external-application-startup)
records a first frame and normal exit for six unmodified APKs on the Rust
kernel and a foreground capture for each on the temporary SDK device.
The first CalcYou run crashed during observer cleanup. The first Clock
and Calendar runs failed to forward a splash to a singleTask Activity.
All three passed after the [service changes](user/android-runtime/manager/README.md).
A target of 37 is preserved on API 36 when the minimum API permits it.

The updated Rust packages passed Clippy and 115 host, 146 service manager,
509 paired-kernel and 324 script tests. Single-task, reset, reorder and
clear-top checks ran 57 steps (`check.LoFIKF`, `check.WrtgTf`, `check.PQs0e4`,
`check.EQwvxg`). The notification run `check.YvnMSy` confirmed updates,
opening and dismissal.

## Resetting a live Android task — December 15, 2026

[Installer version 31](user/android-runtime/manager/README.md#same-package-navigation)
carries default affinity and document mode eligibility. The
[reset scenario](tools/bndroid/src/bin/check-navigation.rs) passed 14
identical UI steps on the Android 16 SDK (`run.CVBeo4`) and the Rust
kernel (`check.8du3DL`). Six resets exercised duplicate and absent
components, self-replacement, new children and returns. The kernel run
also checked 26 callbacks, four stopped-window removals and six new root
tokens. The service manager passed 144 unit tests and the host passed 115.

## Shared task previews across four languages — December 15, 2026

[Task snapshot policy](crates/bndr-handset/src/recents.rs) handles the
race between dismissing the share sheet and pausing its Activity. A
protected, incomplete or still covered window keeps its placeholder.
[The verifier](tools/bndroid/src/pair) reads the font-dependent rows of
the two editor lines. The previous fixed row included the second cursor
on an English phone. The original failed receipt remains unchanged.

Fresh English `check.zYMI0v`, Japanese `check.18c1GD`, Korean `check.Z0RKon`
and Chinese `check.9vTayo` sessions each passed ten switches, eleven visible
task cards, three ordered sender repaints and 26 authenticated screenshots.
All four base disks stayed unchanged and the temporary images were removed.
The regression covered 115 host, 20 handset, 142 manager, 509 paired-kernel
and 324 script tests.

## Guest catalog assembly in Rust — December 15, 2026

The [guest builder](tools/bndroid/src/rootfs) and [permission compiler](tools/bndroid/src/boot/permissions.rs)
were compared to the prior builders using the same local runtime files and
workload inputs. Six Bionic cases, all 22 ART modes and four more APK
variants (screen, notifications, two tasks and a fixed identity) produced
matching archive SHA-256 values, equal JSON contents and identical launch
and identity bytes when present. The native components passed formatting
and Clippy. The host passed 112 Rust tests, 324 Python tests, 142 service
manager tests and 509 kernel tests with the paired profile.

After switching the launch scripts, the dynamic Bionic and property checks
passed. The eight-app suite `suite.vt8zirp9` ran Paint, Notes, Counter,
Clock, OpenCalc, Split, the contact card editor and Contacts on fresh disks.
All eight reached destruction with unchanged base disks. All 86 screenshot
hashes and report links were verified. The two-task run is a separate gate.

## Rust Linux entry, Bionic and Counter — December 15, 2026

The [five no_std targets](fixtures/README.md) replaced the remaining C
implementations. The strict entry loader initially rejected the unwanted
unwind header. Disabling its generation for this one freestanding link
restored the two-process test (`check.bPJhfE`). Static CRT (`check.D15mRp`),
dynamic linking (`check.q92t3R`), the deliberate EOF fault (`check.jMr6Yc`)
and four pthread cases (`check.y2ygzb`, `check.nLB98A`, `check.06ntFQ`,
`check.usENUz`) passed.

The [Counter check](scripts/check-android-apk.py) accepted the same signed
APK before and after the separate process termination case. It observed
two distinct library bases, RELRO, the NDK asset, writable shared aliases,
private mappings, input and 13 captured screens. The three records are
`check.hKp2tK`, `check.O0sjzB` and `check.21pScn`. The negative case
reaped 19 threads and five processes with no live anonymous pages, tables
or file descriptions.

## Rust ART signal checks — December 15, 2026

All six modes from [the signal suite](scripts/check-art-signals.sh)
passed with the [Rust signal workload](fixtures/art-runtime/native-probes/src/bin/signals-probe).
The positive run `check.4gAYYt` delivered and returned 32 signals,
interrupted eight waits, and reaped 24 workers with none pending.
The five expected terminations were verified in `check.vqJMVb`,
`check.dXobn2`, `check.q6iBBB`, `check.1CtZ4H` and `check.xeD5og`.
The workload selector no longer invokes a C compiler to build ART
ABI probes. Android application JNI is built separately.

## Notification gesture corrections — December 15, 2026

The shared [Rust slide rules](crates/bndr-handset/src/shade.rs) now
consume raw screen travel. This prevents a moving panel from reversing
its own gesture in local coordinates. Closing is cancelled on multitouch
and the scroll owner is fixed at touch-down. The SDK journey now pulls
the OS shade directly above the active Home receipt and checks its full
localized text before tapping it. A first pass exposed an intermittent
return from an empty panel and a missing notification after reopening
Notes between observations.

All four corrected runs passed. `run.5Xu0Pf` (Simplified Chinese),
`run.IOThay` (English), `run.KzNGxN` (Japanese) and `run.Rpd4KR`
(Korean) produced 61 images each. All 244 digests and local gallery
links matched. Host and handset checks passed 96 and 18 cases,
including missing, ambiguous and out-of-bounds notification records.

## Rust memory and process workload — December 15, 2026

The ARM64 [memory workload](fixtures/art-runtime/native-probes/src/bin/memory-probe)
passed in `check.iH5VXN`. Each of two processes checked its own stack
and snapshots, logged through Bionic, moved read-only pages and compared
CPU time across a worker join. The guest discarded 4,132 pages, recorded
2,054 demand-zero pages and reclaimed 43,222 anonymous pages. No kernel
change or test threshold adjustment was needed.

## Shared memory on the Android ABI — December 15, 2026

The [Rust memfd workload](fixtures/art-runtime/native-probes/src/bin/memfd-probe.rs)
passed twice in `check.8yXCHj`. Two views of test code and the four-view,
64 MiB ART layout were exercised through Bionic. The peak was 17,541
anonymous pages. The kernel observed ten copy-on-write faults including
four user copies, six discarded pages and eight expected signal returns.
The exit record reported zero live anonymous pages.

## Two native Rust Binder peers — December 15, 2026

The independent [client and server](fixtures/art-runtime/native-probes/src/bin/binder-probe)
passed the original driver checks in `check.4iOXZL`. The guest reported
25 submissions, 14 replies, six one-way deliveries, two nested calls,
three peer deaths and five delivered descriptors. Two installations
failed with a deliberately full file table. No pending descriptors,
references, nodes, buffers, connections, transactions or call frames
survived teardown. The kernel and acceptance thresholds were unchanged.

## Rust launch identity and original ServiceManager — December 15, 2026

The [launch workload](fixtures/art-runtime/native-probes/src/bin/launch-probe)
uses an [independent LP64 Binder reader](fixtures/art-runtime/native-probes/src/binder.rs).
In `check.fmu9T5` the two roles verified their real, effective and saved
IDs, authenticated Binder delivery, timer ownership, select and signal
mask restoration. The kernel reclaimed all 18 descriptors and all
four worker threads. In `check.a28CfW` an unprivileged client queried
and pinged Android's original ServiceManager. All four transactions
received replies and no Binder buffers remained.

## Rust event and wakeup checks — December 15, 2026

[The poll workload](fixtures/art-runtime/native-probes/src/bin/poll-probe.rs)
passed twice in `check.Nbc3Ku`. The kernel reported 28 event descriptors
and 14 epoll instances, 42 closes, zero live watches, 20 threads created
and reaped, and eight signal deliveries and returns. The evidence thresholds
are unchanged. Descriptor ownership is independent of the kernel and
service code.

## ART workload builds and Rust JNI — December 15, 2026

The [workload selector](tools/bndroid/src/apps/abi.rs) owns the 22 ART
modes. The managed APK uses [Rust JNI](fixtures/art-runtime/native-probes/jni/src/lib.rs)
and shares the normal APK assembler. In `check.M7m5rH` the v2 verifier
accepted the signed APK. Both runs exercised GC, Java synchronization,
array copy-back, the attached thread callback and JNI exception
delivery. The runtime loaded the library from the APK and denied the
system copy. The [Framework client](fixtures/art-runtime/FrameworkServiceMain.java)
also passed in `check.aLxhVu`. The host passed 95 tests.

## Home notifications and pull-down gestures — December 15, 2026

[Home](docs/milestones/androidbox/ANDROID_SDK.md#notification-center)
uses the [Rust policy](crates/bndr-handset/src/shade.rs) for pull-down
regions and deliberate taps or dismissals. The two panels share one
motion and visibility controller. The Notes provider is present only
on the SDK route. External notification access is optional and was
left off throughout these checks.

The English session `run.ow72xz` and initial Chinese session `run.zhLlXT`
passed 61 captures each, including a live countdown, saving, automatic
removal after a system tap, opening a second receipt and dismissing the
third. The English run includes the corrected timer height. All 122
PNG digests and gallery links matched. The custom kernel passed the
notification and paired-app runs (`check.v51XdN` and `check.bJRqrq`)
with 55 and 26 captures. Host, handset and script suites passed 94, 17
and 324 cases respectively.

## Rust SDK image reader and original applications — December 15, 2026

[Five logical partition copies](tools/bndroid/README.md#read-a-local-system-image)
matched the previous reader's catalog and digests on the local Android
16 image. The source identity, time and size stayed unchanged. Host
Rust tests passed 94 cases and script regressions passed 324. The
independent ActivityThread configuration ran in `check.Cx641P`,
and search, keyboard and alerts ran in `check.jRwMcA`.

The new Rust launcher ran the original APKs on the custom kernel.
Paint (`check.EdrUVn`), Clock (`check.ZJfn23`), Contacts (`check.jzznDv`),
the sample contact (`check.VFTZ4R`) and the Contacts search Intent
(`check.b9p69t`) passed. These five separate launches produced 21
captures. Each receipt recorded an unchanged base disk.

## Boot properties and independent Bionic checks — December 15, 2026

The [Rust compiler](tools/bndroid/src/boot/properties.rs) builds
the property area, validates the guest zone and shares locale selection
with the launcher, SDK device and APK selector. Byte comparisons passed
14 historical maps, six service and baseline configurations, 60 regional
session combinations and 48 generated property maps. The separate
[Rust reader](fixtures/art-runtime/native-probes/src/bin/properties-probe.rs)
replaced the C property probe. It passed both Bionic executions in
`check.acCffM`. Each found 13 keys, checked callback values, timed out
waiting on a stable serial and verified the read-only mapping.
The script regression passed 324 tests. Host Rust tests passed 87.

The [APK suite](docs/milestones/androidbox/APK_MATRIX.md) after the
singleTask change passed all eight workflows (`suite.xt96tg0r`,
86 screens). The property compiler changed during this run. Byte
parity and the independent property run cover that change separately.

## Reuse of an installed singleTask entry — December 15, 2026

[Installer version 30](user/android-runtime/manager/README.md#same-package-navigation)
preserves the manifest launch mode. The live root can receive explicit
and package-directed requests. Result recipients, caller identity and
task ownership remain checked. This does not add cross-app task starts.

The same [navigation APK](fixtures/art-runtime/navigation/Library.java)
passed these checks with independently built temporary installations.

| Flow | Taps | AndroidBox | Stock SDK |
| --- | ---: | --- | --- |
| Replace standard targets | 13 | `check.Oe6eJ9` | `run.ZA1YPk` |
| Reorder windows | 16 | `check.BNQo7c` | `run.n8ELQZ` |
| Reuse singleTask root | 14 | `check.dw3n7s` | `run.vcbIxN` |

The last flow checked six deliveries, including a visible root,
one or two children, action resolution and effective flags. The
AndroidBox verifier compared 22 app callbacks and all 24 manager
events in order. The Rust service tests passed 142 cases.

## AndroidBox launcher search — December 15, 2026

The [AndroidBox launcher](docs/milestones/androidbox/APK_PREVIEW.md#phone-gestures)
can search running tasks and local tools by name, alias or package. The
[handset crate](crates/bndr-handset/src/finder.rs) owns ranking and hit
testing. The two APKs share search normalization. The Preview keyboard
leaves 48 pixels for the navigation handle.

The Chinese run (`check.5jZGyf`) covered touch search, a missing result,
correction, Return, the app grid and reset. The Japanese run
(`check.wUmOvr`) added Ctrl+F, a Pinyin alias and Calendar, recording
55 screens across 79 touches and eight keyboard events. Both returned
to the notebook. The Korean draft (`check.VOVH0O`), paired sharing
(`check.BmekR0`) and Korean SDK phone (`run.t2qqQe`, 58 screens)
also completed. The temporary devices were released.

## Android boot policy in Rust — December 15, 2026

[Rust boot tooling](tools/bndroid/README.md#androidbox-launch-policy)
now compiles APK identities and launch manifests, selects public Android
libraries and decodes Android 16 factory defaults. The results matched
all 108 input tables, 2,722 defaults and 45 samples from the original
builder. Nine profile configurations and all eight recorded APK boot
identities and launch manifests matched the previous output.

The new builder passed all eight workflows in `suite.cc1kjai7`, plus
Korean gesture and draft restoration (`check.DdwVxM`), paired apps
(`check.h8oBJE`), notifications (`check.AtzBHj`) and 16 Activity
navigation steps (`check.is7YbZ`). The host workspace passed 84 tests
and the regression scripts passed 323 tests.

## Editing Home and finding tools — December 15, 2026

The SDK launcher now has [editable Home pages](docs/milestones/androidbox/ANDROID_SDK.md#desktop).
Android handles drawing, accessibility and pointer delivery. A pure
[Rust module](crates/bndr-handset/src/desktop.rs) calculates positions
and preview order. Moving a shortcut at an edge works across pages.
The app list stays unchanged during a drag. The Chinese and Japanese
runs verified that a valid drop persists on reentry and a drop on the
dock cancels. Both ran 11 steps in the split bill app after editing.
There were 58 captures in each language and a further 27 for the Korean
stock-keyboard desktop. The launcher can find six built-in tools using
labels from all four languages.

## Clock shutdown and verification — December 15, 2026

A Google Clock worker called `createNotificationChannels` after the last
Activity had been destroyed. The [manager](user/android-runtime/manager/src/dispatch.rs)
now permits the same attached process to initialize and read its own
session channels during that interval. The caller, sequence and channel
checks stay in force. The [Rust Clock check](tools/bndroid/src/stopwatch.rs)
also compares glyph shapes across two visible phases of the blinking
paused time. It verifies the actual elapsed milliseconds in the captured
pause and reset callbacks, together with frame and touch ordering.
The Clock rerun (`check.FPEbnT`) and all eight custom kernel workflows
(`suite.yww5v1xz`, 86 images) passed. The tests retain the original
input and signature checks. No APK was patched.

## Android task navigation — December 15, 2026

The [Rust task rules](crates/bndr-sm/src/android_navigation.rs) now
handle explicit reorder-to-front, clear-top, single-top and no-animation
combinations in the same process. The installer measures the flag word
on the installed Framework and sends one template per eligible Activity.
The manager waits for the outgoing window to stop before promoting a
stopped instance. Moving the root also changes the destination of the
last Back gesture. Pending results and window identities are checked.

The [same signed test app](fixtures/art-runtime/navigation) ran both
flows on temporary disks. Reorder and mixed flags passed 16 steps on
the custom kernel (`check.zuJdt3`) and Android SDK (`run.oZl6Na`).
Clear and relaunch passed 13 steps on each (`check.pKpIOp` and
`run.tvWsfl`). The custom kernel checks also compared Android callbacks
and task transitions. The SDK checks verified 35 screenshots including
all 29 transitions. Rust tests passed in the host tools (76), Android
userspace (14), service manager (140) and kernel (509). The host
regression scripts passed 323 tests.

## AndroidBox builds in Rust — December 15, 2026

The [runtime planner](tools/bndroid/src/runtime.rs) and [app builders](tools/bndroid/src/apps)
now produce the Android ABI services, bootstrap DEX, signed examples and
the Counter ABI split. The system uses the original SDK tools for resource
compilation, DEX, alignment and signatures. The [8-app run](docs/milestones/androidbox/APK_MATRIX.md)
`suite.81f6vztn` passed with 86 screenshots. The preceding
`suite.96vh_5um` reached the same eight outcomes before the build migration.

Separate runs verified the three Counter splits (`check.nPowMN`),
three TLS 1.3 connections to the local board (`check.6MTl5u`),
permission behavior for targets 32 and 36 (`check.Hazlpp` and
`check.Q4xO4G`), paired clipboard and file sharing (`check.j75OEV`),
picker cancellation and multiple selections (`check.3jyd8O`),
and 13 navigation steps (`check.yVTNdQ`). The host tools passed 75
tests, the Android userspace libraries passed 14 and the scripts passed
323 checks. Clippy passed for the host and Android targets.

## Rust SDK sessions and attachment sharing — December 15, 2026

The [Android SDK coordinator](tools/bndroid/src/phone/mod.rs) now owns the
session in process. The same application catalog and transfer budget
cover launch and later terminal actions. Capture uses a Rust accessibility
reader, pixel checks, and ordered local HTML and JSON reports. SDK
operation no longer goes through the AndroidBox Python scenario adapter.

* `run.ko9NKH` recorded 51 images including four keyboard layouts,
  the notification action, Home search, side and bottom gestures,
  wallpaper and language changes, shortcuts and all 11 Split steps.
* `run.Zm8Zyx` sent two text files and one photo in a single request.
  Notes displayed the picture and returned both text sections in order.
* `run.8Hvf1a` checked Just Player in Japanese including the initial
  tutorial, static paused progress, resumed progress and changing frames.
  `run.BO9edq` checked MuPDF turning to the second page and back.
* `run.rpIt7F` switched both virtual lenses and read back the new
  960 × 1280 JPEG from MediaStore. `run.Dm2Y5j` opened the XAPK and
  verified both expansion hashes and the two picture changes.
* `run.MCt7dk` ran the four OpenCalc steps. TextPad opened the document
  in `run.8Scg7R` and Notes read a single shared attachment in
  `run.c8gBRg`. The nine SDK runs produced 89 screenshots. Every file
  matched its recorded SHA-256 and gallery entry.

On the **custom kernel**, `check.vKYDuP` recorded 46 notification and
desktop images, `check.zSGopS` tested Korean gestures and
`check.iC9QdL` completed the two-task sharing workflow. `check.iRvRPL`
read both expansions. `check.yXRNuk` opened a 58,791,713-byte APKS and
verified the draft after restoring the split app.

The host ran 71 Rust tests and 323 Python checks after the SDK migration.
The Rust service, kernel, interface, handset and Android runtime suites
passed 136, 509, 300, 7 and 13 tests respectively. Clippy passed for the
host tools, handset and all Android runtime targets.

## Rust command launcher — December 15, 2026

Both desktop shortcuts use the [Rust launcher](tools/bndroid/src/bin/launch/main.rs).
Its option groups, mode checks and Finder path parsing share the same
[menu](tools/bndroid/src/bin/launch/menu.rs) in four languages.
The [application suite](docs/milestones/androidbox/APK_MATRIX.md)
completed eight workflows and 86 screenshots in `suite.cvibg23y`.
The host ran 40 Rust tests and 370 script checks. Tests for retired
Python parsers moved beside the replacement Rust implementation.

## Rust package tools and shared launcher controls — December 15, 2026

The [host workspace](tools/bndroid/README.md) now owns package staging,
APKS selection, the three system-facing APK builds and disposable device
lifetime. Both launchers use the same [platform-independent Rust rules](crates/bndr-handset/src).
On the custom kernel `check.5RXF1f` completed 61 touches across notifications,
a running stopwatch and countdown, language changes, wallpaper, brightness,
world clocks, conversion and live icon customization. `check.ZH40ao`
checked Korean gestures and `check.i1NvMX` checked the two-app session.
The separate Android 16 SDK run `run.k4em95j7` recorded 51 images including
the four input modes, desktop tools, restored task, app shortcuts and
a split APK workflow. TextPad opened a read-only document in `run.nkv775bk`.

## Rust Android userspace — December 15, 2026

The [Android userspace workspace](user/android-runtime/README.md)
replaces the C application and runtime services, C display controller
and Java package preparer. Rust owns Binder handles, app lifecycle,
package verification policy, capabilities and the staging protocol.
The SDK supplies the original Android libraries. The generated entry DEX
was 1,072 bytes. All 360 AIDL codes and all four input digests matched
the previous extractor. The [eight-app run](docs/milestones/androidbox/APK_MATRIX.md)
produced 86 captures. The independent navigation check (`check.V5C3tG`)
covered repeated root and child recreation as well as instance reuse.
The two extra checks distinguish a missing window from an in-place
replacement and a stopped ancestor from final root teardown.

## Desktop and editor follow-up — December 14, 2026

The Rust desktop boots with a compact Prism background and interpolates
the icon atlas in premultiplied color. The 30-frame tour (`demo.Al1lT1`)
covered unlocking, app launch, settings, task restoration and four languages.
AndroidBox verified live stopwatch return (`check.uuNn39`), the Korean
gesture flow (`check.WnBN7o`), Notes in four scripts (`check.zKuETZ`)
and Contacts search and dismissal (`check.jItfFx`). The SDK device opened
the updated editor in Japanese landscape and Korean portrait. Color checks
retain support for old recordings and reject missing candidates or selection.

## Desktop, gesture handling and app groups — December 14, 2026

The [temporary Android 16 launcher](docs/milestones/androidbox/ANDROID_SDK.md#desktop)
recorded 47 images in `run.n193jrtz`. The run opened Control Center from its
handle, dimmed Home, changed icon modes, searched the app library and
resumed Notes and Split. AndroidBox `check.XzP8a7` returned to the same
editor through Home and the calculator. `check.DkfTmi` switched tasks ten
times and `check.9jd4NN` checked notifications and the three-wallpaper
chooser. The paired shell preserves all 3,768 appearance combinations
in its existing 12-bit message. A long frame during the first upward
gesture no longer counts as holding the pointer still. The test run
passed 385 Python, 134 service and 509 paired-kernel cases.

## App shortcuts and repeated file transfer — December 14, 2026

In `run.sarks8et` both [launcher shortcuts](docs/milestones/androidbox/ANDROID_SDK.md#desktop)
opened the intended screen. The editor still held an unsaved change
after returning from history and the picker. In a separate interactive
boot, TextPad opened a read-only document, MuPDF opened a PDF, and
Notes received four-script text and two files named `Trip notes.txt`
from separate folders. A confirmed export matched all 110 bytes.
A missing file and three unsupported requests did not prevent a return
to the PDF. The AndroidBox Notes, picker, notifications and paired apps
captures passed as well as 383 Python, 134 service and 509 kernel tests.

## XAPK expansion files — December 14, 2026

A [two-page Postcards XAPK](docs/milestones/androidbox/APK_MATRIX.md#main-and-patch-expansions)
read both its main and patch files in the custom kernel and the SDK
device. The AndroidBox run `check.g0K2WM` exposed a read-only OBB
directory through Android's storage service and checked the displayed
pixels after both taps. The separate English SDK run `run.8njf88z4`
verified both copies before launching the app. The existing photo album
(`check.VeT7DP`) and paired apps (`check.Z9fcyr`) also passed.
The 378 Python, 134 service and 509 paired-kernel tests passed, as did
504 tests under the separate expanded display feature selection.
The eight-workflow regression (`suite.6a2irqmc`) contains 86 captures.
On the Contacts run (`check.ehwvr7`), the editor lost focus and the keyboard
closed before the app posted its hide request. The reviewer now verifies
the matching `ALREADY_HIDDEN` callback in this case, along with the inset
change and the frame showing the keyboard had already disappeared.
All eight original records passed review.

## Camera and media playback on the SDK device — December 14, 2026

The [camera check](docs/milestones/androidbox/ANDROID_SDK.md#camera)
on a Japanese device (`run.lk1617lq`) switched between two virtual lenses,
took a 960 × 1280 JPEG, matched its 135,706 bytes to MediaStore and opened
the filmstrip. The SDK launcher also streamed an 18,347,531-byte H.264/AAC
clip to the original F-Droid Just Player APK in an interactive session.
Pause, seek, Home and reopening the player worked. The [video demo](docs/milestones/androidbox/ANDROID_SDK.md#video)
captured a separate locally synthesized clip on a Chinese device
(`run.t188uz43`). Two stable pauses were 3,163 and 6,645 ms into the clip.
Two playing frames showed different pixels within the movie.
The 373 Python checks, 134 service tests and 506 kernel tests passed.
These camera and playback checks cover the emulator's software devices.
Host audio output and physical camera input were outside the checks.

## Native PDF viewing, larger installs and landscape — December 14, 2026

The [custom kernel regression](docs/milestones/androidbox/APK_MATRIX.md)
completed eight workflows and 86 captures in `suite.l3qz3aa6`.
[MuPDF mini](docs/milestones/androidbox/APK_PREVIEW.md#native-pdf-reader)
rendered both pages and returned to the first in `check.udpw26`.
The large archive profile (`check.B1p6ye`) restored the saved bill in
a four-part installation exceeding the previous 48 MiB limit.

The [SDK device](docs/milestones/androidbox/ANDROID_SDK.md) now supports
adding trusted apps while running, horizontal and vertical orientation,
four-language search, and navigation between pages of shortcuts.
The Chinese phone tour captured 39 screens (`run.0wz_spfv`). It verified
gesture navigation, keyboard input, draft restoration, notifications and
the complete bill flow. The Japanese tour captured 37 screens. The
landscape editor and OpenCalc passed on an English device and the PDF
reader passed on a Korean device. A visible session kept the same
113-byte draft after rotation, installing two apps, switching between
them and exporting a confirmed copy.

## Send files to Android and save a copy — December 14, 2026

The [SDK launcher](docs/milestones/androidbox/ANDROID_SDK.md#open-and-share)
opens multiple local APKs in one session. A private provider sends a
read-only file to the selected app. The device also accepts text, link
and search intents. A separate opt-in Android share target exports one
copy after an on-screen confirmation. The launch window remains available
after the export.

The Japanese device read the exact Chinese note (`run.7smm_vth`).
The Korean device read a mixed-language share (`run.5682ykjm`). TextPad
showed the read-only warning and the multilingual contents (`run.17gjs640`).
The Gallery capture stopped at the expected permission dialog and recorded
the final frame (`run.21sdv4gm`). In a visible device with two sample photos
and a manual media permission choice, Gallery opened the supplied file.
The share target returned the same 217,450 WebP bytes with mode 0600.
A separate text export returned the same 109 bytes. Cancellation and
a second share left the file count unchanged. The host passed 348 Python,
134 service manager and 506 kernel library tests.

## Opening the phone and editing a document — December 14, 2026

[Menu 31](docs/milestones/androidbox/ANDROID_SDK.md#one-click-demo)
launches Home, Notes, Split, the four-language keyboard and local
release APKs when present. Run `run.y_zs1t8k` verified 36 screens,
including the eleven-step bill workflow. A windowed run confirmed
photo selection, preview cancellation, wallpaper application, pinning,
paging and recovery after restarting Home. The larger SDK set path
installed a 58,792,156-byte, four-APK archive in `run.vxmhko13` and
completed all eleven bill steps. The kernel profile declined the same
input because it exceeds its size budget.

The custom software display now supplies the Android visible display
bounds needed to measure anchored popups. [TextPad](docs/milestones/androidbox/APK_MATRIX.md#files-and-notifications)
opened a private copy from its own menu, read the source, saved twice
and exported the final four bytes (`check.aBHJJv`). The original file
retained its digest. Creation and replacement (`check.Xt8viU`),
multi-select (`check.osSMdV`) and Gallery (`check.Bo3qUp`) passed again.
The host checks passed 339 Python, 134 service manager and 506 kernel
library tests.

## Temporary Android SDK device — December 14, 2026

The optional [Android 16 device](docs/milestones/androidbox/ANDROID_SDK.md)
uses an installed SDK image and Android's native HOME role. Menu **30**
accepts a trusted APK or launches Bndroid Home. The desktop includes
a searchable app library, two wallpapers, live calendar and clock icons
and four languages. The optional Bndroid keyboard uses the same offline
input logic as the software display. SystemUI and Quickstep provide the
notification shade and recent tasks. The custom kernel remains the default.

SDK run `run.qeaww_fa` installed the desktop, Notes and three external
apps. Its 20 screens cover on-screen composition, search, edge Back,
language and wallpaper changes, gesture navigation, revision history
and notification delivery. The emulator also ran the original OpenCalc
flow (`run.zi27xabk`, four steps) and the four-part bill APK
(`run.t4x_ecgr`, eleven steps, including restore). Separate Japanese
and Korean runs exercised the desktop and temporary file copies.
A windowed session opened both sample images in Gallery, shared one
with Notes, created and rewrote a text file in TextPad, read it in
Notes and switched among the four running apps. These observations
are counted separately from the custom kernel runs.

The [eight custom kernel applications](docs/milestones/androidbox/APK_MATRIX.md#reproduce-the-eight-workflows)
passed together in `suite.fdvh4cid` with 86 screenshots. The new
input code was exercised again with Notes (`check.Lxj50K`),
the Korean gesture flow (`check.4DZkYv`), file picker
(`check.osSMdV`), OpenCalc Home round trip (`check.4KmTib`) and
two independent installed APKs (`check.39aajn`). Host checks passed
326 Python tests, 134 service manager tests and 506 kernel library tests.

## Android task switching, files and alerts — December 14, 2026

The [phone shell](docs/milestones/androidbox/APK_PREVIEW.md#phone-gestures)
now publishes Android window insets, offers a calendar and stopwatch,
and lets the user choose a wallpaper or change shell language on screen.
Swipe a card in Recents or swipe along the handle to switch between
two resident apps. The display broker composites the other task on
scanout. Secure windows publish an icon without a preview.

The [photo album](docs/milestones/androidbox/APK_MATRIX.md#photo-album)
exposes explicitly selected images through MediaStore and read-only
guest paths. Fossify Gallery can replace its folder screen, display the
two photos, open the viewer and handle an edge swipe back to the list.

The [file and notification runs](docs/milestones/androidbox/APK_MATRIX.md#files-and-notifications)
cover ordered multi-select, cancellation and notification replacement
in Notes. The original TextPad editor created, reopened, replaced and
exported a document. The Korean phone run `check.YgBlIw` captured 19
screens. The [two-task run](docs/milestones/androidbox/APK_MATRIX.md#two-resident-tasks)
captured 26, retaining the draft across ten switches. The original
Gallery 52 sent a file to Notes in `check.RqEpie`. The receiver saw the
same image digest. All of these runs used temporary disks.

## Languages and Android editor focus — December 13, 2026

The desktop, launcher and Android guest support [English, Simplified
Chinese, Japanese and Korean](README.md#choose-a-language). Android
apps supply their own translations. The software keyboard has four
independently selectable input layouts. A single APK can use the
Android 16 focus and input lifecycle to request the keyboard, restart an
editor and hide the keyboard. Attached Views receive IME insets.

The [workflow results](docs/milestones/androidbox/APK_MATRIX.md#app-controlled-keyboard)
cover the original SDK Contacts search with three fictional records,
the Japanese two-Activity notebook and a separate Korean-language APK
run with 48 key presses. Host checks passed for 278 tests in scripts.
The scope remains one app process on the software display, with local
composition, limited word lists and no installed IME service.

## Phone interface and read-only documents — December 13, 2026

Menu option 21 starts the [offline mobile desktop](docs/DEMO.md).
The lock screen, dock, launcher, controls and recent-app card use
the new wallpaper and icon set. A foreground revision now publishes a
stable app frame when it supersedes a queued enter animation. A QEMU
tour on Apple Silicon captured 22 frames in `demo.k99nNh`, including
edge Back and reopening Settings. HVF uses the virtual timer. TCG has
a separate kernel cache. The independent QEMU desktop gate passed in
`check-overview.Sy0O2Y` with 23 full and 13 partial frame commits.

Option 22 runs a [Framework gesture check](docs/milestones/androidbox/APK_PREVIEW.md#phone-gestures)
in the notebook. In `check.w0NgyL`, the application manager
scheduled pause, stop and resume twice on the existing top token. The
first cycle restored the unsaved draft. The second verified the Control
Center shortcut and closed the Activity by swiping the card away.
The desktop and Android sessions remain separate. The Android card covers a single live task and is
discarded on return. This does not establish multi-app scheduling or
recovery after process death.

Options 19 and 20 hand a verified, read-only snapshot to an Android
Activity. The [image viewer result](docs/milestones/androidbox/APK_MATRIX.md#read-only-png-and-task-restoration)
uses the public NDK graphics libraries from the local SDK. Native code
can query CLOCK_MONOTONIC_RAW and read CNTFRQ_EL0 and CNTVCT_EL0 in
the ART profile. The timer probe completed in `check.CQshfo`.
The three-app suite passed in `suite.tfsfa7zv`. Notebook file import
and restoration passed in `check.QBHkJd`. Host checks passed for 265
Python tests, 264 mobile UI tests and 298 tests in the extended
AndroidBox UI configuration. The two Rust configurations overlap.

## Starting an APK with data — December 13, 2026

The [launcher](docs/milestones/androidbox/APK_PREVIEW.md#open-an-app-with-a-request)
accepts VIEW with a URI and optional MIME type, SEND with plain text
and SEARCH with a query. It lists candidates in a verified installation,
including feature APKs. Android checks the selected Activity's filter
before dispatch. Preview verifies the received Intent at the first
onCreate. The run receipt and history use the request kind and digest.

[Three workflows](docs/milestones/androidbox/APK_MATRIX.md#launching-with-data)
ran on Android 16 in HVF. Notebook v10 saved, cleared and restored
a Chinese draft. The SDK's original Google Contacts APK displayed
Ada Chen's details and opened a filtered search in separate sessions.
All three runs closed cleanly with zero unsupported system calls,
bad addresses and live native handles. Temporary disks were released.
The 254 host tests passed, including filter isolation, payload limits,
marker ordering, sparse frame reporting and SDK launcher options.

This covers initial requests to one installed app. Cross-package
dispatch, file grants and a system chooser remain open. The original
Contacts app still reports missing Play Store services. XR flags
are unavailable in all three runs.

## Android network discovery and socket selection — December 13, 2026

An APK with INTERNET, ACCESS_NETWORK_STATE and at least one TCP mapping
can now see a [virtual Android network](docs/milestones/androidbox/APK_BINDING.md#virtual-android-network).
Package handoff v24 carries the Framework-generated network objects and
a default callback template. The manager checks each request and
delivers one availability message to each default listener. The
installed Android 16 Network parcel includes a private DNS bypass
field. The manager requires the ordinary non-bypass form. The kernel
accepts explicit DNS and TCP selection for the same pinned endpoints
as the default connection.

The first guest rejected the shorter Network parcel assumption during
installation. After aligning the decoder with the factory DEX,
[message board v4](docs/milestones/androidbox/APK_MATRIX.md#default-network-callbacks-and-explicit-https-sockets)
completed in `check.OszEGK`. The app received two sets of callbacks
on the main Looper. It used a default HTTPS connection to send a
message and Network.openConnection to read it. Two explicitly bound
sockets carried the read request and the cross-host redirect. The
kernel recorded five permitted name lookups and two rejected ones.
Both host services and Android agreed on the message and byte counts.
All three connections negotiated TLS 1.3.

The unmapped Counter v29 capture in `check.5DTjNJ` retained the
offline state. Two default listeners registered and released without
availability events. Private IPv4 and IPv6 streams worked and the
13-screen navigation flow passed. Both successful Android 16 HVF guests
reported zero unsupported system calls, bad addresses and live native
handles. The temporary disks were released. XR flags remain unavailable.

The virtual link does not provide general Internet access or advertise
Internet validation. No public endpoint, UDP traffic, radio network,
active network acquisition or change of default network was tested.

Formatting, 513 kernel tests, strict Clippy and 244 Python tests passed.
The checks include the socket selection request, invalid network IDs,
permitted and rejected DNS, missing callbacks and mismatched socket IDs.

```sh
cargo fmt -p bndroid-kernel -- --check
cargo test -p bndroid-kernel --lib --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint
cargo clippy -p bndroid-kernel --lib --tests --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint -- -D warnings
python3 -m unittest discover -s scripts -p 'test_*.py'
./Bndroid.command --demo relay --capture
./Bndroid.command --demo counter --capture
./Bndroid.command --history
```

## Multiple Android services and byte counts — December 13, 2026

A trusted APK declaring INTERNET can use [up to 16 TCP mappings](docs/milestones/androidbox/APK_BINDING.md#multiple-services)
across eight simultaneous streams. A name uses one address across
different ports. Distinct names can use the same port. A separate
host process accepts a slot number for each connection and retains
the numeric destinations. The kernel checks the address and port
before opening a stream. The Android netstats service now returns
[mapped stream bytes](docs/milestones/androidbox/APK_BINDING.md#traffic-accounting)
for the attached app's UID and the single-app session.

In Android 16 on QEMU with HVF, [message board v3](docs/milestones/androidbox/APK_MATRIX.md#https-redirect-and-android-traffic-counts)
sent a message and followed an HTTPS redirect to a second local
service in `check.Dp2i0Q`. Three TLS 1.3 connections closed successfully.
The final app and device TrafficStats values matched the guest and
host totals of 2,576 bytes sent and 5,284 received. The capture
checked the server receipt and UTF-8 reply across three screenshots.

With no mapping, Counter in `check.VWCH9P` reported zero bytes, used
private IPv4 and IPv6 loopback, registered and released two default
network callbacks and completed its 13-screen flow. Both guests
exited with zero unsupported system calls, bad addresses and live
native handles. Both temporary disks were released. XR flags remain
unavailable. Neither run used a public endpoint. ConnectivityManager
still reports no active network. General routing and UDP remain open.

Formatting, 510 kernel tests, strict Clippy and 241 Python tests passed.
The host tests cover two simultaneous connections, cross-service
isolation, invalid slots and mismatched traffic records.

```sh
cargo fmt -p bndroid-kernel -- --check
cargo test -p bndroid-kernel --lib --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint
cargo clippy -p bndroid-kernel --lib --tests --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint -- -D warnings
python3 -m unittest discover -s scripts -p 'test_*.py'
./Bndroid.command --demo relay --capture
./Bndroid.command --demo counter --capture
./Bndroid.command --history
```

## Android host names and HTTPS — December 13, 2026

An APK declaring INTERNET can [resolve one configured service name](docs/milestones/androidbox/APK_BINDING.md#host-names-and-https)
through the standard Bionic getaddrinfo path. A kernel adapter answers
from the boot record and rejects other names locally. The host broker
retains a numeric destination for the session. Mapped guests expose
the local Android SDK's original Conscrypt CA directory. The extractor
binds the certificate index to the same APEX payload as the boot jar.

With Android 16 and HVF, [message board v2](docs/milestones/androidbox/APK_MATRIX.md#https-on-a-temporary-server)
completed a POST and a GET in `check.SSNlsk`. Each negotiated TLS 1.3
with a local server that required the correct SNI name. Android
reported TLS_AES_256_GCM_SHA384 and 143 system certificates. The
server used a separate temporary test CA packaged only in this APK.
The guest resolved the authorized name twice and rejected two other
lookups. Both sides recorded 1,759 bytes sent by Android and 3,004
bytes received. Three screens covered the initial state, a fresh
receipt and the retrieved message.

Without a mapping, unmodified OpenCalc 3.2.1 completed its five-screen
capture in `check.PapoVy`. The preview and committed result showed 42.
Both guests exited normally, reported zero unsupported system calls
and released their temporary disks. XR flags remain unavailable.
Only the local HTTPS path was exercised. Public DNS selection used
mocked resolver results in host tests. Public TLS services, multiple
destinations, Android network registration and UDP remain unverified.

The validation commands below passed 508 kernel tests, strict Clippy,
236 Python tests, both captures and replay of the two local records.

```sh
cargo test -p bndroid-kernel --lib --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint
cargo clippy -p bndroid-kernel --lib --tests --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint -- -D warnings
python3 -m unittest discover -s scripts -p 'test_*.py'
./Bndroid.command --demo relay --capture
./Bndroid.command --demo opencalc --capture
./Bndroid.command --history
```

## Android HTTP over an optional TCP mapping — December 13, 2026

A trusted APK with INTERNET can use [one selected TCP service](docs/milestones/androidbox/APK_BINDING.md#one-tcp-service).
The launcher and broker pin the destination. The kernel enforces the
guest endpoint and the manager's permission decision. The guest has no
general IP route, DNS, UDP or active Android network. The default build
omits the transport.

On Apple Silicon with HVF and Android 16, the
[message board](docs/milestones/androidbox/APK_PREVIEW.md#local-message-board)
sent a Chinese message to a temporary loopback HTTP service and opened
a second connection to read it back. The capture checked a server-issued
receipt, the message text and all three frames. The HttpURLConnection
client and host recorded two connections, 398 bytes sent by the app,
303 bytes received and two closes in both `check.u64YaM` and the final
`check.aazmGU` run. An earlier direct
Java Socket client exercised a timed connect, a blocking connect and
output half-close in `check.2c4dbA`.

With no mapping, JNI Counter v29 completed its 13-screen flow in
`check.XtIUXZ`, including both loopback address families, denial of
an external connection, singleTop reuse and result delivery. Both
workflows released their temporary disks. The reports still flag
unavailable XR configuration. General networking and TLS compatibility
remain unverified.

```sh
cargo test -p bndroid-kernel --lib --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint
cargo clippy -p bndroid-kernel --lib --tests --target aarch64-apple-darwin --features apk-tcp,apk-checkpoint -- -D warnings
python3 -m unittest discover -s scripts -p 'test_*.py'
./Bndroid.command --demo relay --capture
./Bndroid.command --demo counter --capture
```

The host checks passed 504 kernel tests, strict Clippy and 231 Python
tests. They include permission and target rejection, a refused connection,
cancellation before sending OPEN, flow control, half-close, counter
mismatches and separate history groups for different destinations.

## Android singleTop delivery — December 13, 2026

A resumed Activity can [receive another Intent in place](docs/milestones/androidbox/APK_PREVIEW.md#reusing-the-foreground-activity)
when its manifest declares singleTop or its explicit Intent requests
FLAG_ACTIVITY_SINGLE_TOP. The app manager verifies the current caller
and pauses the existing Activity. Android's NewIntentItem and
ResumeActivityItem target the same live token. The prior result
recipient, attached window and caller state survive both callbacks.

The [Rust lifecycle owner](crates/bndr-sm/src/application_lifecycle.rs)
checks the peer, launch sequence, task depth, token and ordered
acknowledgements. Its tests cover the root and all seven nested levels.
The [package handoff](user/android-runtime/manager/README.md#package-lifecycle)
now uses version 23 and allows parts to end between complete Activity
records. A request for a result from the same resumed instance, a
different task and arbitrary flag combinations remain unsupported.

JNI Counter v29 in `check.nUqyBT` made four child visits and two
in-place changes at depth two. Frames 29 and 33 showed the changed
and restored step choices. Request 71 returned 5, then preserved it
through cancellation. Request 43 returned 6 to the root. The 12 taps
produced 13 screenshots and 57 display frames. All 30 workers exited.
The earlier Counter v28 record still verifies. The host passed 131
service manager tests and 225 Python tests.

The [original Contacts regression](docs/milestones/androidbox/APK_MATRIX.md#foreground-activity-reuse)
in `check.eUXXTS` exercised the same manager with a three-part
installation, temporary vCards, search, detail and Back. The offline
gallery now checks the retained manager executable against each guest
manifest and labels reviews that combine different builds.

## Saved Android app files across fresh boots — December 13, 2026

The launcher now offers [named profiles](docs/milestones/androidbox/APK_PREVIEW.md#keep-files-between-launches)
from the command line or menu options 15 and 16. Each guest starts on
a disposable disk. With a profile, the kernel restores linked files
inside the app's five storage roots. The host replaces the previous
save after verifying the installation, supervised shutdown, file
contents and run evidence. Storage is limited to 8 MiB of data pages.
The local files are unencrypted and require the same APK set.

[Five additional captures](docs/milestones/androidbox/APK_MATRIX.md#saving-across-boots)
verified two SQLite revisions in Notebook, the original OpenCalc
history after a restart and the default temporary notebook workflow.
Interaction scripts can now enter letters, digits and spaces into a
focused editor through the virtual keyboard and check the visible
result. The two restart checks used separate test profiles. All five
disks were released. Host checks passed for 499 Rust tests with the
checkpoint feature enabled and 221 Python tests.

## Android role and spelling lookups — December 13, 2026

The [offline services](user/android-runtime/manager/README.md#roles-and-spelling)
now support user-zero role availability and ownership queries, SMS
package lookup and the empty spell checker catalog. The build extracts
the service methods from four verified jars. Display launches use
34 manager grants and 32 app grants. The per-profile limit is 40.

- Contact card v3 in `check.vqGLQ5` passed its 14 actions. Ten missing
  text service messages in the v2 baseline dropped to zero. The editor
  made five subtype requests.
- Google Contacts in `check.lnQwal` reached the detail page but logged
  three unsupported SMS role lookups. The [follow-up capture](docs/milestones/androidbox/APK_MATRIX.md#role-and-spelling-checks)
  `check.wh7sei` answered all three and verified the list after Back.
  The report now checks membership before opening the record and a
  successful default SMS package query after the tap.
- The two final guest runs took 116.3 and 222.6 seconds respectively.
  Both released their temporary disks, reaped all 102 workers in total
  and finished with zero unsupported syscalls, bad addresses, live
  anonymous pages or open files. The phone image lacks the XR flag
  package and Contacts still reports the missing Play Store.
- Host checks passed for 497 kernel tests, 214 script tests, Rust
  formatting and kernel library Clippy. History reviewed 182 APK runs
  in 83 groups.

## Target SDK permission splits — December 13, 2026

The package manager now retains Android's implicit permission bits and
supplies enabled platform splits in the original XML order. The
[permission check](docs/milestones/androidbox/APK_BINDING.md#target-sdk-permission-splits)
uses a separate pair of signed APKs with the same application code.

- Target 32 in `check.lh619v` read three implicit sensor permissions.
- Target 36 in `check.sVyIyb` read no implicit sensor permissions.
- Both apps observed four denials through both permission APIs, no grant
  bits and no implicit local network access. Each run reaped 17 workers,
  left its base disk unchanged and finished with no unsupported calls,
  bad addresses, open files or live anonymous mappings.

All 211 host script tests passed. The earlier eight capture sessions
predate this change.

## Factory Aconfig defaults in Android 16 — December 13, 2026

The APK runner reads 2,722 boolean defaults from the SDK image. Four
partitions and 23 APEX modules supply 108 files (184,646 bytes). Package
staging asks Android to read 45 named flags, using the opposite of the
expected value as each fallback. The 26 enabled and 19 disabled results
all matched. The guest maps the original data read-only.

The [eight new runs](docs/milestones/androidbox/APK_MATRIX.md) in
`suite.1h_7en0i` share one Framework and one Aconfig digest across
two kernel capacities. All eight passed on fresh temporary disks.
The logs show 413 frames, 77 touches and 2,784,653 Linux calls. All
249 workers exited, every base disk was unchanged and all 82 screenshot
hashes matched. No unsupported calls, bad addresses or storage mapping
errors were recorded. The phone image still lacks the `android.xr`
flag package. Play Store, role and text service gaps remain visible
in the affected reports.

The gallery loaded every image at widths of 430, 1050 and 1440 pixels.
History reviewed 177 receipts in 80 groups. Host checks passed for 496
kernel tests, 209 script tests, Rust formatting and kernel library Clippy.

## Copy-on-write for Android file mappings — December 13, 2026

Android applications can now request [private views of mutable
files](docs/milestones/androidbox/APK_PREVIEW.md#private-file-mappings).
The AArch64 fault handler copies a page on its first permitted write.
Read-only descriptors and sealed memfds support private edits. Device
receive buffers keep their original restrictions. Discard, truncation
and process exit release the affected pages.

- The [memfd run](docs/milestones/androidbox/ART_MEMFD_0.md#private-file-mappings)
  `check.KRQIcX` counted ten copies, four from system calls. The
  [Binder run](docs/milestones/androidbox/BINDER_FILES_2.md#private-views-across-binder)
  `check.uovBe7` counted four copies across two processes. The two probes
  deliberately submitted invalid buffers and handled expected signals.
  Both completed with zero live pages, tables and file descriptions.
- Counter v28 in `check.jFbVLV` exercised two unaligned Java views and
  one JNI private view. The kernel counted three private views, three
  copies and two shared views. All ten taps and four results passed.
- Original Google Contacts in `check.o6C2KS` completed search, detail
  and Back with 641 lock updates and seven shared mappings. It made no
  private mapping requests. Both new APK runs reported zero unsupported
  calls and zero bad addresses. Android still logged missing Aconfig
  storage on this image. System feature flag loading remains incomplete.

The [matrix](docs/milestones/androidbox/APK_MATRIX.md) in `suite.yfkzbm1o`
combines those two new captures with six earlier ones. All 82 screenshot
hashes matched, all 255 worker threads were reaped and every base disk
was unchanged. The review includes three kernel images across two archive
capacities. Host checks passed for 496 kernel tests with apk-runtime,
202 script tests, Rust formatting and kernel library Clippy.

## AppSearch, original Contacts details and notebook history — December 13, 2026

Opening a record in the SDK Google Contacts app originally crashed when
the detail fragment tried to create a session on a missing AppSearchManager.
The [local Android 16 service](user/android-runtime/manager/README.md#temporary-appsearch)
now handles schema, document, query and result callbacks for the foreground
app. Its in-memory data expires with the process. It cannot search other
apps, persist across boots or run advanced Icing queries.

- In `check.YnzXLN` the original [Contacts](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts)
  app opened Ada Chen after search and clear. The provider returned three
  rows for that contact. Her name, phone and email appeared together.
  Back restored the list in the original Activity. The package manager
  now handles queries for installed modules. Phone and mail actions,
  Google editing and sync have no verified workflow.
- In `check.qLbfsB` [Notebook v9](docs/milestones/androidbox/APK_PREVIEW.md#find-a-saved-version)
  indexed two SQLite revisions, searched for `bnd` and received one
  document per page. A lookup by ID returned the selected revision.
  The editor read it from SQLite and matched the first saved text on
  screen. The run used 40 keyboard events, 26 taps and 120 frames.
- In `check.n45OBi` Google Clock completed the stopwatch and timer keypad
  workflow. It opened three sessions and submitted batches without the
  connection failures observed in `check.6n3A0K`. The run did not check
  individual Clock documents or background alarms.

[Eight workflows](docs/milestones/androidbox/APK_MATRIX.md) in
`suite.r086fkv6` combined these three new captures with five earlier
runs. All 82 screenshot digests matched. The review counted 411 frames
and 77 gestures. All 253 worker threads were reaped. Base disks were
unchanged. The gallery loaded and switched images at 430, 1050 and
1440 pixels wide. Rust formatting and bndr-sm Clippy passed, along with
130 bndr-sm tests and 201 host script tests. These observations cover
one Framework build and selected foreground workflows.

## Local content addresses and contact details — December 13, 2026

A foreground Activity can pass a [local content address](docs/milestones/androidbox/APK_PREVIEW.md#local-content-addresses)
and scalar extras to an explicit same-process child. The Rust decoder
accepts path-only Android StringUri and HierarchicalUri representations
for VIEW, EDIT and an omitted action. The manager uses the current
provider catalog and grants. The guest run below exercised VIEW. Other
actions have parser coverage. Cross-application starts, URI grants,
MIME matching and implicit data resolution remain out of scope.

In `check.duPMUX`, option 12 ran Contact card v2. Its child read the
saved name, phone, email and favorite state from the provider. It copied
the number and address separately to the session clipboard and read each
one back. The editor screenshots before the visit and after the return
were identical. All 14 taps, four change notifications and the final
deletion passed. The original Google Contacts detail page has no such
verified workflow. In `check.jLZt6f`, Counter v27 completed four child
visits and four results using its original component and action routes.

All 129 bndr-sm tests and 198 host script tests passed, along with
workspace formatting and host bndr-sm Clippy. The [eight-app review](docs/milestones/androidbox/APK_MATRIX.md)
combines these two runs with six previous captures on the same Framework
and launch policy. All temporary images were released. The runs reaped
242 workers and delivered 364 frames and 72 touch sequences. Across
2,707,846 Linux calls the guest reports recorded zero unsupported calls
and zero bad addresses. All 162 gallery links resolved. All 76 images
loaded and switched at browser widths 430, 1050 and 1440. The history
index retained 162 APK receipts in 68 groups.

## Temporary vCards and Android contact search — December 13, 2026

Menu option 14 opens the [SDK Contacts demo](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts)
with three fictional names, numbers and email addresses. The separate
[`--vcard` option](docs/milestones/androidbox/APK_PREVIEW.md#import-selected-vcards)
accepts one selected file. Both paths use a temporary image, a verified
payload and a single SQLite transaction before provider publication.
The host address book is never opened.

In `check.Fq0BhJ` the original APK read the three contacts after all nine
data rows committed. Switching to 整理 and back restored a byte-identical
list. The virtual keyboard typed `ada` and Ada Chen was the only match.
Three Backspaces cleared the query, leaving the search page open. The
[checks](scripts/android_contacts.py) correlate the personal directory,
filtered row counts, six keyboard frames and visible result areas.
The app logged missing Play Store and role services and a frame metrics
listener warning at shutdown. All 66 worker threads exited.

In `check.DxI6Vr` the separate [card example](fixtures/art-runtime/address/CardActivity.java)
checked the aggregate ID returned by PhoneLookup, including an edit from
a spaced number to a different formatted number. The old number stopped
matching. Deletion removed the final match. All four changes delivered
notifications, and all 22 workers exited.

The [review](docs/milestones/androidbox/APK_MATRIX.md) combined those two
new sessions with six previous captures on the same Android 16 Framework
and launch policy. All eight released their temporary images. Together
they produced 354 frames and 68 touch sequences and reaped 241 workers.
The guests recorded zero unsupported calls and zero bad addresses across
2,702,355 Linux calls. All 196 host tests passed. The gallery had 154
valid links and all 72 image selectors worked at 430, 1050 and 1440 pixels.
This covers the recorded interactions on one build. A4–A6 remain open.

## SDK Contacts and a temporary address book — December 13, 2026

The [original SDK Contacts app](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts)
is available as menu option 13. Session `check.Ziz0K3` ran version
3239333 from the signed SDK APK. It showed the Chinese empty list,
switched to 整理 and returned to 通讯录. The two list captures were
byte-identical. The guest presented 57 frames, reaped all 60 workers
and released its temporary disk. The editor, import, ringtones and sync
in this app have no verified workflow. The default permission profile
still does not grant contacts access.

The [temporary provider](user/android-runtime/manager/README.md#temporary-contact-permissions)
uses the app's process and an in-memory Android SQLite database. Without an import,
each launch starts empty. The package parser checks READ_CONTACTS,
WRITE_CONTACTS and GET_ACCOUNTS independently against signed declarations
and the platform permission catalog. There is no host address book,
external account or cross-process data source. In `check.XdKixl` the
[contact card](docs/milestones/androidbox/APK_PREVIEW.md#temporary-address-book)
checked a failed batch rollback, added and renamed a contact, changed its
star, searched, cancelled a deletion and finally removed the contact.
Ten taps produced four committed notifications. Filtered counts matched
the list and no orphaned data remained. The session also checked a
category-only sticky query and rejection of mismatched URI and MIME
constraints, plus enabling and disabling absent shortcuts.

The first SDK attempts exposed several independent runtime limits.
[Bounded Binder transfers](docs/milestones/androidbox/APK_BINDING.md#large-package-handoff)
now carry large installation records without widening the Binder window.
Contacts sent 1,119,372 bytes in three parts and Clock sent 705,352 in two.
Dynamic receivers parse bounded data constraints. Screen sessions now
set the AndroidRuntime boot property as well as the process arguments,
and Runtime.maxMemory() reported 41,943,040 bytes in every passing run.
A [1 MiB initial stack](docs/milestones/androidbox/APK_BINDING.md#display-memory-and-stacks)
with guard pages allowed the original interpreted layout to complete.
The provider implements filtered count queries.

The [eight-app review](docs/milestones/androidbox/APK_MATRIX.md) combined
the Contacts navigation run and seven fresh sequential HVF sessions.
The captures share the same Android 16 Framework and launch policy.
Contacts used the 352 MiB archive kernel and the others used 320 MiB.
Across these sessions 235 workers were reaped, 364 frames presented
and 67 touch sequences completed. All eight runs reported zero unsupported
calls and zero bad addresses across 2,692,008 Linux calls. Missing optional
services included role, AppSearch and text services. All temporary images
were released. The offline gallery verified 69 PNGs and 148 links.
Browser checks exercised all 69 selectors at widths 430, 1050 and 1440.
The history view grouped 156 local receipts into 65 groups.

All 188 host script tests passed. Both kernel library profiles passed
495 tests each, and bndr-sm passed 127. Workspace formatting, host Clippy
and ARM64 release Clippy passed, including the large traced profile.
This covers the listed workflows on one SDK image. A4 through A6 remain open.

## Package-directed Activity starts — December 13, 2026

The [version 21 handoff](user/android-runtime/manager/README.md#same-package-navigation)
links unique DEFAULT action matches to the existing same-package task
catalog. The platform parser supplies separate query, start and resolved
delivery templates. The manager validates the Android caller, component
state, complete request and scalar extras before sending an explicit
Intent to the child. Only a package-directed action with no data, MIME
type, supplied category or launch flags is eligible.

[Counter v27](docs/milestones/androidbox/APK_PREVIEW.md#package-directed-activities)
ran in check.r5wyHr for 124.6 guest seconds. The first attempt in
check.rOa7Dj checked ResolveInfo.isDefault, which this platform omits
from its Parcel. The corrected fixture checks CATEGORY_DEFAULT on both
returned filters. Eight invalid queries produced no match. Disabling
the details page removed it from ordinary resolution. Restoring it
enabled navigation. Ten invalid starts left the parent interactive.
The real picker returned 5 on an action start, then cancelled on a
class start. The parent retained 5 and returned the new count of 6.
The session recorded 47 frames, saved 11 screenshots, released its disk
and reaped all 29 workers. All 177 host script tests passed.

The [offline review](docs/milestones/androidbox/APK_MATRIX.md) reused
the other five sessions. It verified 55 PNG digests and all 118 local
links. The six records had matching kernel and Android Framework hashes.

## Android editor touch input — December 13, 2026

The [touch keyboard](docs/milestones/androidbox/APK_PREVIEW.md#touch-keyboard)
shares the focused Android InputConnection with the physical keyboard.
A tap or F3 opens the keys opposite the insertion point. The user can
switch between letters, symbols and Pinyin, choose candidates, delete
text and invoke editor actions. The keyboard skips password fields
and does not implement a system IME or adjust window insets.

Notebook v8 (check.DRlRey) ran with HVF for 86.3 guest seconds. The test
sent 37 hardware key presses and 23 tablet gestures. After checking two
SQLite revisions, it used the tablet alone to enter a space, uppercase B,
correct a digit and commit 你好. The editor confirmed the final content.
The run recorded 104 frames, saved 17 screenshots, reaped 21 workers
and released its temporary disk. All 176 host script tests passed.

The first capture lacked coordinate evidence because the shared kernel
launches both interactive and recording clients with `--screen`. The
per-session broker now compiles pointer logging only into the capture
client. Inspection of both builds confirmed that the interactive binary
omitted the coordinate format string. Application logs and screenshots
may still contain sensitive text.

Offline review combined the new Notebook and bill splitter runs with
four earlier captures from the [six-app matrix](docs/milestones/androidbox/APK_MATRIX.md).
Across those six records, 156 workers exited, 55 gestures reached the
display and all 55 PNG hashes matched. The gallery had 118 working links
and supported switching all screenshots at 430, 1050 and 1440 px widths.
The kernel and Android Framework digests matched across all records.

## Indexed APKS device selection — December 13, 2026

The launcher now [selects split APKs](docs/milestones/androidbox/APK_BINDING.md#indexed-apks)
from an indexed archive for the guest's SDK, ABI, density and language.
Both inspection and assembly use the requested locale and repeat signed
manifest verification. The index alone cannot establish package identity.
A missing required split type fails even with a correctly signed base APK.

A local bundletool 1.18.1 build of Notebook v7 added English, Chinese and
French resource alternatives and density splits for this check. Two SDK
variants shared configuration APKs. Of twelve APKs, both Bndroid and
bundletool selected the same three by filename and SHA-256 for each locale.
Both selected base-master_2 and xhdpi. The language differed. The English
installation digest started with d12158419c27 and the Chinese digest
with c475d6baec7c. Omitting the required density split was rejected.

Run `check.xivix0` launched the English selection from the original APKS
through `--apk`, `--locale en-US` and a digest-bound flow. A tap on Clear
changed the status to Cleared. Android displayed 17 frames, reaped all
20 workers and completed 288,739 Linux calls in 48.3 guest seconds.
The Chinese variant was checked on the host only. The temporary example
is separate from the six-app gallery. All 174 host script tests passed.
No additional runtime dependency, APK, SDK file or signing material
was added to the repository.

## Services, providers and receivers in Android features — December 13, 2026

The [version 2 bill splitter](docs/milestones/androidbox/APK_BINDING.md#reproduce-the-isolated-loader-example)
used a private provider and manifest receiver in the amount module
and an explicit service in the bill module. Android's installed component
metadata supplied the split-specific class loaders. Run `check.8lcrdW`
recorded provider publication before binding completed, one service
start, one receiver dispatch, one observer notification and clean
teardown. Saving ¥100.02 for three people, clearing the input, changing
the group to two and restoring the draft recovered both values.
All eleven tablet actions passed. The 64.2-second guest presented
25 frames and reaped all 20 workers.

All 166 host tests passed. Offline review of the earlier six captures
produced the same version 1 JSON. The [updated matrix](docs/milestones/androidbox/APK_MATRIX.md)
replaces only the bill session. Gallery `suite.sp8utx75` contains 51 verified
screens and 110 working links. The gallery passed switching and layout
checks at 430, 1050 and 1440 pixels. The five unchanged APKs were
reviewed from the original captures. All six use the same kernel and
Framework. The local history contains 136 sessions in 57 groups.

## Six APK workflows on one kernel — December 13, 2026

The [versioned compatibility matrix](docs/milestones/androidbox/APK_MATRIX.md)
records the signed APKs, targets, build digests, actions and limitations.
A fresh run of `./Bndroid.command --suite --with-clock --with-opencalc --with-bill`
used six independent temporary disks with the same ARM64 kernel, launch
policy and Android 16 Framework. Paint, Notebook, Counter, Google Clock,
OpenCalc and the bill splitter completed 34 tablet gestures across 225
presented frames. The guests reaped all 156 workers and reported 1,896,185
Linux calls with zero unsupported calls, bad addresses or remaining file
descriptions. All six sessions released their temporary disk images.
Guest times include the scripted actions and cleanup.

The [archive reader](tools/bndroid/src/packages/container.rs) accepts one preselected
set of signed APKs in unencrypted APKS, XAPK or APKM containers. The host
checked all three formats against the original bill folder and obtained
the same install digest, entry point and three DEX files. The guest
installed the APKS and exercised both rounding cases through seven taps.
Variant selection, OBB installation and on-demand features remain open.

All 164 host script tests passed. The local gallery suite.7eyedrkj
verified 47 PNG digests and 102 links. All 47 steps loaded and switched
at widths of 430, 1050 and 1440 pixels. Offline review produced identical
HTML, JSON and Markdown. The history contains 135 sessions in 56 groups,
including earlier Contacts and Calendar blockers. The guest still lacks
Google Play services, external network connectivity and persistent data.

## Android process-private streams — December 13, 2026

Counter v26 (check.qIy3tg) and Notebook v7 (check.FAOeEN) used the
same ARM64 kernel and different INTERNET permissions on independent
temporary disks. The [loopback check](fixtures/art-runtime/app/LoopbackCheck.java)
used java.net sockets on worker threads. Two clients and two accepted
streams exchanged 41 and 42 over IPv4 and IPv6 and observed half-close.
A non-loopback connect returned ENETUNREACH. Counter recorded seven
stream endpoints, two connects, two accepts and 45 poll object closures.
Notebook received EACCES without INTERNET, created zero stream
endpoints, then completed Pinyin and two SQLite revisions. The two
guests reaped all 50 workers and executed 635,748 Linux calls, with
no unsupported calls or bad addresses. This adds [local IPC](docs/milestones/androidbox/APK_BINDING.md#process-private-loopback)
within one app. The guest still has no external network adapter.

Host verification passed 495 tests on each kernel archive profile,
127 service tests, 161 script tests and Clippy checks on the host and
both ARM64 trace configurations. Offline review suite.7o1_oe46 combined
the two new runs with the prior Paint, Clock, OpenCalc and bill splitter
captures. It verified 47 screenshots and 102 links across six sessions
targeting APIs 33–36. The six runs used different kernel revisions.
The separate history lists 129 sessions in 56 groups.

## Install-time feature APKs — December 13, 2026

The [bill splitter](docs/milestones/androidbox/APK_BINDING.md#install-time-feature-modules)
ran its Activity from a code split targeting API 34. The base declared
isolated loading and had no launcher. Android PackageParser verified
four APKs, including two features with a parent dependency and a
feature-specific asset configuration. The base loader could not
resolve the feature classes. The screen verified its class loader,
the parent calculation loader, the base loader and the Chinese title.
The run check.9TdwuO completed seven tablet presses, eight captures and 16
frames. ¥100 divided three ways produced ¥33.34, ¥33.33 and ¥33.33.
¥100.02 then divided evenly. The signed configuration-only Counter v25
(check.ycaLft) rechecked English and xhdpi resources and arm64 JNI on
the same kernel. The two HVF guests executed 589,049 Linux calls
without unsupported calls or bad addresses. They reaped all 47
workers and released their temporary disks.

A module import initially failed in the runner's separate capacity
check before QEMU. The repaired import has a repository-root regression
test. All 159 host tests in the scripts suite passed, including missing
and cyclic dependencies, signature mismatch, DEX rejection, altered
receipts and amount limits. Offline review suite.iq52rrj0 combined
check.9TdwuO with the five prior captures listed below. It verified
47 images and 102 links. All steps worked at 430, 1050 and 1440 px.
History review covered 127 local sessions in 54 groups and 565 links.
The evidence covers install-time features on the frozen Android 16
image, with no on-demand delivery or automatic bundle selection.

## Reusable APK kernel — December 13, 2026

Two fresh HVF sessions ran different packages with the [same compiled
policy](docs/milestones/androidbox/APK_BINDING.md) and kernel SHA-256
`a0171a90659581c0b5b374ef055602d13d723ada70e623bcad4ea566bffb64dd`.
Their boot identity records differed. OpenCalc (check.FBcnuP) showed
42 after four tablet presses. Counter v25 (check.dg9tdz) exercised JNI,
ten touches and nested results. The kernel release build took 21.53 s
for OpenCalc and Cargo reported 0.01 s without recompiling the kernel
for Counter. Those numbers exclude assembly and guest execution.
The full scripted guest sessions lasted 53.96 s and 108.70 s respectively.
All 53 workers were reaped, with no unsupported Linux calls, bad addresses
or live file descriptions. Both temporary disks were released.

Host checks passed 152 Python tests, 127 service tests and 488 kernel
tests on each of the standard and large archive profiles. Clippy checked
the host and arm64 builds, including traced and untraced APK profiles.
Offline review suite.dhrjrzr6 combined these two runs with the previous
Paint, Notebook and Clock captures below. All 39 images and 85 links
verified. History covered 125 local sessions and 554 links.

## Original OpenCalc and five-application capture — December 13, 2026

The [launcher](Bndroid.command) ran `--suite --with-clock --with-opencalc`
on Apple Silicon with HVF. The [OpenCalc script](fixtures/art-runtime/opencalc.json)
sent four presses through the tablet, checking 6 in the input, 42 in the
live preview and 42 in the input after equals. OpenCalc 3.2.1 is an
unchanged, locally supplied [upstream release](https://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1).
The repository contains no OpenCalc binary. The earlier check.3537P5
completed this calculation but logged an unsupported provider query.
The final run handled that query and both Activity display preferences.

| Local run | Application | Target API | Frames | Worker threads reaped | Captures |
| --- | --- | ---: | ---: | ---: | ---: |
| check.84M5nr | SDK Paint | 36 | 14 | 21 | 2 |
| check.a6uAUz | Notebook v6 | 35 | 69 | 21 | 13 |
| check.XN7diD | JNI Counter v25 | 36 | 50 | 27 | 11 |
| check.73ktQc | SDK Google Clock 7.5 | 33 | 53 | 36 | 8 |
| check.B0vYzo | OpenCalc 3.2.1 | 35 | 35 | 26 | 5 |

The five independent sessions executed 1,612,498 Linux calls with zero
unsupported calls or bad addresses. They reaped all 131 workers, verified
unchanged storage and released the temporary disks and rootfs archives.
Counter checked four explicit component lookups, wrong-kind and unknown
queries, entry handoff, nested results and native code. Clock still
reported missing Play Store and AppSearch. Its foreground stopwatch ran,
paused, reset and returned to the clock through the timer tab. No
background alarm, lock screen, GPU ripple or network claim follows.

Host checks passed 127 service tests, service Clippy and 149 script tests.
The local report suite.cizhv_es verified 39 screen hashes and 85 links.
Chrome loaded all 39 images and switched all steps at window widths 430,
1050 and 1440. The separate history report checked 123 sessions across
52 groups and 536 links. [Reproduction and limits](docs/milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts).

## Android launch handoff and process teardown — December 13, 2026

[Counter v24](fixtures/art-runtime/app/MainActivity.java) check.OeAmQw
forwarded a MAIN Intent during onCreate and finished the launcher. The
Framework destroyed the launcher and started CounterActivity with a
new token. The replacement verified its task root and original component,
then received results through four nested visits. The run presented
48 frames, accepted ten taps and ten key events, executed 330,614 Linux
calls and reaped all 27 workers.

Original Google Contacts check.5qCirJ reached its own permission Activity
through the same handoff. The Framework reported no requestable permissions.
The app finished before drawing a frame. Its final package lookup happened
after Activity destruction and succeeded while the original process was
still alive. An earlier check.3G3lG7 had thrown a SecurityException here.
All 39 workers were reaped. This is an unsuccessful launch with no
screenshot or Contacts functionality. Both runs recorded zero unsupported
calls, zero bad addresses and an unchanged temporary disk.
Host checks included 127 service tests, 139 script tests and service Clippy.
Rechecking existing Paint, Notebook, Counter and Clock evidence verified
34 images in the combined local report.

## Shared counters and native descriptor waits — December 13, 2026

[Counter v23](fixtures/art-runtime/app/native/lib.rs) check.8F8VRw
prefaulted two shared aliases of a four-byte file, closed the descriptor,
incremented through both mappings, and reopened the file through Java.
The private volume counted two mappings. The same run selected and reset
declared widget metadata, rejected foreign and unknown keys, and checked
daytime configuration. It presented 49 frames, handled ten touches and
ten keys, executed 329,234 Linux calls and reaped all 27 workers.

Both [native peers](fixtures/art-runtime/native-probes/src/bin/launch-probe/main.rs) in check.wRkNrS passed
select, pselect6, ppoll and temporary signal mask checks. All six signals
returned, all four workers were reaped and 18 poll descriptions closed.
An earlier run had concatenated a native policy diagnostic and a proof
record on the serial console. The probe now emits both line boundaries
and the record with one write. Both guest profiles reported zero
unsupported calls, zero bad addresses and an unchanged base disk.
Both kernel configurations passed 484 tests each. Service and script
tests passed 124 and 136 checks. Host and ARM64 Clippy passed.

Contacts check.XxrFJP loaded the original shared counter, completed four
shared file mappings and selected two widget metadata defaults. The
launcher then requested its permission page before the first resume,
which the task manager rejected. All 36 workers were reclaimed.

## NDK asset access and file observation — December 13, 2026

Counter v22 check.YWzO9H read a packaged asset through the public
libandroid.so, checked EOF and rejected a missing name. Android
[FileObserver](docs/milestones/androidbox/APK_PREVIEW.md#watching-application-files)
received six ordered events on the observer thread. The guest drained
seven records including watch removal, closed all 26 poll objects and
reaped 27 workers. It presented 48 frames, received ten touches and ten
keys, and completed 329,245 Linux calls with no unsupported syscall or
bad address. The four-demo review verified 34 screenshots and 74 links.

Contacts check.uZ962W loaded its unmodified DataStore JNI library.
Creation of the shared counter then failed with EINVAL. All 38 workers
were reaped. Both kernel configurations passed 480 tests each, with
124 service tests, 134 script tests and clean host and ARM64 Clippy runs.

## Explicit receivers, worker capacity and reviewed blockers — December 13, 2026

The [APK profile](docs/milestones/androidbox/APK_BINDING.md#thread-capacity)
now allocates up to 96 worker slots, tracks their peak occupancy and
uses one 128-bit wake mask across the scheduler, futex queues, Binder,
signals and I/O. Both kernel configurations passed 476 tests each.
The service suite passed 124 tests, the script suite passed 132, and
host and ARM64 Clippy checks passed, including syscall tracing.

[Counter v21](fixtures/art-runtime/app/ReminderReceiver.java) check.pjSlnN
verified a direct manifest broadcast, two distinct sender identities and
a canceled alarm followed by an updated one-shot delivery on the main
thread. It also exercised an empty widget registry, management restrictions,
UI mode and ordinary sends to an absent peer. The session presented 49
frames, received ten touches and ten key events, peaked at 16 workers,
and reaped all 26. Activity destruction preceded process cleanup. Offline review verified 34 images across Counter,
Paint, Notes and the original SDK Clock.

Calendar check.PyhVDx scheduled its own midnight broadcast and presented the
original AllInOneActivity. It displayed a blocking Google Play services
requirement in Chinese. The capture and teardown passed with six frames,
53 concurrent workers and all 63 workers reaped. **Calendar functionality is
blocked.** The [history report](scripts/android_history.py) distinguishes
this reviewed screen from a working session and keeps its diagnostic image
available locally. The mobile filter check covered 108 records, 47 groups,
450 links and one reviewed blocker.

Contacts check.8FHuzV initialized, created three notification channels and
queried widget IDs before its AndroidX DataStore library failed to link
libandroid.so. It reaped 38 workers without presenting the Activity.
Neither SDK APK was changed or redistributed.

## Offline profile and component settings — December 13, 2026

The [manager](user/android-runtime/manager/README.md#empty-user-profile-and-component-overrides)
answers Android account and cross-profile queries for the empty local user.
The account feature query uses an asynchronous Binder response. Sync reads
respect the two normal read permissions. Component settings are scoped to
the current verified installation and checked during discovery and launch.

Counter v19 check.J6AIEP received an empty account array on its main thread,
verified no profile targets or sync activity, disabled and restored a second
Activity and rejected an unknown class. The later navigation sequence visited
that Activity twice. QEMU recorded 48 frames, ten touches, ten key events
and 24 threads created and reaped. All five native processes were reaped.
The Python suite passed 123 tests. A review with previously captured Paint,
Notes and Clock verified 34 images across four sessions.

With the same original inputs as below, Contacts check.VB4xGD passed both
component updates and then tried to broadcast to an absent dialer package.
The current receiver policy rejected it. Calendar check.efdAbN read the
sync state, account list and profile targets. It encountered unavailable
restrictions and UI mode services, then failed to start more worker threads.
Neither reached a first frame. Cleanup reaped 26 and 39 threads respectively
and left no live pages, tables or files.

## Larger signed APKs and API-specific signers — December 13, 2026

The [host](scripts/android_apk_input.py) checks compressed input,
uncompressed entries and installed size including arm64 copies. It selects
the 352 MiB read-only archive only above 320 MiB. Guest RAM and resident
page limits stay unchanged. The kernel recorded 343,480,320 bytes for
SDK Google Contacts and 353,966,080 bytes for SDK Calendar. The large
profile passed 474 kernel tests and both ARM64 Clippy configurations.
The Python suite passed 122 tests.

The first host checks found a missing badging icon and API-specific
certificate rotation. The revised launcher selects the sole manifest
launcher when needed. It selects the current APK signer for guest API
36 and still requires independent Framework verification. Both original
APKs registered, including AndroidX multiprocess initializers in the
default process. Contacts check.Pa8QLo published six providers before
the missing account service interrupted Application initialization.
Calendar check.RHFKai published four and failed on a missing cross-profile
service. Neither run reached a first frame. Both reaped five native
processes and left no live pages, tables or files.

## Immutable PendingIntent broadcasts — December 13, 2026

[Session tokens](user/android-runtime/manager/src/events/senders.rs) support immutable local
broadcasts and one inexact non-wakeup deadline per token. Original
Android PendingIntent and AlarmManager clients use the attached
manager's verified Binder contract. No receiver, deadline or sender
survives session exit.

The [v18 Counter](fixtures/art-runtime/app/PendingCheck.java) capture
check.g7IES4 verified creator identity, lookup, reuse, replacement,
explicit send, cancellation, an updated one-shot alarm payload and
three stale-token rejections. Both callbacks arrived on the main Looper.
The guest presented 49 frames with ten taps and ten keys, reaped 25
threads and closed every file description. All 117 host script tests
passed. The four-application review used this capture together with
check.RNzYKl, check.115II2 and check.Wj1aJv from earlier revisions.

## Android broadcasts within one application — December 13, 2026

The [manager](user/android-runtime/manager/src/events/receivers.rs) can send plain and
package-scoped broadcasts through the original Android 16
scheduleRegisteredReceiver transaction. [Action matching](crates/bndr-sm/src/android_broadcast.rs)
is scoped to the attached package. The confirmed subset excludes manifest
receivers, permissions, options, cross-package routing and ordered delivery.

The [v17 Counter](fixtures/art-runtime/app/BroadcastCheck.java) capture
check.rOEwdt verified deduplicated registrations, a two-receiver delivery
of independent mixed-language payloads and a second action reaching one
receiver. Unmatched and post-unregister broadcasts each reached none.
Three invalid calls were rejected. The guest completed 46 frames, ten
taps and ten keys with all 24 threads reaped. The service crate passed
123 tests and Clippy. The Python suite passed 116 tests.

## Offline Mandarin input in Android editors — December 13, 2026

The [preview keyboard](user/android-preview/Keyboard.java) offers
[full Pinyin](docs/milestones/androidbox/APK_PREVIEW.md#typing-chinese)
on a physical US keyboard. Its bounded candidate strip works locally on
the software display. A system IME and touch keyboard remain open.

The first screenshot comparison in check.FwVYBk assumed the digit baseline
stayed fixed. Android moved it down nine pixels after Chinese font fallback.
The revised check compares pending input to a frame taken just before F2
and checks the final mixed text across editing and database operations.
The v6 notebook capture check.RNzYKl verified cancellation, navigation
through candidates, number-key selection, clipboard, undo, redo and two
SQLite revisions. The guest presented 69 frames for 37 keyboard events
and six taps. It reaped all 21 threads. The run saved 13 screenshots
and the host suite passed 115 tests. Touch selection and the Ctrl + Space
shortcut were outside this capture.

## Android ParcelFileDescriptor transports — December 13, 2026

The [poll hub](kernel/src/linux_poll/local.rs) supports pipe2 and
anonymous AF_UNIX socket pairs. The [scheduler](kernel/src/scheduler/linux_threads/io/local.rs)
handles nonblocking calls, vector reads and writes, poll, EOF and peer
shutdown. The per-endpoint queue is limited to 16 KiB. Paths, network
sockets and descriptor passing in socket messages are outside this change.

Android StrictMode rejected the initial blocking poll on the app's main
thread. The Counter moved the transport checks to a worker, keeping the
policy in effect. The corrected v16 capture check.4Yib2W reported four
local writes, four reads and eight endpoints, all closed. It checked an
empty nonblocking read, a wakeup from a second thread, six bytes through
writev and readv, last-writer EOF, reliable pipe error delivery, and a
reply after socket half-close. All 24 threads were reaped. The run had
49 frames, 11 captures, zero unknown calls and zero bad addresses.

Host checks passed 474 kernel tests in each APK profile, 119 service
manager tests, 112 Python tests, host and both ARM64 Clippy builds.
The joint review reused the other three app captures from the preceding
batch and verified all 33 images again.

## Emulated package storage and local APK history — December 13, 2026

The [private volume](kernel/src/linux_private.rs) also backs user 0's
package-specific external files, cache, media and OBB directories. The
kernel prevents mutation of shared ancestors and cross-root moves. The
[Framework bridge](user/android-runtime/manager/src/system/mod.rs) returns the primary volume
and a fixed external power source. There is no battery telemetry.

JNI Counter v15 wrote a file, moved it from cache into Documents, read it
through all three mount names, and recovered the allocated block after
deletion. Attempts to create directories outside the granted roots
failed. BatteryManager reported no charge estimate and both sticky
queries matched the initial receiver callback on the main Looper.

Four fresh ARM64 HVF sessions used independent temporary disks.

| Application | Target API | Capture | Frames | Images | Threads reaped |
| --- | --- | --- | --- | --- | --- |
| Original SDK Paint | 36 | check.115II2 | 13 | 2 | 21 |
| SQLite Notes v5 | 35 | check.LRVEeB | 56 | 12 | 21 |
| JNI Counter v15 | 36 | check.ysqVnF | 49 | 11 | 23 |
| Original SDK Clock 7.5 | 33 | check.Wj1aJv | 57 | 8 | 35 |

All four runs passed the joint review with zero unknown syscalls and
zero bad addresses. The 33 image hashes and 72 gallery links matched.
Clock still reported missing Play Store and AppSearch. The checks passed
468 kernel tests in each of two APK profiles, 119 service manager tests,
111 Python tests, host Clippy and both ARM64 Clippy configurations.

The [offline index](scripts/android_history.py) replayed 91 usable runs
from six package names across 37 distinct test groups. It excluded two
native termination probes and 26 older records that could not satisfy
the current evidence checks. A local browser verified filters, narrow
layout and 362 links. Historical failures remain in that report.

## Local Android started and bound services — December 13, 2026

The [application manager](user/android-runtime/manager/src/services.rs) schedules
Service creation, start commands, binding, publication, rebind, unbind
and destruction on the original Android application thread. A separate
[Rust lifecycle](crates/bndr-sm/src/android_service.rs) guards each
instance. The process must match the verified package and user. Only
explicit local components and scalar extras are supported. Background
work across launches, foreground notifications, isolated and remote
services remain open.

JNI Counter v14 in check.iWjwYi handled four service instances. Two
consecutive starts used the same instance. The old start ID could not
stop the newer request. A stopped component restarted with a fresh
token. Two clients shared a Binder, then reconnected after onRebind.
The check also covered onNullBinding and the final onDestroy before
the root Activity paused. The run recorded 48 frames, 11 captures, ten
taps, ten key events, 322,088 Linux calls, 22 reaped threads, no failed
Binder transactions and no unsupported syscalls or bad addresses.

The host checks passed 119 service manager tests, 106 Python tests and
service manager Clippy with warnings denied. The unmodified SDK Clock
in check.rJot4m also completed all six taps and the stopwatch checks in
49 frames, with all 38 threads reaped. Offline review combined these
two runs with the existing Paint and Notes captures (33 images).

## Android application panels and local time — December 13, 2026

The [software panel host](user/android-preview/PanelHost.java) supports
up to eight additional application windows. Each gets its own decor
attachment, layout, input target and drawing callbacks. A focused popup
can consume Back without closing its Activity. A paused Activity can
still clear its own primary window flags during onStop.

The [local SDK Clock demo](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-clock)
uses the Android time zone index and defaults to zh-CN. Both the privileged
parser and the app report the effective region. The Chinese font path hit
the resident page limit in an earlier run. Large immutable file mappings
now populate frames on access. Mappings with MAP_POPULATE retain their
original behavior. No guest memory limits changed.

JobScheduler declines work because the session has no background job host.
ShortcutManager has no external launcher store. Counter v12 verified
the rejection of both job submission methods, empty pending job and
shortcut lists, and a focused popup via the public Android APIs. It kept
the count at six on Back, then confirmed reset by touch.

A later pause landed on a blank frame of the blinking stopwatch. Capture
now waits for visible digits twice. Exiting while paused also exposed a
missing notification channel list. The manager now exposes bounded,
session-only channel metadata and keeps posting disabled. Counter v13
created and queried two channels with Chinese names, confirmed that DND
bypass was cleared, checked a blocked notification and deleted both
channels. This also exercises Android 16's separate empty-group query.

The original Google Clock 7.5 APK in check.ympXvj reached its Chinese
clock view with Asia/Shanghai time. Six tablet taps covered the stopwatch
and timer tabs, starting, pausing and resetting the stopwatch, and returning
to the clock. The guest reported 53 frames, 3,510 file page faults,
112,734 peak resident Linux pages and 36 reaped threads. This was an
offline foreground session. Timer expiration, alarm delivery and audio
remain unverified. Play Store, AppSearch and battery statistics were
unavailable. BoringSSL's optional execute-only protection request still
returned EACCES.

The grouped checks passed 105 Python tests, 112 service manager tests,
466 kernel tests in each of the APK runtime and display profiles, host
Clippy, and ARM64 Clippy with and without syscall tracing.

Four HVF captures passed the combined offline review after the fixes.
Paint and Notes retained their successful suite runs. Clock and Counter
were rerun after the notification fixes. All 33 PNG hashes and 72 local
links checked out. Each session reclaimed all five child processes,
released the temporary disk and reported zero unknown Linux calls and
invalid addresses. The remaining host artifacts contain local diagnostics.

| App | Target SDK | Capture | Frames | Images | Reaped threads |
| --- | ---: | --- | ---: | ---: | ---: |
| SDK Paint | 36 | check.PwTMuR | 14 | 2 | 21 |
| Notes | 35 | check.M681GM | 55 | 12 | 21 |
| JNI Counter v13 | 36 | check.OyKECJ | 49 | 11 | 22 |
| SDK Clock | 33 | check.ympXvj | 53 | 8 | 36 |

## Android content, power and time — December 13, 2026

The application manager now routes [local content changes](user/android-runtime/manager/src/system/content.rs)
and [one-shot listener alarms](user/android-runtime/manager/src/events/alarms.rs) through the original
Framework. It admits same-process exported provider declarations without
publishing their handles to other applications. Only the app's own
authorities can originate changes. Android's foreground HandlerThread can
request nice -2. The scheduler compares the boost only within its process.

The new power and thermal endpoints let Android construct a PowerManager.
A declared WAKE_LOCK allows a partial wake lock inside the foreground guest.
There is no host power control, scheduled restart or background wakeup.
Process and manifest service queries only describe the admitted app.

Counter v10 on API 36 verified two changed URIs, rejection of a mixed
settings batch, TextClock attachment and removal on both visits, process
identity, lock acquire and release, a main-thread thermal callback and
cancel, replace, fire and completion of a one-shot alarm. It produced
42 frames and nine captures. The guest reclaimed 22 threads after
314,536 Linux calls with no unsupported calls or invalid addresses.

The grouped runtime checks passed 110 bndr-sm tests and 464 kernel tests
in each of the APK runtime and display profiles. The guest memory probe
also passed with the updated foreground priority limits. The notebook
v5 capture denied undeclared wake-lock use and completed 55 frames.
The unmodified SDK Paint app drew a continuous stroke. All three fresh
captures passed the offline review of 23 images and 51 links.

The unmodified Google Clock 7.5 APK from the local product image reached
its CLOCKS tab after attaching its provider and using the power service.
Its first PopupWindow requested a system window and triggered a fatal
graphics allocator error. This attempt failed.

## Nested Android Activities — December 13, 2026

The [task owner](crates/bndr-sm/src/application_lifecycle.rs) accepts up
to seven visits above the launcher. Each parked Activity retains its own
window. Client transactions for pause, stop, result and resume use the
immediate caller's token. The preview delivers focus only to the restored
top. Cross-package calls, new tasks and process recreation remain open.

The ARM64 Counter ran three visible Activities on a fresh HVF disk.
Details selected 5 through the picker, cancelled a second selection and
returned 6 to the root. Nine QEMU captures verified the changes. The app
completed four visits with eight taps and nine keyboard actions including
Back, presented 41 frames and reset to zero. All 22 threads were reaped
after 300,288 Linux calls without unsupported calls or invalid addresses.
The 108 bndr-sm tests, Clippy and 90 Python checks passed. Reviewing this
run with the existing Paint and notebook captures verified 23 images and
51 links.

## Android text toasts — December 13, 2026

The [notification endpoint](user/android-runtime/manager/src/system/notifications.rs) accepts
plain-text Android Toast requests from the admitted app. The software
preview acknowledges showing and clearing the message before callbacks
reach the app. Notification posting, channels and custom windows remain
unavailable. The API 35 notebook displayed a Chinese revision notice
after each successful SQLite reopen. The first was cancelled after
1,448 ms. The second expired and cleared after 2,240 ms. Both callback
pairs followed the recorded frames. The capture contains 54 frames,
22 keyboard actions and six taps.

The grouped checks passed 107 bndr-sm tests, Clippy and 90 Python tests.
The original SDK Paint Activity, notebook and ARM64 JNI Counter ran on
separate temporary HVF disks. The local report verified 20 captures and
45 links. All 64 guest threads across the three runs were reclaimed.

## Android configuration APKs — December 13, 2026

The [APK launcher](docs/milestones/androidbox/APK_BINDING.md#configuration-apks)
can open a local directory with a signed base APK and up to 16 configuration
APKs. The host checks version, signer set and content digests for the
whole installation. Android PackageParser handles the installed directory,
verifies all four signatures in the example, and delivers the resource
paths to the original ActivityThread. The report identifies a group by
its installation digest and retains individual hashes in JSON.

The local-file capture loaded the Counter title from config.en, the Add one
label from config.xhdpi and the JNI library from config.arm64_v8a. The
application checked all three records and the JNI result before drawing
the first frame. No tap was sent to this external input. The guest reaped
22 threads after 285,187 Linux calls with no unsupported call or invalid
address. All 88 script tests passed. Code splits, dynamic features, archive
selection and automatic downloads remain outside this implementation.

## Window metrics and keyboard focus — December 13, 2026

The [software window](user/android-preview/SoftwareWindow.java) now
shares the guest's full-screen geometry with Android WindowMetrics and
the attached view hierarchy. The window service reports the display frame
and its empty insets. Focus navigation uses the real ViewRootImpl touch
mode and Android focus search. Tab, Shift+Tab, arrows and Enter work with
standard buttons. A pointer down switches back to touch mode.

The first Counter v6 run exposed an old v5 requirement in the test app.
The build now derives that assertion from the manifest. The next run
verified the root and two child windows, keyboard increment and reset,
five pointer taps, both Activity results and final Back. Its 26 frames
and 293,832 Linux calls completed with all 22 threads reaped and no
unsupported syscall or bad address. The SDK Paint check recorded its
14 frames with the same 720 × 1600 inset frame. All 83 host script tests
passed. This remains a single software display without a compositor.

## Session clipboard and editor shortcuts — December 13, 2026

The native [clipboard](user/android-runtime/manager/src/system/clipboard.rs) retains one plain-text
item for the supervised app. The original Android ClipboardManager handles
get, set, clear and change listeners. TextView handles shortcut dispatch and
the undo stack. The host clipboard stays separate. A rejected HTML write
left the previous Chinese text intact.

The signed API 35 notebook received 22 key events and six taps. Its copy,
cut and clear callbacks arrived in order. The host compared cut, paste,
undo and redo frames against the empty and saved text regions. The guest
completed both database revisions in 46 frames with 313 lock operations
and seven shared mappings. All 21 threads were reaped. The run recorded
294,876 Linux calls without an unsupported syscall or invalid address.
The host passed 106 bndr-sm tests, Clippy with warnings denied and 81 script
tests. Earlier notebook captures retain their original checks.

## Local APK inspection — December 13, 2026

The launcher can [inspect a local APK](docs/milestones/androidbox/APK_PREVIEW.md#demo-launcher)
before building the system. It shows verified certificate and file digests,
the package, SDK versions, code and library counts, permissions and public
MAIN candidates. The menu offers component selection when needed. The
build verifies the chosen file again and rejects a digest change.

Read-only inspection identified the Counter's arm64 library and the
catalog fixture's two launcher entries. A separate unchanged multi-action
APK opened through the local-file path and displayed its two buttons and
pending state. No automated tap was sent to this supplied APK. The guest
completed 280,573 Linux calls without an unsupported syscall or invalid
address and reclaimed 20 threads. All 80 host script tests passed.

## Offline connectivity and AppOps — December 13, 2026

The [offline service adapter](user/android-runtime/manager/src/system/mod.rs) resolves the
missing services observed during the previous APK runs. Android's proxy
initialization needed the original NetworkUtils JNI library from the same
tethering APEX. The package builder now imports and verifies it as part
of the local dependency set. All four new endpoints are published by the
native manager. The app receives discovery rights only. The offline
session still has no network interface or Internet grant.

Counter v5 checks the declared network state permission and its absence
for another package. It sees no connectivity and zero traffic, verifies
AppOps identity and camera denial, then registers and releases two default
network callbacks in order. It completed 22 frames and reaped 22 threads.
The notebook has no declaration and observed SecurityException, then
finished all 35 frames of its SQLite and keyboard sequence. SDK Paint
completed its original 14-frame stroke. The prebuilt Resources APK also
started and completed normally. All four fresh sessions had matching
signers and base disk hashes, 84 threads reaped, no unsupported syscalls
or invalid addresses, and no missing services in the offline report.
The host suite passed 74 tests. These checks cover the recorded paths.
Network transport, live connectivity transitions and usage history remain
open.

## Package identity, permission results and discovery — December 13, 2026

Host apksigner and the guest Framework verify the same captured APK.
Android's v3 verifier initially failed when prefaulting its digest window.
The kernel now accepts MAP_POPULATE for immutable files whose pages it
already populates. Permission, offset and end-of-file checks stay in place.
The [package service](docs/milestones/androidbox/APK_BINDING.md#session-package-queries)
retains signing history, single-package visibility, permission descriptions,
device features and a small set of Android-generated intent resolutions.

Counter v4 checks raw certificates, SHA-256, a changed digest, foreign
UIDs, package enumeration, launcher lookup and its private Activity. It
checks that CAMERA is dangerous and denied, and receives the asynchronous
denial callback on Android's main thread before continuing navigation.
The guest has no camera or interactive grant UI. The offline report
requires distinct parser and app log identities and records missing
optional services separately from failed tests.

The kernel apk-display profile passed 464 host tests and Clippy. The Python
suite passed 74 tests. The capture used a fresh temporary disk for each APK.
The SDK Paint Activity drew its stroke in 14 frames, the notebook completed
its save and version sequence in 34 frames and the JNI Counter completed
both result paths in 21 frames. The prebuilt Resources APK displayed
its XML layout and finished cleanly. All four runs had matching signer
sets, zero unsupported syscalls and zero invalid addresses. Logs identified
missing netstats, appops and legacy_permission services.

## Local APK launcher and input devices — December 13, 2026

The [launcher](Bndroid.command) offers a Chinese menu for three demos,
a local APK, environment checks and a grouped capture. It selects HVF
when advertised by QEMU on Apple Silicon. Each launch uses a temporary
overlay. A combined offline review validates logs, package records,
screenshot hashes and a common Framework identity before producing
a [local gallery](docs/milestones/androidbox/APK_PREVIEW.md#demo-launcher).

A capture of the checked-in Resources APK exposed a crash after the
first frame. PhoneWindow prepared the system menu and attempted to
load the virtual keyboard through a missing InputManagerGlobal. The
preview now publishes a real IInputManager endpoint and serves static
Android InputDevice records. The native KeyCharacterMap supplies US
keys and modifiers to Android and the focused editor. The unchanged
APK then displayed its title and XML content, passed the device checks
and completed its lifecycle. It reaped all 20 threads, made 266,863
Linux calls and left the base disk unchanged.

The launcher suite then passed the unmodified SDK Paint Activity
(14 frames), SQLite notebook (35 frames) and JNI Counter (22 frames).
All four guests recorded zero unsupported syscalls and invalid addresses.
Each demo reaped 21 threads and released its generated rootfs and disk.
The gallery linked all 16 verified screenshots. The Python suite passed
72 tests. These checks cover captured input and the selected applications.
A system IME, other layouts and general Android compatibility remain open.

## Android Activity results and Intent extras — December 13, 2026

The task service binds each result to its original request code, app
identity and root token. The native service uses the frozen Framework's
Intent templates and validates a bounded scalar Bundle with an
allocation-free [decoder](crates/bndr-sm/src/android_extras.rs).
An ActivityResultItem now precedes the root's resume in one transaction.
The Bionic service uses link-time optimization to compile the required
Rust core routines as position-independent code.

The signed arm64 Counter made two visits to its private details page.
It checked a Chinese title, count, boolean and 64-bit session value and
queried its actual calling Activity and package. Back returned a canceled
result for request 42 and left 1 on screen. A second visit updated the
value through request 43, verified 2 on the original page and reset to
zero. Four rejected requests covered a missing component, a different
package, a nested Bundle and a new-task flag. The run presented 22 frames
and saved six guest screenshots. The guest made 273,716 Linux calls.

The follow-up group passed the API 35 SQLite notebook, the unmodified
API 36 SDK Paint Activity, Clippy, 104 service-manager library tests
and 68 Python tests. All three fresh guests retained the original disk
hash, reaped 21 threads and recorded zero unknown calls and invalid
addresses. Only same-package, single-child requests with the supported
scalar types have been exercised.

## Explicit Android Activity navigation — December 13, 2026

The [software preview](docs/milestones/androidbox/APK_PREVIEW.md) can now
host a root and a second Activity in the same signed package. The manager
accepts a plain explicit Intent from the attached application, validates
the installed target and issues a new child token. The Rust owner checks
the ordered lifecycle callbacks against the caller, current token and
launch sequence. A stopped parent keeps its original View tree.

The arm64 Counter capture rejected missing and foreign targets, opened a
private details Activity, read 1 from the app's own file, went Back,
verified the original count on screen and reset it to zero. The run
produced five screenshots and 15 frames. An earlier run exposed a second
resume failure because the preview had suppressed client visibility.
The adapter restores that bit before Android's resume check without
registering another system window. The verifier allows a one-way resume
acknowledgement to arrive after focus restoration and still requires it
before Back.

The same group passed the notebook SQLite history exercise and an actual
tablet stroke in the original SDK Paint Activity. All three HVF guests
reported zero unsupported calls and invalid addresses, 21 reaped threads
and an unchanged disk. Clippy, 102 service-manager tests and 68 Python
tests passed. The result applies to one foreground task with one child.
General Android application compatibility remains open.

## SQLite-backed notebook history — December 13, 2026

The [notebook](docs/milestones/androidbox/APK_PREVIEW.md#temporary-notebook-and-keyboard)
now uses Android SQLiteOpenHelper and keeps 20 revisions in the
session-private volume. The integrated capture saved a one-line draft
and its two-line revision. After each commit the capture build deleted
all rows in an uncommitted transaction, rolled back, closed the helper
and read the saved record through a fresh connection. It checked WAL
mode, SQLite integrity and the full text. Six taps exercised save,
clear, restore and both navigation directions. The guest presented
36 frames with 12 keyboard events, 313 record lock updates and seven
shared file mappings. The host checked eight screenshots and verified
that the two saved revisions remained distinct.

The notebook, original SDK Paint and arm64 JNI Counter passed the grouped
HVF run. Each reported zero unknown syscalls, zero bad addresses, 21
reaped threads and an unchanged base disk. The host passed 67 Python
checks and 463 kernel library tests in each of apk-runtime and apk-display.
Clippy passed on the host and for the AArch64 display build with both
tracing settings. Private mappings remain non-executable and live only
for the owning process. No cross-process database sharing or reboot
persistence was tested.

## Foreground Activity completion — December 13, 2026

The signed notebook and original SDK Paint completed through F12.
The arm64 JNI Counter took Android Back through the platform
IRequestFinishCallback and Activity.finishAfterTransition. In all three
runs, ActivityThread performed pause, stop and destroy on its main
Looper. The manager admitted each report against the same task token
and launch. The controller waited for window release and the protected
completion property before allowing Init to reap the application.
Process lifetime remains supervised. This covers the resumed root
Activity of a single task without a result Intent.

All three temporary HVF guests passed, including input, capture and
cleanup. The bndr-sm library passed 100 tests and Clippy. The 65 Python
checks included wrong-owner, missing, repeated and misordered evidence.

## Focused text editing in a temporary notebook — December 13, 2026

The [signed API 35 notebook](docs/milestones/androidbox/APK_PREVIEW.md)
received 12 physical keyboard events and three taps. The Android editor
handled correction and a line break. The app saved both lines to
SharedPreferences, cleared the editor and restored the saved text.
The capture build checked the full string and the host compared both
text regions in the guest scanout. Interactive sessions accept free text
without the sample check. The keyboard uses a US layout and a focused
InputConnection. System IME composition remains open.

The grouped HVF run passed the notebook (22 frames), original Android
16 SDK Paint (14 frames), and arm64 JNI Counter (7 frames). Each reaped
21 threads with an unchanged base disk, zero unknown syscalls and zero
bad addresses. All 65 Python checks passed.

## Original SDK Paint, private providers and software windows — December 13, 2026

The [Android 16 SDK demo](docs/milestones/androidbox/APK_PREVIEW.md#original-android-16-sdk-paint-demo)
ran the original signed com.android.egg APK on Bndroid. The package
parser accepted the public Paint Activity by its explicit MAIN entry.
ActivityThread installed both AndroidX providers before Application
startup. The display adapter attached the decor to Android's ViewRootImpl,
delivered focus and dispatched a virtual tablet stroke through the
Activity. The two framebuffer captures show an empty canvas followed
by a continuous black stroke. The run presented 14 frames and handled
263,481 Linux calls.

The JNI Counter verified private provider metadata and retrieved its own
Chinese resource and process ID via ContentResolver. The attached window
delivered both taps through the standard Android click queue. Its 8 frames
showed 0, 1 and 0. The first and last captures had identical hashes. The
original statsd JNI library now loads on demand for gesture classification.
Both successful runs reported zero unknown syscalls, zero bad addresses,
21 reaped threads and unchanged disk bases. The grouped checks passed
62 Python tests and AArch64 Clippy with and without syscall tracing.

During bring-up a main-thread exception triggered a race between Binder
death and process exit. The supervisor now returns a failed session after
complete cleanup. Subsequent Java failures were classified as application
crashes. This profile has one software window and no system compositor,
IME, or general Android services. A4 through A6 remain in progress.

## Session storage and APK evidence — December 13, 2026

The supervised app has an 8 MiB [private file volume](docs/milestones/androidbox/APK_PREVIEW.md#temporary-application-files)
in guest memory. It holds user 0's package data for the life of the app.
The Counter exercised file operations, atomic replacement, two Android
SharedPreferences commits and an XML reload under a different name.
The runner now removes the generated rootfs and disk after checking the
base. The [offline report](docs/milestones/androidbox/APK_PREVIEW.md#compare-local-runs)
compares saved package receipts, capture hashes and observed API gaps.

The Java run made 224,726 Linux calls. The JNI preview made 256,687 calls,
reaped all 20 threads and displayed 0, 1 and 0. Neither run reported unknown
syscalls or bad addresses. The same signed JNI app loaded at different
addresses across two guests. A separate intentional SIGKILL produced a
failed app result with cleanup. Host checks passed 1,191 workspace tests,
459 kernel tests in each APK configuration, 57 Python tests, and host and
AArch64 lint. Persistence, databases and general scoped storage remain open.

## Activity preview and arm64 JNI — December 13, 2026

The [software preview](docs/milestones/androidbox/APK_PREVIEW.md) uses the
original ActivityThread to launch a signed APK, inflate its layout and run
its Activity callbacks. The native manager supervises the launch and checks
the host-supplied package identity. An optional Instrumentation adapter
draws Android Views into a shared Bitmap. An independent display broker
accepts frames over Binder and routes virtio pointer events. The existing
Resources APK displayed its own title and TextView. The JNI Counter loaded
its own arm64 library, rendered 0, incremented to 1 and reset to 0. The
initial and reset screenshots were byte-identical.

The native check verifies code and data permissions, relocated read-only
data and library location. An intentional app termination in a separate
guest returned a failed application result and reclaimed the session
without a kernel panic. The host suite passed 1,190 workspace tests, 454
kernel tests for each APK configuration, 52 Python checks and host and
AArch64 lint. The software display covers one detached View hierarchy.
General Android window, service and device integration remain open.

## Signed APK Application startup — December 13, 2026

The new [APK runner](docs/milestones/androidbox/APK_BINDING.md) starts an
offline Android 16 app in QEMU using the original ART, Bionic, ServiceManager,
Framework and ActivityThread. A separate parser VM verifies the manifest and
publishes the installed record to the native manager. The manager authorizes
binding, delivers the platform parcel and application shared memory, and waits
for the app's synchronous completion. The parser has exited by the time the
app starts. Its DEX is absent from the application classpath.

Both the new signed Counter example and the existing AndroidBox Resources APK
reach Application creation through this path. The Counter callback runs its
own DEX, reads Chinese text, and verifies the main Looper, class loader, APK
path, UID, launcher and package metadata. The Resources APK uses the platform
default Application. Neither check launches an Activity window.

The two runs verified unchanged temporary disk bases and reclaimed all five
children, their threads, file descriptions, Binder resources, memory pages and
tables. The host checks passed 1,186 workspace tests, 451 APK kernel tests,
51 Python checks and host and AArch64 lint with warnings denied. QEMU checks for memory, memfd, original ActivityThread attachment and
the native boot profile also passed. This covers the bounded A1 and A2 paths.
General applications, user data, graphics and wider API coverage remain open.

## Original ActivityThread startup — November 7, 2026

Original app_process/ART now enters `android.app.ActivityThread`. A native
application manager admits its original IApplicationThread using native UID,
launch profile and sequence, delivers a main-Looper ping, rejects foreign
attachment, and observes Binder death after Init terminates the application.
Death revokes the shared readiness property. The reusable Rust lifecycle owner
guards stale callbacks/death events across PID and endpoint reuse.

Verified offline Conscrypt extraction adds four original APEX libraries from the
same local SDK image. All 354 previous input records are preserved; the new
358-file set remains local. The launcher uses the original boot classpath without
duplicating Framework DEX in an application classpath. No original library,
boot class or service-context file is changed.

See [ActivityThread startup](docs/milestones/androidbox/ACTIVITY_THREAD_0.md) for
runtime evidence, input provenance and exact limits. This establishes original
thread registration and main-loop dispatch. APK binding, Application/Activity
creation, general app graphics and A1–A6 remain unfinished.

## Original ServiceManager and native policy update — November 6, 2026

The unmodified local ServiceManager starts on Bndroid and answers the original
libbinder_ndk lookup/ping path. Init-issued service/property grants supply native
authority; the SELinux service-query ABI exposes those decisions without a
permissive bypass. Binder delivers authenticated sender security contexts.
Bionic writes the actual readiness property through a bounded native endpoint;
shared read-only mappings and inode/offset futex keys publish and wake correctly.
Application spoofing and unknown-service access are denied.

Final identity/policy evidence (`check.kavy9Z`) and original daemon/client evidence
(`check.bj4Ejz`) pass with syscall tracing and complete resource reclamation.
The latter has four authenticated Binder request/reply/SID exchanges, real daemon
readiness, and distinct successful-client/terminated-daemon cleanup. Binder
regression (`check.mWZCh0`) passes. Framework repeat (`check.Jy0dCA`) completes both
normal VM shutdowns and reclaims all 16 workers; an earlier second-shutdown
deadline (`check.xmjHo2`) remains recorded as a failure. The repeat preserves the
original limits and does not establish broad performance stability.

Host validation covers 1,177 workspace library tests, 445 service-profile kernel
tests and 40 Python checks, with host/AArch64 Clippy warnings denied. All
successful native gates retain unchanged disks
and zero live pages/tables/files/events/Binder resources. The 354-file source set
is unchanged and remains local. See [Service Policy-1](docs/milestones/androidbox/SERVICE_POLICY_1.md)
for the grant/property ABI, retained diagnostics and evidence. Dynamic CoreSystem
policy, separate service providers, ActivityThread and A1–A6 remain incomplete.

## System-service launch and timer update — November 6, 2026

Init now selects immutable Linux executable/argument profiles with distinct
UID/GID and Binder context-manager domain authority. Syscall identities,
auxiliary-vector credentials, signal senders and Binder calls use the owning
process identity. Timerfd supplies real expiration counting, blocking and epoll
wakes; ppoll covers the existing file/event/Binder targets with signal masks and
timeouts. Native authority checks reject application manager registration.

The same installed SDK supplies five additional original service inputs through
checked offline GPT/liblp/EROFS extraction. All 349 prior file records remain
unchanged; the source set is 354 files / 265,938,573 bytes. Inputs and evidence stay
local. No source image is modified or mounted.

The owned identity/timer/ppoll gate passes (`check.5ahc7q`). Full Framework (`check.5PPxia`), Binder
(`check.sOj8Xg`), eventfd/epoll (`check.6TGEzH`) and default native boot regressions
pass. Host checks cover 1,171 workspace tests, 440 service-profile library tests
and 39 Python checks, with host/AArch64 Clippy warnings denied. The unmodified
ServiceManager now gets past Perfetto's ppoll requirement but still fails at
`selinux_status_open` (`check.XqLSfG`); failure cleanup reclaims both processes and
all resources. This does not complete ServiceManager, ActivityThread or A1–A6.
See [Service Bootstrap-0](docs/milestones/androidbox/SERVICE_BOOTSTRAP_0.md) for
input boundaries, failure evidence, current limits and final native receipts.

## Binder file transfer and service event-loop update — November 6, 2026

Binder now captures actual open descriptions, installs whole FD batches in the
receiver with CLOEXEC, shares offsets/status flags and rolls back failed receives.
Node/caller consent gates request/reply FD transfer. Full descriptor tables fail
without partial installation; a failed request resumes the receiving thread's
blocking loop. Memory-file resize invalidates all affected process mappings before
freeing frames, and write seals inspect mappings in every process.

Binder epoll readiness is computed for the original waiting process/thread from
non-consuming snapshots. External notifications propagate through nested epoll,
and last-close cleanup removes watches without retaining Binder devices. The
snapshot boundary avoids Binder/event-lock inversion during transferred-file
cleanup. SG/FD-array transport, Binder-device transfer, ServiceManager, ActivityThread
and per-app policy remain open. Full Android application compatibility is still
unproven; A1–A6 remain incomplete.

The final native gate (`check.ixHTrO`) verifies real file sharing, cross-process EOF
faults and regrowth, seal enforcement, both receiver-table exhaustion directions,
invalid copies, creator exit and nested Binder epoll. Eleven FD submissions include
five delivered descriptors and two atomic installation failures, with zero
remaining resources. Host validation passes 1,165 workspace library tests, 434
Framework library tests and 34 Python checks. Memfd, managed APK/GC/JNI and
eventfd/epoll regressions pass with unchanged temporary disks. The final Framework
repeat (`check.mY1RXD`) completes both normal startup/shutdown generations and
reclaims all 16 workers; an earlier second-generation deadline remains recorded
as a failure. Host/AArch64 Clippy passes with warnings denied. Evidence and
regression diagnostics are recorded in
[Binder Files-2](docs/milestones/androidbox/BINDER_FILES_2.md).

## Binder objects and nested callbacks update — November 6, 2026

Binder now translates strong/weak objects into connection-scoped handles, restores
local objects on round trips and manages explicit reference handshakes separately
from receive-buffer holds. Retain acknowledgments precede sender completion;
failed copies preserve reference/death notifications. One-way work is ordered per
object. Synchronous callbacks return to the original waiting thread, with bounded
call stacks, authenticated replies and descendant failure cleanup.

The combined native gate exercises two nested callbacks, seven translated
objects, ten reference events, independent one-way queues, malformed transfers,
three deaths and complete process/resource cleanup (`check.x1QDbZ`). Full Framework
passes both normal startup/shutdown generations (`check.b7VdzY`), and managed
APK/GC/JNI plus eventfd/epoll regressions pass with unchanged disks. Host validation covers 1,158
workspace tests, 427 Framework library tests and 34 Python checks; host/AArch64
Clippy passes with warnings denied. Full evidence,
failed diagnostics, regression results and current limits are recorded in
[Binder Objects-1](docs/milestones/androidbox/BINDER_OBJECTS_1.md).

FD/SG ownership, real ServiceManager and ActivityThread startup, per-app policy
and Android graphics/service bridges remain open. This does not complete A1–A6
or establish general Android application compatibility. Acquired binaries and
runtime evidence remain local/ignored; the demo uses temporary disk storage.

## Framework Looper and normal shutdown update — November 6, 2026

The full Framework command-line gate now passes with unmodified Android 16 app_process/AndroidRuntime/ART. Two cold launches complete Parcel/Bundle round trips, cross-thread Looper wakeups and delayed callbacks, return normally from Java, destroy the VM and exit zero. All 16 workers, event objects, Binder connections, pages, page tables and file descriptions are reclaimed. Evidence `.bndroid/art-runtime/check.qpDz2A` records 163,452 Linux calls, a 102,855-page peak, 335,965 reclaimed pages and an unchanged temporary disk. `framework_parcel_looper_verified=true`; `full_android_apps=false` and A1–A6 remain incomplete.

The kernel now implements actual eventfd counters and epoll readiness, blocking, deadlines, nested/edge/one-shot watches, descriptor lifetime, vectored I/O and signal-mask/restart behavior. Independent Binder/hwbinder/vndbinder domains and descriptor-close flush returns let the original Binder pool detach during VM shutdown. The Framework proc-map text limit now follows its larger VMA profile: 512 KiB, with the existing heap and physical limits retained. Diagnostic evidence showed the old 128 KiB bound failing despite 4.5 MB free heap. See [Framework Looper-0](docs/milestones/androidbox/FRAMEWORK_LOOPER_0.md) for implementation limits, failure history and validation.

Host validation passes 1,148 workspace tests, 417 Framework library tests and 34 Python checks; host-library and AArch64 Framework lint gates pass with warnings denied. Native event/Binder tests, boot/mobile UI, dynamic Bionic/thread/EOF and ART regressions are recorded in the milestone. Runtime inputs remain unchanged and local. ActivityThread, Binder objects/FDs, ServiceManager, service bridges and application graphics remain open.

## Initial Binder transport update — November 6, 2026

Two concurrent Bionic processes now communicate through the custom kernel's LP64 Binder adapter: context-manager byte transactions/replies, ordered one-way messages, authenticated process identity and death notifications. Read-only/non-executable receive pools, retained open-file ownership across descriptor reuse, interrupted reads, failed user copies, peer exit and complete cleanup have real QEMU evidence. The final native gate (`.bndroid/art-runtime/check.OfR9ow`) reports eight submitted transactions, three replies, three one-way messages, five expected failures, one death notification and zero live Binder resources. Its temporary disk is unchanged.

The original Framework starts its Binder pool and reaches the owned Java entry's actual Parcel/Bundle round trip. Looper creation still fails because eventfd is missing; no Looper, ActivityThread, ServiceManager or full-app acceptance is claimed. Binder object/FD transfer and capability policy remain open, so A1–A6 are still incomplete. A boot-stack overflow exposed by the larger root catalog was fixed by parsing directly into static storage, without increasing stack or memory limits. See [Binder Transport-0](docs/milestones/androidbox/BINDER_TRANSPORT_0.md) for scope, commands, evidence and the current failure.

Validation passes 1,139 workspace host tests, 407 Framework library tests, 33 Python checks, host-library and AArch64 lint gates, native boot/mobile UI, dynamic Bionic/thread/EOF regressions, shared code-cache, properties, memory, managed APK/GC/JNI, all signal gates and Framework frontend. Runtime inputs remain unchanged and local; the temporary-disk interactive demo remains available.

## Framework dynamic JNI update — November 6, 2026

TrafficStats's runtime JNI dependency is now included with its complete ELF dependency graph. The original Framework loads it through the unchanged Tethering namespace and reaches `RuntimeInit.nativeFinishInit`; startup then fails directly at the absent `/dev/binder`. The failed process and all six workers are completely reclaimed. Parcel/Looper, ActivityThread and A1–A6 remain incomplete. The local input set contains 349 files / 265,085,778 bytes. See [Framework JNI-0](docs/milestones/androidbox/FRAMEWORK_JNI_0.md) for current evidence and limits.

An erroneous Cargo cleanup removed the old local `target/` inputs/evidence during this work. Source, Git and SDK files were unaffected; inputs were re-extracted and current regressions rerun. New ART/Bionic inputs and evidence now live under ignored `.bndroid/`, independent of Cargo cleanup. Historical `target/` paths in earlier updates are no longer available locally. The interactive temporary-disk demo has been restored. Fresh validation passes shared code-cache, boot-property, memory, APK/GC/JNI, Framework frontend, dynamic Bionic/thread/EOF, native boot/mobile UI, 1,128 workspace host tests, 395 Framework library tests, 22 Python checks and host/AArch64 library lint gates.

## Shared ART code-cache backing update — November 6, 2026

Real memfd objects now supply shared physical mappings, truncation/EOF faults, seals, descriptor I/O and lifetime across close/reuse. ART's 64 MiB code-cache layout uses separate RW/NX and R/X views; single RWX mappings remain forbidden. The original physical/heap bounds remain, with compact page ownership and corrected reservation for fixed replacements. [ART Memfd-0](docs/milestones/androidbox/ART_MEMFD_0.md) records the behavior and [ADR 0002](docs/decisions/0002-linux-abi-release-and-code-cache.md) explains the partial Linux ABI release value and protection model.

The native memfd gate (`check.Zb1UFr`) passes in two generations with generated-code execution, six expected signal faults returned, a 17,335-page physical peak and complete cleanup. Properties/boot-clock (`check.Pxb0Zz`), memory/relocation (`check.x2KT7Q`) and APK/GC/JNI (`check.8rZwR4`) pass. Validation includes 1,128 workspace host tests, 395 Framework library tests, 20 Python checks, host-library and AArch64 Clippy, native boot/mobile and Bionic/thread/EOF regressions. Runtime inputs and all generated evidence stay local.

The unmodified Framework now passes code-cache initialization and reaches Java RuntimeInit. Public version properties and the source's 696-byte netbpfload version metadata bring the local input set to 348 files / 265,050,082 bytes; previous inputs are unchanged. The full gate (`check.fDK3by`) still fails: TrafficStats requests the missing dynamic JNI dependency `libframework-connectivity-tiramisu-jni.so`, then its exception path encounters the absent Binder driver. The failed process and all six workers are reclaimed with zero remaining resources. Parcel/Looper, ActivityThread, general APK support and A1–A6 remain incomplete. Earlier failure descriptions below are historical.

## Framework frontend and bootstrap update — November 6, 2026

The original Android 16 `app_process64` now loads its platform libraries, enters AndroidRuntime and executes ART's help/exit hooks in two supervised process generations. The verified source set contains 347 files / 265,049,386 bytes and all 46 boot jars, with unchanged hashes for the 66 earlier ART inputs. Acquisition supports checked resume and atomic receipts. Runtime inputs and notices remain local; only Bndroid adaptation code, owned probes and documentation enter Git. See [Framework Frontend-0](docs/milestones/androidbox/FRAMEWORK_FRONTEND_0.md).

This required a separate Framework resource profile, a proper AArch64 Image header to keep the DTB outside the larger BSS, fallible heap-backed descriptor tables, atomic fixed-address private-anonymous relocation for the linker's CFI shadow, and a public immutable boot-property area read by unmodified Bionic. The memory/property gates verify permissions, failed-operation atomicity, real timed property waiting and complete resource cleanup. The native/mobile and ART-only resource limits remain unchanged.

Frontend evidence `target/art-runtime/check.I7Nqtp` passes with 19,487 Linux calls, two zero-status exits, a 26,816-page peak, 62,118 reclaimed pages and no remaining sparse pages/tables/files/threads. The disk is unchanged. The separate managed Framework gate (`check.cD5XlQ`) gets past boot-DEX loading but still fails at code-cache initialization: its request for writable/executable memory is rejected. Its failed child is completely reaped. Framework Parcel/Looper, ActivityThread and general app acceptance are not claimed; `full_android_apps` remains false.

Passed: 1,127 default workspace host tests, 393 Framework library tests, 18 input/property/UART/proof tests, host/AArch64 Framework Clippy with tracing on/off, fixed-remap memory with real EL0 read-only faults (`check.P0oA2o`), boot properties (`check.Dc708z`), default boot, mobile UI (`target/mobile-ui/check-overview.e1HRsr`), dynamic Bionic, all four pthread lifecycle modes and EOF fault containment. The existing APK/GC/JNI gate (`check.x0g68T`) also passes with all 20 threads reaped and no residual process resources. The milestone contains the individual native evidence paths.

## Packaged ART, GC and JNI update — November 6, 2026

The `managed` ART gate now executes DEX and an aligned arm64 JNI library directly from a signed, owned APK. Both command-line launches validate Java workers/monitors/interruption, 64 MiB of small-array payload turnover and live reference graphs under concurrent-copying GC, weak-reference clearing/queue delivery, JNI array mutation/native exceptions, and a real pthread attaching to the VM and calling Java. Android's classloader namespace still rejects the existing non-public system-library copy. No loose managed DEX or extracted application library is present on the positive path. Package installation, ActivityThread, app graphics and Framework services remain unimplemented in this ART profile.

The kernel supplies actual private-anonymous `MADV_DONTNEED`: release translations/frames, retain rights, then demand-zero permitted user faults and exactly validated kernel-copy faults. File/shared discard and general lazy mmap remain unsupported. `gettimeofday` now supplies Java's wall time; process/thread CPU clocks charge real scheduled execution and keep retired-worker accounting separate from the leader's own CPU time. The previous real GC crash no longer occurs under the expanded workload. See [ART Managed-0](docs/milestones/androidbox/ART_MANAGED_0.md).

Final APK evidence `target/art-runtime/check.5wW9qO` reports both process exits, all 20 threads reaped, 61,198 Linux calls, 84,563 discarded pages, 36,407 demand-zero pages, a 51,532-page peak, and zero remaining sparse pages/tables/files/waiters. Temporary disk contents are unchanged. `managed_runtime_verified` and `apk_dex_jni_verified` are true; `full_android_apps` remains false. The SDK tools verify the compiled manifest, APK v2 test signature and 16 KiB library-entry alignment; the guest still has 4 KiB pages. Host checks also verify payload hashes, absence of loose positive-path inputs, and rejection of a duplicate/tampered APK before rootfs publication.

Validation passed: 1,127 default workspace host tests, 393 ART kernel-library tests and 13 ART/UART proof-parser tests. Host and AArch64 ART Clippy, including the tracing build, pass with warnings denied. The extended native memory/CPU gate (`check.PRRWnV`) proves RSS reduction, zero refill, usercopy recovery, guards, atomic failed discard and CPU accounting across sleep/reaping. The signal gate (`check.Oc8mE6`) includes a real denied write to a discarded read-only page; all five signal-containment cases pass (`check.eMcwxs`, `check.Fz4gXK`, `check.eSWlwx`, `check.rHbdS8`, `check.ZjK8it`). Basic Java (`check.NeevA6`), dynamic Bionic (`target/bionic-dynamic/check.VILQZe`), EOF containment (`check.b1ooMD`), default kernel boot and mobile UI (`target/mobile-ui/check-overview.THlsRo`) pass. Logs and generated APK/runtime artifacts remain local under ignored `target/`.

The next integration work remains upstream Framework/ActivityThread dependencies and Binder/service bridges, followed by installation/data paths and broader API/security/performance acceptance. Missing timezone/proc-cmdline/tracing data and optional directory/affinity/niceness calls remain visible in runtime summaries. A1 and the full JNI/native-APK gate stay incomplete.

## First managed ART execution and signals update — November 6, 2026

The default ART gate now passes. Two cold launches of the unmodified Android 16 runtime execute the unchanged standard DEX fixture's collections, strings, arithmetic and caught exception, then exit normally. Both process generations and all ten runtime threads are reaped; sparse pages/tables, file descriptions and waiters return to zero. `target/art-runtime/check.X9Dk4V` records 45,988 Linux calls, 64,085 peak sparse pages, 183,086 reclaimed pages, `managed_java_verified=true` and an unchanged temporary disk. The program is a command-line DEX fixture; `full_android_apps=false` and A1/ActivityThread/Framework acceptance remain incomplete.

The ART profile now has real AArch64 signal actions, alternate stacks, queued/synchronous delivery, validated sigreturn, interrupted/restarted futex waits and signal waits. A dedicated SIGKILL slot preserves group termination when the realtime queue is full. Futex requeue preserves waiter ownership, deadlines and bitsets. Realtime reads and absolute waits share a QEMU PL031/counter anchor. ART's region bound is 1,024 while its 256 MiB sparse-page bound remains; the guest is close to that page limit. Logging buffers were separated to retain the existing kernel-stack headroom checks. ART's two-launch deadline is 90 guest seconds, and syscall tracing is now opt-in. See [ART Signals-0](docs/milestones/androidbox/ART_SIGNALS_0.md) for semantics and limits.

Validation passed: 1,126 default workspace host tests, 392 ART kernel tests, eight ART proof-parser checks plus four UART checks, and host/AArch64 ART Clippy including tracing. The signal gate (`check.fNhwQ7`) delivered and returned 30 handlers, interrupted eight waits and reaped all 24 native test threads. Five expected-failure gates pass for corrupt PSTATE (`check.TnENCU`), kernel PC (`check.j8F1gm`), malformed FPSIMD (`check.CWH77e`), protected alternate stack (`check.FAkJPc`) and group SIGKILL with a full queue (`check.huEHr0`); every case proves complete fault cleanup.

ART memory (`check.TeE6fc`) and frontend (`check.mZ21I8`) regressions pass. Dynamic Bionic normal/leader-exit/group-exit/worker-fault runs (`check.pjxdIN`, `check.A6IW2U`, `check.rwlObN`, `check.QgWQr0`) and EOF containment (`check.DUOb6J`) pass. During this update, static Bionic (`target/bionic/check.DzV0QZ`), raw Linux ABI (`target/linux-abi/check.W8zN6I`), native boot and mobile UI (`target/mobile-ui/check-overview.EYXGnB`) also passed. Generated inputs, disks and logs remain ignored/local.

Missing timezone/proc-cmdline/tracing data and optional scheduler/gettimeofday calls are still reported in the Java summary. General writable runtime storage, discard/demand paging, broader GC/JNI/Java-thread stress, Binder, Framework and APK execution remain open. Earlier blocker descriptions below are historical and are superseded by this update.

## ART process and native initialization update — November 6, 2026

ART now reads its core jars, obtains real process/stack metadata and loads ICU, Java core and OpenJDK native libraries through the source Android linker's namespaces. The kernel supplies bounded `/proc/self/stat` and `/proc/self/maps` snapshots, actual CPU/memory accounting, stack guards, large file reads, read-only shared file mappings, access-pattern advice, private anonymous remapping and a bounded Android log endpoint. Extraction includes symlink-backed APEX dependencies and verifies configuration hashes. See [ART Process-0](docs/milestones/androidbox/ART_PROCESS_0.md).

Managed initialization still fails after `rt_sigaction(34, ...)` returns `ENOSYS`, with `java.io.IOException: Function not implemented`. The recorded child cleanup leaves no sparse pages, tables, file descriptions or threads. The supplied Java result has not occurred; A1, ActivityThread, Framework and general APK acceptance remain incomplete.

Validation passed: 1,121 default workspace host tests, 387 ART kernel tests, six ART proof-parser tests plus four UART tests, host/AArch64 ART Clippy, extended ART memory and frontend gates, raw/static/dynamic Bionic regression gates, all four pthread lifecycle modes, EOF containment, native boot and mobile UI. Local evidence includes `target/art-runtime/check.EXkPn7` (memory), `check.tV60g7` (help), and `check.N55rbZ` (managed failure). The APK example's required feature declaration was also corrected and checked.

## ART frontend and memory update — November 6, 2026

The separate `art-runtime` profile loads the installed Android 16 `dalvikvm64`, `libart.so` and required shared libraries without modifying them. ART's own help/parser completes in two distinct process generations, both exiting zero with no remaining sparse pages/tables, file descriptions or thread resources. An owned native gate also validates 64 MiB below 4 GiB, protection and hole handling, shared anonymous memory across a pthread, rejected kernel/cross-arena mappings, allocation bounds and complete reaping. The runtime source and local-only distribution boundary are frozen in [ADR 0001](docs/decisions/0001-android-runtime-baseline.md).

The real Java/DEX startup reaches ART initialization and aborts because `/proc/self/stat` is missing. This remains a failing gate with a recorded abort message and zero-resource cleanup; no Java, ActivityThread, Framework or general APK success is claimed. See [ART Frontend-0](docs/milestones/androidbox/ART_FRONTEND_0.md) and the [fixture guide](fixtures/art-runtime/README.md) for separate frontend, memory and managed modes.

Validation passed: 1,117 default workspace host tests, all 383 kernel-library tests under the ART feature (including seven VM model tests), five ART evidence-parser tests, four existing UART parser tests, ART library and complete AArch64 kernel Clippy with warnings denied, the raw Linux/static Bionic gates, all four dynamic pthread lifecycle gates, EOF fault containment, native boot, and the mobile UI gate. An altered runtime input is rejected before archive creation. The positive frontend evidence is `target/art-runtime/check.GxjRwC`; the final memory evidence is `check.vYJPbH`; the managed failure and cleanup are `check.lVxIsp`. These generated inputs/logs remain local and ignored by Git.

## Bionic pthread update — November 6, 2026

The existing dynamic profile now creates real Bionic pthreads sharing a process address space and file table, with separate kernel stacks, TIDs, TLS, signal masks, and clear-TID state. Futex waits/wakes/bitsets, monotonic deadlines, sleeping, yielding, join, and detach execute through the scheduler. Native process resources remain alive until the entire thread group stops.

Four QEMU gates passed: normal synchronization with 24 total created/reaped threads, main-thread-first exit, worker-initiated group exit, and a worker fault while siblings wait. All gates verify zero surviving thread stacks/waiters and full shared-resource cleanup. The 1,117 default host tests, synchronization helper tests, dynamic-profile Clippy, previous dynamic/static/raw Linux gates, EOF containment, native boot/fault tests, and mobile UI gate passed. See [Bionic Threads-0](docs/milestones/androidbox/BIONIC_THREADS_0.md) for scope and commands.

Signal-handler delivery, advanced futex modes, writable Linux filesystems, JNI/ART, Binder, Framework, and general Android applications remain unfinished. The single-core dynamic profile has a bounded global thread pool; this is not a full pthread/Linux or Android compatibility claim.

## Android dynamic linker update — November 6, 2026

The `bionic-dynamic-runtime` profile executes an ordinary NDK PIE through unmodified Android 16 `linker64`, shared libc/libm/libdl, and a separately built plugin. Both supervised process generations verify `dlopen`/symbols/unload, ELF TLS across timer preemption, constructors/destructors, private file mapping, and POSIX descriptor operations. The immutable runtime root comes from explicitly supplied local SDK files; a tested extraction helper uses an isolated temporary AVD. No upstream binaries enter Git.

The positive QEMU gate recorded 1,014 Linux calls, four bad-address checks, two zero-status exits, and zero remaining sparse page/table owners or file descriptions. An intentional read beyond file EOF is contained and also releases every child resource. The default 1,114 workspace host tests, predecessor static Bionic/raw Linux gates, native kernel boot and EL0 fault containment, mobile UI gate, and dynamic-profile Clippy with warnings denied passed. Nineteen Linux-feature helper tests and four UART parser tests passed; missing/corrupt root archives reject boot before userspace. See [Bionic Dynamic-0](docs/milestones/androidbox/BIONIC_DYNAMIC_0.md) for reproducible commands, frozen input hashes, detailed limits, and remaining syscall gaps.

Native dynamic linking works in this separate profile; thread support is described in the later update above. Signal delivery, writable Linux filesystems, JNI/APK native libraries, ART, Binder, Framework, and general Android applications still require implementation.

## Real static Bionic update — November 6, 2026

The `bionic-runtime` profile now boots an ordinary C program using NDK r27b/API 35 CRT and Bionic libraries without modifying them. Two process generations verify constructors, ELF TLS/errno across preemption, Scudo allocation through 2 MiB, stdio, atexit, and destructors. The kernel adds validated static metadata, saved thread pointers, private sparse anonymous memory, per-process standard streams and tagged-pointer control, and consumed-once host entropy. All anonymous page/table owners are reclaimed after exit.

The gate passes with 220 Linux calls, 12 bad-address results, and explicit `ENOSYS` for missing optional startup interfaces. The 1,104 default workspace tests, original native-entry gate, default kernel boot, mobile UI acceptance gate, four UART proof-parser checks, and Bionic Clippy check passed. Missing entropy rejects boot. See [Bionic Static-0](docs/milestones/androidbox/BIONIC_STATIC_0.md) for exact limits, syscall gaps, reproduction, and local artifact provenance.

This static profile provides real native Bionic execution. Dynamic linking and bounded runtime files are covered by the separate update above; threads/signals, a general writable filesystem ABI, JNI, ART, Binder, Framework, and general APK execution remain open.

## Native arm64 entry update — November 6, 2026

The isolated ABI 70 `linux-abi-runtime` profile loads and executes an NDK-compiled static arm64 ELF in a separate EL0 address space. It supplies a Linux `argc`/`argv`/`envp`/auxv stack, validates mapped program headers, routes Linux syscall numbers by kernel-owned process identity, and implements a small console/time/identity/exit subset. Two successive native processes verify fresh data/BSS, normal exit/reaping, and zero inherited native handles. Live-process accounting includes the new image type, preventing a scheduling-dependent snapshot panic.

The QEMU gate validates 52 Linux calls, eight unsupported calls, two rejected private SVCs, ten invalid-address results, bounded short writes, and an unchanged temporary-disk base. The default workspace's 1,096 host tests, 36 Linux-feature ABI tests, four Linux stack/time tests, default kernel boot, and mobile UI QEMU gate passed. See [native entry scope and reproduction](docs/milestones/androidbox/LINUX_ARM64_ENTRY.md).

The probe supplies its own startup code and does not link Bionic. Dynamic linking, TLS, ART, JNI, Binder, and general APK execution remain unimplemented in this profile; this is a foundation for their integration rather than an Android compatibility milestone completion.

## Interactive demo update — November 6, 2026

`scripts/run-mobile-ui.sh` provides an offline interactive demo, `--tour` for a guided walkthrough that leaves Home open, and `--headless` for a finite smoke check. It uses a temporary disk overlay and the checked-in Resources-1 APK without requiring an SDK. Build outputs are isolated from the pure-mobile gate; each session retains separate logs, screenshots, and a success summary. Startup and QMP failures are bounded and clean up only the runner's child process.

The guided QEMU run verified Calculator addition through a pixel comparison with the independently entered expected value, divide-by-zero recovery, shared theme/accent/accessibility changes, Activity/resource loading, a DEX callback, and return to Home. The AndroidBox result card now leaves room below its second text row instead of drawing its border through the result. The default workspace host suite also passes after correcting two compositor regression tests that incorrectly assumed mobile dimensions while running with the default 320x480 scanout. These tests continue to validate disjoint damage and cursor composition in both screen profiles.

See [the demo guide](docs/DEMO.md) for commands, controls, evidence, and limits. This update retains session-local settings, temporary storage, and bounded Android compatibility.

Validation for this update: 1,089 default-workspace host tests, 264 mobile UI host tests, 16 mobile compositor tests, 10 demo/QMP host checks, the mobile UI runtime gate, the AndroidBox Resources-1 QEMU gate, and the headless tour passed. Negative runs verified early QEMU exit and bounded startup timeout. The temporary disk's base image still matched the deterministic fixture after the tour. Evidence remains under ignored `target/`, including `usability-*.log` and each gate's session directory.

## Platform baseline

Bndroid has a custom Rust AArch64 kernel for QEMU virt, capability-oriented handles and objects, memory protection, channels/events, supervised processes, storage and package recovery paths, graphics, input, and application-data services. It remains a non-Linux research prototype with bounded Android compatibility.

## Mobile UI and appearance

- 720x1600, 20:9 scanout with a 360x800 design grid at 2x raster scale.
- Grouped Settings, a functional Display subpage, dark/accent/software-dimming controls, and explicit unavailable backend states.
- Shared Ocean/Violet dynamic color, semantic spacing/radii/elevation, bounded shadows, and contrast checks across Shell and projected Android UI.
- An Accessibility subpage with two semantic text sizes and high contrast, synchronized through SurfaceServer-owned UiAppearance state. Dynamic text respects fixed layout bounds through measurement and ellipsis.
- Settings renderer decomposition avoids its original EL0 stack-guard overflow; pure mobile UI retains its guarded four-page stack.

See [Settings/Display evidence](docs/milestones/ui/SETTINGS_DISPLAY_UI.md).

## Session-owned interactions

Overview supports one recent identity, upward dragging, rebound, and authorized dismissal: 32-pixel gesture start, 8-pixel quantization, and a 224-pixel removal threshold. Compatible icons bind to validated session/package-generation/APK-digest state. The top 120 pixels retain Quick Settings gesture priority, with pixel-exact restoration on close. These paths do not implement process killing, background tasks, thumbnails, or persistent history.

The lock-screen boot notification shares the shade's session and swipe controller: 8-pixel quantization, exact rebound below 160 pixels, and SurfaceServer-authorized dismissal at 160 pixels. Tapping does not navigate or unlock. There is no general notification posting, push, background delivery, sound, vibration, or persistence service.

SurfaceServer owns PL031 minute-clock refresh. It waits to the next minute boundary, rereads the clock, and increments ClockChanged only when the visible minute changes. Recorded QEMU evidence captured 09:41 to 09:42 with matching Launcher/App revisions and 122,336 pixels of damage across two clock regions. Clients have no RTC authority; timezone/DST, NTP, secure time, and physical/battery-backed RTC support are not established.

## Graphics transactions

Mobile and bounded DEX0 profiles provide two mapped backings per Launcher/App producer, with RW producer and RO SurfaceServer mappings. A 64-byte BufferPresent v6 transaction carries exact slots, Present/Discard, and up to two canonical non-overlapping damage regions, retaining v5 decoding. Page transitions use depth-two asynchronous one-ahead scheduling.

Copied AndroidBox layers share region validation and compositor publication. Compact regional producer rendering, separate written/presented baselines, and cached system chrome avoid full-layer transfers for supported changes. Dynamic text/button updates use at most two actual control rectangles; structure, identity, geometry, overflow, or region-cap violations require Full. Ownership, generation, and source XRGB validation remain enforced.

The recorded September 9 ABI 69 callbacks copied 322,048 and 310,528 bytes, with zero system-chrome writes, versus the 4,608,000-byte full-copy baseline. Kernel copy counters and the verifier distinguish byte volume from call count and reject forged or missing evidence. See [the complete graphics summary](docs/milestones/ui/MOBILE_MAPPED_BUFFERQUEUE.md).

The shared software frame clock supplies nominal 50 Hz grants from a 100 Hz divided timer. No measured FPS, hardware VSync, GPU throughput, or input-latency claim follows from that rate.

## AndroidBox

ABI 69 supports controlled SDK/D8/AAPT2 fixtures with fixed-and-weighted horizontal Buttons, exact positive integer dp dimensions, per-side spacing, dynamic StringBuilder text, retained Activity fields/state, verified icons, and bounded manifest/package catalogs. APK identity and admission remain strict through worker execution, scene transfer, and rendering.

[Layout Mixed-19](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_MIXED_19.md) records two real APKs, independent worker recovery, callbacks, icons, and source-free disk recovery. This is A0 in the roadmap, not general Android application compatibility.

## Validation entry points

Run host tests with the host target explicitly because `.cargo/config.toml` defaults to `aarch64-unknown-none`:

```sh
HOST_TARGET="$(rustc -vV | sed -n 's/^host: //p')"
cargo test --offline --target "$HOST_TARGET" --lib -p bndr-abi -p bndr-androidbox -p bndr-ui
cargo test --offline --target "$HOST_TARGET" --lib -p bndr-ui --features androidbox-layout-mixed19
./scripts/check-mobile-ui-runtime.sh
./scripts/check-androidbox-layout-mixed19.sh
```

The last gate requires the local SDK/JDK fixture prerequisites. Build and test logs stay under ignored `target/`. Full ART/Bionic/Binder/JNI/Framework integration, hardware drivers, product security services, and physical-phone readiness remain future work.
