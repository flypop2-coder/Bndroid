# Android APK compatibility matrix

December 13, 2026 · Android 16 · ARM64 · one guest build

Each row describes an observed workflow. A successful first frame by itself
does not establish that a workflow works. The SDK columns are the manifest's
minimum and target API levels. All rows used the same Android 16 Framework.
They do not establish support for four different Android releases.

## Reproduce the six workflows

Use the [local toolchain and SDK](APK_BINDING.md#running-the-profile) and
[install the pinned OpenCalc input locally](APK_PREVIEW.md#opencalc-and-local-interaction-scripts).
The SDK supplies [Paint](APK_PREVIEW.md#original-android-16-sdk-paint-demo)
and [Clock](APK_PREVIEW.md#original-sdk-clock). The launcher builds the
three Bndroid examples from the repository.

```sh
./Bndroid.command --check
./Bndroid.command --suite --with-clock --with-opencalc --with-bill
```

The suite opens one app per boot and sends tablet and keyboard events.
It checks observable results, shutdown and screenshot hashes, then prints
a path to the local gallery. Its `report.json` includes the complete
install digests, entry points, locale, build, kernel, timing and gaps.
Keep the sibling capture directories with the gallery. To explore one
app interactively, run `./Bndroid.command --demo bill` and press F12 to exit.

## Original applications

| App and package | Version code | Min / target SDK | Verified actions | Scope |
| --- | ---: | --- | --- | --- |
| SDK Paint · `com.android.egg` | 12 | 36 / 36 | Launch PaintActivity, draw a continuous tablet stroke and check changed pixels across three regions. | Explicit public MAIN entry. Other Easter egg activities are untested. |
| SDK Google Clock 7.5 · `com.google.android.deskclock` | 76002074 | 23 / 33 | Open the clock, start the stopwatch, observe time advance, pause, reset, visit the timer keypad and return to the clock. | Foreground only. Play Store and AppSearch were unavailable. Background alarms and sound are unverified. |
| [OpenCalc 3.2.1](https://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1) · `com.darkempire78.opencalculator` | 54 | 21 / 35 | Tap 6, ×, 7 and =. Check 42 in the live preview and in the committed result. | One pinned third-party release and one [calculator flow](../../../fixtures/art-runtime/opencalc.json). |

## Repository examples

| App and package | Version code | Min / target SDK | Verified actions |
| --- | ---: | --- | --- |
| Notebook · `org.bndroid.notes` | 8 | 28 / 35 | Convert nihao to 你好, cut, paste, undo, redo, save and read two SQLite revisions. Check rollback, reopen, database integrity and denied socket access without INTERNET. Use 17 additional taps to enter and correct Latin text and digits, select 你好 by touch and dismiss the keyboard. |
| Counter · `org.bndroid.counter` | 27 | 28 / 36 | Load JNI and assets, update views, open the picker [by action](APK_PREVIEW.md#package-directed-activities) and class, return nested Activity results, exercise providers and services, exchange data over process-private IPv4 and IPv6 streams and reject an external destination. |
| [Bill splitter](APK_BINDING.md#install-time-feature-modules) · `org.bndroid.bill` | 2 | 28 / 34 | Open a single-device APKS with a base, two code features and a feature configuration. Split 100 three ways into 33.34, 33.33 and 33.33, then split 100.02 into three equal shares of 33.34. Save, clear, switch to two people and restore the total and original headcount. |

The bill splitter exercises the signed APKS end to end. Host inspection
of the version 1 members in a folder, APKS, XAPK and APKM produced the
same installation digest. Version 2 adds a service, provider and broadcast
receiver in two different features. The new bill actions and the
[Notebook keyboard](APK_PREVIEW.md#touch-keyboard) add four screenshots
each, bringing the gallery to 55 screens. See [supported archive limits](APK_BINDING.md#single-device-archives)
before trying a different package.

## Additional packaging check

A localized build of Notebook v7 exercised [indexed APKS selection](APK_BINDING.md#indexed-apks)
outside the suite. The English and Chinese installation sets each matched
the three files chosen by bundletool 1.18.1 from twelve APKs. The English
guest (check.xivix0) displayed the selected language and showed Cleared
after tapping Clear. Chinese selection was checked on the host. See the
[recorded results](../../../IMPLEMENTATION_STATUS.md#indexed-apks-device-selection--december-13-2026).

## Earlier observations outside the suite

These two SDK apps used the same Framework on earlier Bndroid kernel
revisions. Neither counts as a working application. To see blocked
sessions alongside successful launches, run `./Bndroid.command --history`.

| App and package | Version code | Min / target SDK | Observed blocker |
| --- | ---: | --- | --- |
| Contacts · `com.google.android.contacts` | 3239333 | 29 / 36 | PeopleActivity transferred control to RequestPermissionsActivity. The app found no requestable permissions and closed before drawing its first frame. |
| Calendar · `com.google.android.calendar` | 2017693769 | 26 / 36 | The first screen required Google Play services. Although the process completed its lifecycle check, calendar interaction was blocked. |

## Environment and evidence

The guest used QEMU with HVF on Apple Silicon, one virtual CPU, 1 GiB
of RAM and a software-rendered 720 × 1600 display at 320 dpi. Each
application used an independent temporary disk with an 8 MiB writable
storage overlay. The app loses its data on exit. Local capture files
survive. The guest has no external network or Google Play services.
[Loopback connections](APK_BINDING.md#process-private-loopback) stay
inside one authorized process. The suite does not establish general
IME, GPU, audio, background execution or physical-device support.

| Identity | Recorded value |
| --- | --- |
| SDK fingerprint | `google/sdk_gphone64_arm64/emu64a:16/BP41.250916.009.A1/14246511:user/release-keys` |
| Framework SHA-256 | `d034b45d297fd6a113ed320ba39362e92acd93dcab2f9e49f14ce5cb2ebcd1d4` |
| Kernel SHA-256 | `9888567d26394a6bb2fbb861993b4a9fd002d342db3f25a42912621ac445b595` |
| Launch policy SHA-256 | `271fb1581795313664ddfaeb1a9c60897f2aa472dba4aceb17fc9571479afd9a` |

Paint, Clock and OpenCalc come from the six-app suite at commit
`f19f5bf`. Offline review combines these with newer sessions for
Notebook v8, Counter v27 and the version 2 bill splitter. The kernel and Framework
match across all six runs. The user-space adapters evolved between runs.
A rerun creates new directories.
APKs, disk images, screenshots and guest logs stay local.

| Application | Local run | Install SHA-256 prefix | Locale | Screens | Guest seconds |
| --- | --- | --- | --- | ---: | ---: |
| Paint | check.xEBDZu | c1a8d15e2ccd | en-US | 2 | 67.0 |
| Notebook | check.DRlRey | 011bb9338297 | en-US | 17 | 86.3 |
| Counter | check.r5wyHr | fd9427dc900a | en-US | 11 | 124.6 |
| Clock | check.So3oN8 | 2aba6cf39d51 | zh-CN | 8 | 158.4 |
| OpenCalc | check.wvKyOH | 43b6befd1fec | zh-CN | 5 | 74.5 |
| Bill splitter | check.8lcrdW | 1313f2d1f165 | zh-CN | 12 | 64.2 |
