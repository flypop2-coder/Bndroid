# Android APK compatibility matrix

December 15, 2026 · Android 16 · ARM64 · one Framework build

Each row describes an observed workflow. A successful first frame by itself
does not establish that a workflow works. The SDK columns are the manifest's
minimum and target API levels. All rows used the same Android 16 Framework.
They do not establish support for four different Android releases.

The December 15 Rust build regression `suite.xt96tg0r` completed all eight
workflows in one invocation, with 86 screenshots. Each row below ran
on the custom kernel, with separate temporary storage. The optional
Android SDK device is tracked in a [separate report](ANDROID_SDK.md).

| Application | Run | Checked |
| --- | --- | --- |
| SDK Paint | `check.WLnBAI` | Canvas, touch and stroke |
| Notes | `check.iLC2OR` | Reading and writing revisions, multilingual input and search |
| Counter | `check.ed5Svp` | Native library, nested screens and returning results |
| SDK Clock | `check.SQF3o0` | Tab navigation and stopwatch |
| OpenCalc | `check.sh8aGC` | Four steps and the visible result 42 |
| Shared bill | `check.g7HNLE` | Feature splits, arithmetic, saving and restoring |
| Contact card | `check.AwQvJY` | Fourteen steps with a temporary contact |
| SDK Contacts | `check.oqjZCf` | Contacts and Organize tabs |

The earlier runs `suite.cc1kjai7`, `suite.yww5v1xz`, `suite.81f6vztn`, `suite.cvibg23y` and `suite.96vh_5um` also
passed all eight workflows. The Rust userspace run `suite.zeym005k` produced the same eight
successful workflows before the launcher migration. A separate MuPDF
check (`check.IrKipo`) opened the local illustrated PDF and turned pages.

The [Rust navigation test](../../../user/android-runtime/README.md#run-and-verify)
verified thirteen steps with one reused Activity and three recreated
standard Activities (`check.Oe6eJ9` and SDK `run.ZA1YPk`). The
sixteen-step reorder flow (`check.BNQo7c` and SDK `run.n8ELQZ`)
brought three stopped windows forward, moved the root and returned to
the original Photo. The 14-step singleTask run (`check.dw3n7s` and
SDK `run.vcbIxN`) delivered six new Intents to the original Library,
including two package actions. Additional Rust runs checked Gallery
(`check.jECf6X`), paired clipboard and file transfer (`check.wUYMkz`),
Korean gesture controls (`check.zEYiAV`), notifications (`check.KrJmLF`),
the picker (`check.ak0OuQ`), TextPad writeback (`check.jamd0a`),
MuPDF (`check.WkxEbN`), two XAPK expansions (`check.sLHEdG`) and a
three-connection local HTTPS flow (`check.YYnlos`).

The shared Rust launcher library ran in `check.5RXF1f` on this kernel.
It exercised 61 touches, including the notification action and clear
path, stopwatch and countdown return, unit reversal, world-clock selection
and icon customization. A Korean gesture run (`check.ZH40ao`) and the
two-APK transfer session (`check.i1NvMX`) used the same library.

An earlier set of runs checked [Gallery](#photo-album), image delivery to
Notes (`check.rBjcAf`), ten switches between two tasks (`check.AOekgE`),
notification actions (`check.daag14`), the picker (`check.z1VhMc`), Korean
gestures (`check.uSkr6T`) and TextPad writeback (`check.Xt8viU`).
These activities are independent of the eight-workflow suite.


## External application startup

Each row uses the APK published with the linked release. Its SHA-256
matched the release asset digest and the local SDK verified its APK
signature. These are separate, disposable, offline English-language
sessions. This table records reaching the application screen and
exiting the guest cleanly. Workflow coverage is reported separately.

| Application | Minimum / target API | AndroidBox | SDK device | First screen |
| --- | --- | --- | --- | --- |
| [CalcYou 5.3](https://github.com/you-apps/CalcYou/releases/tag/v5.3) | 23 / 35 | `check.xzoZ4D` | `run.M5NPbz` | Calculator keypad |
| [Clock 1.6.0](https://github.com/FossifyOrg/Clock/releases/tag/1.6.0) | 26 / 36 | `check.BkK8Km` | `run.2GieLX` | Clock, live time and tabs |
| [Calendar 1.12.2](https://github.com/FossifyOrg/Calendar/releases/tag/1.12.2) | 26 / 36 | `check.TLj3lz` | `run.sYaWw9` | Current month |
| [Notes 1.7.0](https://github.com/FossifyOrg/Notes/releases/tag/1.7.0) | 26 / 36 | `check.8pXHgX` | `run.PfPJhq` | Editor and keyboard |
| [Liddle Puzzles 1.1.9](https://github.com/mikeliddle/LiddlePuzzles/releases/tag/v1.1.9) | 29 / 36 | `check.Zx3XRY` | `run.9Jg2Mf` | Puzzle list |
| [Sudoku You 3.1.0](https://github.com/Galaxy-rio/SudokuYou/releases/tag/v3.1.0) | 30 / 37 | `check.ucRynv` | `run.ovo1an` | New game tutorial |

Clock, Calendar and Notes forwarded their splash Activities to their
declared singleTask main screens. CalcYou released its last observer
after Activity destruction, with the process still alive. AndroidBox
`check.Zqh1tW`, `check.QBwHAt` and `check.0AbQNd` preserve the failures
that prompted the fixes.

### Larger applications and permission boundaries

These additional releases were checked using the same release digest
and signature procedure. Entries that stop on a permission request are
incomplete. No permissions were granted during these startup checks.

| Release | Minimum / target | AndroidBox | SDK device | Observation |
| --- | --- | --- | --- | --- |
| [Markor 2026.10.0](https://github.com/gsantner/markor/releases/tag/v2026.10.0) | 21 / 35 | `check.gswQw4` | `run.e60fJQ` | Files page, welcome activity and parent restored during shutdown. Explicit entry `net.gsantner.markor.activity.MainActivity` |
| [File Manager 1.6.5](https://github.com/FossifyOrg/File-Manager/releases/tag/1.6.5) | 26 / 36 | `check.mQ5V0w` | `run.Qel0ef` | Startup dialog, total and free volume space queried on AndroidBox |
| [Phone 1.11.1](https://github.com/FossifyOrg/Phone/releases/tag/1.11.1) | 26 / 36 | `check.cImD7w` | `run.q81aOX` | Empty contact page on AndroidBox. SDK awaits a permission decision |
| [KOReader 2026.07.1](https://github.com/koreader/koreader/releases/tag/v2026.07.1) | 18 / 30 | `check.idYwBX` | `run.bTsele` | Both show the storage access prompt. No book was opened in this check |
| [Voice Recorder 1.7.5](https://github.com/FossifyOrg/Voice-Recorder/releases/tag/1.7.5) | 26 / 36 | `check.7mFEQn` | `run.AtzTKp` | AndroidBox closes before first draw on denial. SDK waits for a decision |
| [Camera 1.5.0](https://github.com/FossifyOrg/Camera/releases/tag/1.5.0) | 29 / 36 | `check.n2Bc5n` | `run.yx3KbD` | SoundPool registration and empty sensor list on AndroidBox. Closes before first draw on denial. SDK waits for a decision |

[The Bndroid hardware app](CHENFENG.md) has a separate, owned AVD
exercise. Its successful checks do not establish Fossify hardware access.

## Reproducible external APK interactions

`--exercise` selects an offline portrait workflow using the package,
[release SHA-256 and expanded launcher name](../../../tools/bndroid/src/exercise/pins.rs).
It fails closed for unlisted builds. Supply the original, single APK
from the release linked here or in the startup tables. The SDK option
runs the same scenario in a new AVD. Neither route targets a USB device.
These checks use English text and a 720 × 1600 screen. Local names in
the examples are arbitrary.

```sh
./Bndroid.command --apk /path/to/Calendar.apk --capture --exercise
./Bndroid.command --android --apk /path/to/Calendar.apk --capture --exercise
./Bndroid.command --apk /path/to/Clock.apk --capture --exercise --notifications
./Bndroid.command --apk /path/to/Markor.apk --component net.gsantner.markor.activity.MainActivity --capture --exercise
./Bndroid.command --apk /path/to/OrganicMaps.apk --component app.organicmaps.DownloadResourcesActivity --capture --exercise
```

| Original APK | AndroidBox | SDK device | Verified action |
| --- | --- | --- | --- |
| CalcYou 5.3 | `check.3rWkMX` | `run.GAmbKU` | Enter 6 × 7, evaluate, erase twice, enter 42 and compare the display |
| Calendar 1.12.2 | `check.vC1Y9y` | `run.4U4p6F` | Visit adjacent months and restore the original grid twice |
| Notes 1.7.0 | `check.FKbCdD` | `run.weWT8r` | Type `bndroid`, append ` 2026` and verify that the prefix remains |
| Liddle Puzzles 1.1.9 | `check.7vV9yF` | `run.IRNekS` | New easy Sudoku, select a blank cell, fill it and undo |
| Sudoku You 3.1.0 | `check.Y6wC30` | `run.DcAaFs` | Dismiss the tutorial, create an easy board, fill a blank and undo |
| Markor 2026.10.0 | `check.XXSvEQ` | `run.hB4t4C` | Move through five onboarding screens. No file creation |
| Clock 1.6.0 | `check.YLdHMU` | `run.FeMIrK` | Enter the stopwatch, observe a changing time, pause, check for stability and return |
| [Organic Maps Web 2026.12.02-5](https://github.com/organicmaps/organicmaps/releases/tag/2026.12.02-5-android) | `check.klmZuD` | `run.szxleg` | Deny both location permissions and verify the world overview download screen. No network or map rendering in this scenario |

The Rust verifier checks each screen and the guest input and close
records. For Sudoku it discovers ten lines on each axis, inspects all
81 cells and verifies that only the chosen empty cell gained a digit
before undo. The test deliberately does not attempt to solve the puzzle.
On Clock, `--notifications` explicitly enables notifications inside the
temporary system for this exact release. The maps check accepts only
a denial. In AndroidBox the location service exposes no providers or
fixes. The package manager delivers an ordered pause, denied result
and resume. The SDK runner checks the system dialog owner, activity,
prompt and denial button, then checks the Android permission state.
A different dialog interrupts the workflow.

## Reproduce the eight workflows

Use the [local toolchain and SDK](APK_BINDING.md#running-the-profile) and
[install the pinned OpenCalc input locally](APK_PREVIEW.md#opencalc-and-local-interaction-scripts).
The SDK supplies [Paint](APK_PREVIEW.md#original-android-16-sdk-paint-demo),
[Clock](APK_PREVIEW.md#original-sdk-clock) and
[Contacts](APK_PREVIEW.md#original-sdk-contacts). The launcher builds the
four Bndroid examples from the repository.

```sh
./Bndroid.command --check
./Bndroid.command --suite --with-clock --with-opencalc --with-bill --with-address --with-contacts
```

The suite opens one app per boot and sends tablet and keyboard events.
It checks observable results, shutdown and screenshot hashes, then prints
a path to the local gallery. Its `report.json` includes the complete
install digests, entry points, locale, build, kernel, timing and gaps.
Keep the sibling capture directories with the gallery. To explore one
app interactively, run `./Bndroid.command --demo bill` and press F12 to exit.

The tables and hashes below describe the eight captures from
`suite.1h_7en0i`. Contact card v3 adds service checks on the same
screens. Its newer run is recorded separately. Counter v29 adds two
[range changes](APK_PREVIEW.md#reusing-the-foreground-activity) and two
images. Notebook v13 adds two [keyboard images](#multilingual-editor-input).
The current eight workflows produce 86 images.

## Original applications

| App and package | Version code | Min / target SDK | Verified actions | Scope |
| --- | ---: | --- | --- | --- |
| SDK Paint · `com.android.egg` | 12 | 36 / 36 | Launch PaintActivity, draw a continuous tablet stroke and check changed pixels across three regions. | Explicit public MAIN entry. Other Easter egg activities are untested. |
| SDK Google Clock 7.5 · `com.google.android.deskclock` | 76002074 | 23 / 33 | Open the clock, start the stopwatch, observe time advance, pause, reset, visit the timer keypad and return to the clock. | Foreground only. The app submitted three AppSearch batches. Play Store was unavailable. Background alarms and sound are unverified. |
| [SDK Google Contacts](APK_PREVIEW.md#original-sdk-contacts) · `com.google.android.contacts` | 3239333 | 29 / 36 | Load three fictional vCards, open 整理, return to 通讯录, search for `ada` and clear the query. Only Ada Chen matches. Open her details, read the phone and email, then go back to the list. | Temporary local provider. Calling and sending messages are unavailable. Play Store and role service unavailable in this capture. See the [later service checks](#role-and-spelling-checks). Google editing, file picker and sync remain unverified. |
| [OpenCalc 3.2.1](https://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1) · `com.darkempire78.opencalculator` | 54 | 21 / 35 | Tap 6, ×, 7 and =. Check 42 in the live preview and in the committed result. | One pinned third-party release and one [calculator flow](../../../fixtures/art-runtime/opencalc.json). |

## Repository examples

| App and package | Version code | Min / target SDK | Verified actions |
| --- | ---: | --- | --- |
| Notebook · `org.bndroid.notes` | 9 | 28 / 35 | Convert nihao to 你好, cut, paste, undo, redo, save and read two SQLite revisions. Check rollback, reopen, database integrity and denied socket access without INTERNET. Use 17 additional taps to enter and correct Latin text and digits, select 你好 by touch and dismiss the keyboard. [Search](APK_PREVIEW.md#find-a-saved-version) for `bnd` across two pages, then restore the first revision by ID. |
| Counter · `org.bndroid.counter` | 28 | 28 / 36 | Verify [private file views](APK_PREVIEW.md#private-file-mappings) from Java and JNI, load assets, update views, open the picker [by action](APK_PREVIEW.md#package-directed-activities) and class, return nested Activity results, exercise providers and services, exchange data over process-private IPv4 and IPv6 streams and reject an external destination. |
| [Bill splitter](APK_BINDING.md#install-time-feature-modules) · `org.bndroid.bill` | 2 | 28 / 34 | Open a single-device APKS with a base, two code features and a feature configuration. Split 100 three ways into 33.34, 33.33 and 33.33, then split 100.02 into three equal shares of 33.34. Save, clear, switch to two people and restore the total and original headcount. |
| [Contact card](APK_PREVIEW.md#temporary-address-book) · `org.bndroid.address` | 2 | 30 / 36 | Check rollback, add and edit a card, verify number lookup, favorite it and search. Open a [detail Activity](APK_PREVIEW.md#local-content-addresses), copy phone and email, return, cancel deletion and then confirm. Check four notifications and an empty final list. |

The bill splitter exercises the signed APKS end to end. Host inspection
of the version 1 members in a folder, APKS, XAPK and APKM produced the
same installation digest. Version 2 adds a service, provider and broadcast
receiver in two different features. See the [archive limits](APK_BINDING.md#single-device-archives)
before trying a different package.

The original gallery contains 82 images. The two contact workflows use separate
databases. The repository example starts empty and checks transactional
writes, filtered counts and notifications. The SDK app loads a small
[example file](../../../fixtures/art-runtime/contacts.vcf) before startup
and opens a record in its original UI. Neither reads the Mac address book.

## Multilingual editor input

The Android 16 guest ran Notebook v13 and v14 (min 28, target 35), each
time on a fresh temporary disk. Use the [keyboard controls](APK_PREVIEW.md#touch-keyboard)
interactively or run the touch sequence with the Chinese interface.

```sh
./Bndroid.command --demo notes --locale zh-CN --capture
```

In `check.vjfbi0` (v13) the app received bottom IME insets of 0, 524, 630,
524, 630, 524 and 0 pixels as the keyboard and candidates appeared and
disappeared. The editor confirmed `Bndroid\n42你好 B1你好日本語한글`
before the history view restored the first revision. The session recorded
42 taps and 40 hardware key presses, including editing and search.

To exercise the ordinary local APK launcher, build the same sources
without the demo capture hooks. Inspect the result and run the
[ten-step input script](../../../fixtures/art-runtime/multilingual-notes.json)
with the Korean interface.

```sh
work=$(mktemp -d)
BNDROID_ART_PROBE_DIR="$work" BNDROID_APK_NOTES=1 bash fixtures/art-runtime/build-app.sh
./Bndroid.command --inspect "$work/notes.apk"
./Bndroid.command --apk "$work/notes.apk" --locale ko-KR --capture --settle 2 \
  --flow fixtures/art-runtime/multilingual-notes.json
```

The script checks the package, launcher and installation SHA-256.
If your build produces a different digest, verify the local build and
set `install_sha256` in a private copy of the script to the inspected value.
The example targets the v14 build. In `check.WVVvaW` (v13) and `check.NNK6et`
(v14), 48 key presses and three taps entered, saved, cleared and restored
`BN 你好日本語한글きょうカード까`. The script checks the actual editor text
at each step. It never requests the touch keyboard.

## App-controlled keyboard

```sh
./Bndroid.command --demo notes --locale ja-JP --capture
./Bndroid.command --demo contacts --locale zh-CN --capture
```

<p>
  <img width="30%" src="../../assets/bndroid-input-note-search.png" alt="Japanese notebook history with an active search keyboard">
  <img width="30%" src="../../assets/bndroid-input-note-results.png" alt="Both SQLite versions after dismissing the keyboard">
  <img width="30%" src="../../assets/bndroid-input-contact-search.png" alt="Original SDK Contacts filters three fictional records to Ada Chen">
</p>

In `check.wugWV8`, opening history in Notebook v14 transferred focus to
another Activity. The app restarted input, requested the keyboard and
received 524 pixels of bottom insets. The framework recorded a completed
show request for both editors. Search dismissed the keyboard and returned
two matches. After selecting the older revision, the first Activity
reported an active editor with the keyboard hidden.

In `check.66iDnC`, the unchanged Google Contacts APK from the local SDK
requested the keyboard when opening search. Android reported the IME
inset and acknowledged the request after frame 25. The same keyboard
remained visible while typing `ada` and clearing it. The list contained
just Ada Chen during the search. Closing search cleared the inset before
frame 53. The script opened the contact, returned to the original list
and closed the session after 80 frames. Only the three fictional records
in [contacts.vcf](../../../fixtures/art-runtime/contacts.vcf) were supplied.

Both workflows use the [local input bridge](../../../user/android-preview/WindowInput.java)
on the pinned Android 16 framework. These results do not cover externally
installed IMEs, custom editors on other threads or other Android releases.

## Files and notifications

Each command uses a new temporary guest. See the [editor setup](APK_PREVIEW.md#editable-documents)
for the original, locally supplied [TextPad 1.31.4 release](https://github.com/maxistar/TextPad/releases/tag/v1.31.4).
The launcher checks both the APK hash and its signer.

~~~sh
./Bndroid.command --demo picker --locale zh-CN --capture
./Bndroid.command --demo notifications --locale zh-CN --capture
./Bndroid.command --demo textpad --locale en-US --capture
./Bndroid.command --demo edit --locale en-US --capture
~~~

| Run on December 14 | Evidence |
| --- | --- |
| Notes 15, API 35, `check.osSMdV` | Typed `abc`. Cancelled a selection and kept the draft. Selected three files in reverse order and checked the names, contents, URI modes and final text digest. The [result](../../assets/bndroid-picker-imported.png) includes the PNG. |
| Notes 15, API 35, `check.PyBvcF` | Saved three versions, replaced one [card](../../assets/bndroid-session-notifications.png), opened version 2 by broadcast action and dismissed a new notification by swiping. The same session exercised calendar navigation, a stopwatch, both wallpapers, four shell languages, dimming and display sleep. |
| TextPad 65, API 36, `check.XZqZ0z` | Typed `alpine`, used Ctrl+S and accepted the [document sheet](../../assets/bndroid-textpad-create.png). Replaced the text with `cove` and saved again. Each write was reopened and hashed. The second write truncated the old contents. |
| TextPad 65 with `--save-to`, `check.Xt8viU` | The explicitly selected host directory received a new mode 0600 file containing exactly the four bytes `cove` after a normal shutdown. |

In `check.aBHJJv` the original editor opened an existing note via its
[overflow menu](../../assets/bndroid-edit-menu.png) and a confirmed
[copy](../../assets/bndroid-edit-open.png). The copy retained the
original SHA-256 after an initial read/write permission probe. TextPad
then wrote and reopened `alpine` and `cove`. The optional export
directory received a four-byte file. The 109-byte source was unchanged.

These results cover one app, one temporary volume and explicit input
files. The Android document permissions in this session expire on exit.
The notification run covers a local broadcast action and text only.

## Main and patch expansions

The [Postcards XAPK](APK_BINDING.md#xapk-expansion-files) used a version
3 app with version 2 main data (84,552 bytes) and version 3 patch data
(217,450 bytes). The Chinese custom-kernel run `check.g0K2WM` reported
two immutable files, read both SHA-256 digests through Android storage
and rejected directory creation. It displayed the coast and restored
the lake after two verified taps. Japanese and English SDK runs
`run.9y0uogw1` and `run.8njf88z4` separately verified Android's app
directory, the copied bytes and the same two view transitions.

<p>
  <img width="28%" src="../../assets/bndroid-postcards-lake.png" alt="Postcards initial view on the custom kernel">
  <img width="28%" src="../../assets/bndroid-postcards-coast.png" alt="Postcards after selecting the patch image">
</p>

## Native PDF reader

[MuPDF mini 1.28.5a](https://f-droid.org/packages/com.artifex.mupdf.mini.app/)
(version code 270, minimum API 21, target 36) ran on the Bndroid kernel
in `check.udpw26`. The APK was 17,108,088 bytes and its extracted
arm64 library was 10,840,440 bytes. The original DocumentActivity read
a 16,496-byte PDF through the read-only provider. Its class loader loaded
`libmupdf_java.so`. Two tablet taps showed the second page and then the
first again. The first and last captures matched. This run recorded
304,784 Linux ABI calls with zero unsupported calls and zero bad addresses.
[Reproduction and limitations](APK_PREVIEW.md#native-pdf-reader).

A separate [expanded APKS run](APK_BINDING.md#configuration-apks),
`check.B1p6ye`, installed 58,791,713 bytes across four signed files.
The 370,841,600-byte archive triggered a 640 MiB capacity and 2 GiB
RAM. It restored the bill and three-person split after eleven steps.

## Photo album

On December 14 the unmodified [Gallery 1.14.3 APK](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3)
(version 52, target API 36, arm64-v8a) ran on the custom kernel.
In `check.Bo3qUp` it queried the two read-only photos through MediaStore.
The driver tapped outside the optional file-management prompt. **Show all**
replaced the folder Activity and displayed [both thumbnails](../../assets/bndroid-album-grid.png).
A tap opened the [second image](../../assets/bndroid-album-viewer.png).
An edge swipe closed the viewer and restored the grid. Editing, deleting
and broad filesystem access are outside the [album check](APK_PREVIEW.md#temporary-photo-album).

## Two resident tasks

These December 14 runs used the [paired configuration](APK_PREVIEW.md#paired-sessions)
with one QEMU boot per row. Both apps completed
the Binder lifecycle and released all ten child processes, including both
package parsers. Each session used a new temporary disk.

| Apps and version codes | Locale | Observed behavior |
| --- | --- | --- |
| Notes 15 and JNI Counter 29 | zh-CN | Copied 41, typed `alpine`, pasted 41 into Counter, incremented and copied 42. The restored draft accepted the paste and undo. |
| OpenCalc 54 and Fossify Gallery 52 | ja-JP, en-US | Switched from the calculator to the gallery's photo-access prompt and back. No photo permission or media was supplied. The English run `check.FI71lZ` also returned through Recents and switched twice along the handle. |

```sh
./Bndroid.command --demo pair --locale zh-CN --capture
./Bndroid.command --apk /path/to/OpenCalc.v3.2.1.apk \
  --pair-with /path/to/gallery-52-foss-arm64-v8a-release.apk --locale ja-JP --capture
```

In the bundled run the counter received one change callback on returning
to the foreground and a second after publishing the new count. The
[restored draft](../../assets/bndroid-pair-restored.png) remained editable.
The [pasted result](../../assets/bndroid-pair-pasted.png) and the reference
frame after undo and typing `42` had identical PNG hashes in the
clipboard run. A second round trip used **[Send to Notes](../../assets/bndroid-pair-chooser.png)**.
The manager delivered one text `ACTION_SEND` to the same resident Notes
Activity. The [editor](../../assets/bndroid-pair-shared.png) retained
`alpine42`, appended `43` on its own line and still pasted `42` from
the clipboard. In `check.jZmji1` two more trips delivered the illustrated
cards for [44](../../assets/bndroid-pair-picture.png) and
[45](../../assets/bndroid-pair-replacement.png). Both 1200×540 PNGs
opened through Android's `ContentResolver`. Notes checked that writing
and opening an unknown path failed, two readers had independent offsets
and the first URI expired. All eight switches and 22 screens passed
review. That earlier run used Home for switching.

In `check.pmq3Rb` the revised Notes and Counter run recorded **10 task
switches and 26 captures**. The two cards showed distinct icons and
previews. The gesture from one card to the other preserved the contents
of the foreground and background windows. Swiping along the bottom bar
twice also brought back the draft and the count of 42. The clipboard,
text and file checks all completed in the same boot.

<p>
  <img width="29%" src="../../assets/bndroid-pair-overview.png" alt="Counter at the center of recent apps">
  <img width="29%" src="../../assets/bndroid-pair-other-card.png" alt="Swipe to the Notes draft">
  <img width="29%" src="../../assets/bndroid-pair-restored.png" alt="Draft after switching back">
</p>

### Gallery to Notes

Run from the repository root with a local copy of Fossify Gallery.

```sh
./Bndroid.command --apk /path/to/gallery-52-foss-arm64-v8a-release.apk \
  --pair-notes --open-file docs/assets/bndroid-mobile-ui-home.png --temporary-media \
  --locale ja-JP --capture --settle 26 --send-to-notes bottom_share
```

In `check.kVe7xR` Gallery 52 opened the 360×800 test image. The
[Japanese share sheet](../../assets/bndroid-gallery-send.png) sent a
129,974-byte PNG to [Notes 15](../../assets/bndroid-gallery-received.png).
The original file path was unavailable to Notes. The copy opened through
`ContentResolver` matched the original SHA-256, and the restored Gallery
showed the same image. In a separate Korean single-app run (`check.zGQTuI`),
Gallery exported the identical bytes to a new file on the host.
These runs exercise PNG transfer. JPEG, WebP, text attachments and PDF
delivery to third-party receivers have not been tested end to end.

The two external APK SHA-256 digests were
`43b6befd1fecc686ba1611bbda18896cc26d966047e788be995def569a4510f3` and
`9fd3e3ba6843825728872cc9e7ca236450fb207c69fe7423b7aeb83dca42da67`,
respectively. These runs cover independent tasks. They do not exercise
cross-package service calls or background media playback.

## Android Home

The [Home and task check](APK_PREVIEW.md#phone-gestures) covers the
same Android process on both sides of a long upward swipe. It also
checks task ownership using the Android 16 client controller and
the manager's pause, stop and resume acknowledgements.

```sh
./Bndroid.command --demo gestures --locale zh-CN --capture
./Bndroid.command --apk /path/to/gallery-52-foss-arm64-v8a-release.apk \
  --open-file docs/assets/bndroid-mobile-ui-home.png --temporary-media \
  --locale en-US --capture --settle 26 --check-home
```

In `check.Bec12Q` the Simplified Chinese notebook kept the original
`alpine` draft through a card restore and a longer visit to Home.
The calculator received 6 and × via touch, 7 from the keyboard and =
via touch. The app was stopped during calculation. Copy, resume and
Ctrl+V produced `alpine42`. The screenshot after pasting was identical
to the one after undoing and typing 42. The run recorded 18 touches,
11 key events and 70 frames.

In `check.s8Fdee`, the English Fossify photo viewer supplied the icon in
the dock and the snapshot in Recents. The check visited Control Center,
dismissed it, opened the card, returned to Home and restored the viewer
through the app icon. It recorded six touches and 24 frames. The first
and last full 720 × 1600 guest PNGs were byte-identical, each with SHA-256
`3827c483f93a0ad846a523fe01e89ffc57b5a6311b6cb595cd29fb8f308b9d77`.
For other local APKs, use a stable screen. The general check compares
the sampled body of the two screens and allows 5% of sampled values
to change. A moving screen can fail even when Android resumed the app.

<p>
  <img width="31%" src="../../assets/bndroid-session-gallery.png" alt="Home with the installed Gallery icon">
  <img width="31%" src="../../assets/bndroid-session-recent.png" alt="Recents with the live Gallery task paused">
  <img width="31%" src="../../assets/bndroid-session-returned.png" alt="Returned to the unmodified photo viewer">
</p>

## Local Android sharing

The [share sheet](APK_PREVIEW.md#share-from-an-app) accepts implicit
Android send requests from a foreground app. The automated commands below
confirm the export. Run them with public test content and a fresh directory.

```sh
work="$(mktemp -d)"
./Bndroid.command --demo notes --locale ko-KR --share-text 'Bndroid 你好 日本語 한글' \
  --capture --share-out "$work" --share-action share
printf '%s' 'Bndroid 你好 日本語 한글' | cmp - "$work"/*.txt

./Bndroid.command --apk /path/to/gallery-52-foss-arm64-v8a-release.apk \
  --open-file docs/assets/bndroid-mobile-ui-home.png --temporary-media \
  --locale zh-CN --capture --settle 26 --share-out "$work" --share-action bottom_share
cmp docs/assets/bndroid-mobile-ui-home.png "$work"/*.png
```

<p>
  <img width="29%" src="../../assets/bndroid-share-text.png" alt="Korean share sheet with multilingual plain text">
  <img width="29%" src="../../assets/bndroid-share-confirmed.png" alt="Copy confirmed and file queued before shutdown">
  <img width="29%" src="../../assets/bndroid-share-gallery.png" alt="Chinese share sheet in the original Fossify photo viewer">
</p>

In `check.Y1GRQi` the Korean notebook shared its 31-byte draft, copied
the same string through Android's clipboard service, queued UTF-8 export
and dismissed the sheet. All four taps had distinct guest frame receipts.
In `check.dsNMPu` the original Fossify build identified below queried
persisted URI permissions twice. Its Android chooser shared the read-only
content URI. The exported PNG matched all 129,974 input bytes, with
SHA-256 `8e9bff2e2ff5961a5dcd4e817ed902d36bcf7470333188bfba65c9bc7034743d`.
Both runs used new temporary volumes. The screenshots show session-local
operations. The host writes the file only after a verified exit.

## Read-only PNG and task restoration

[Fossify Gallery 1.14.3](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3)
(version 52, arm64-v8a, min API 26, target 36) opened a single PNG in
`org.fossify.gallery.activities.PhotoActivity` on Android 16. The tested
FOSS APK has SHA-256
`9fd3e3ba6843825728872cc9e7ca236450fb207c69fe7423b7aeb83dca42da67`.
Its signer digest was
`affdb124d3f4720c2f98dbca9eacba0514fba4306e20a2786c861c3c0d6ff292`.
Supply the original APK locally. The repository does not include it.

```sh
./Bndroid.command --apk /path/to/gallery-52-foss-arm64-v8a-release.apk \
  --open-file docs/assets/bndroid-mobile-ui-home.png --temporary-media \
  --locale zh-CN --capture --settle 26
```

In `check.iMkI60` the viewer opened the read-only URI, drew seven frames
and exited through Android's lifecycle. The 720×1100 RGB24 region at
(0, 160) in the screenshot matched the same region in the input exactly.
Both had SHA-256
`bfa52bc9967285b6379b9517871865d14e7b8076e73395925fac4f702a361218`.
That comparison excludes the viewer's toolbars. The app requested
media access without the opt-in. Video, hardware TextureView rendering,
editing and a general MediaStore are outside this result.

The [gesture check](APK_PREVIEW.md#phone-gestures) uses a separate
notebook session. The [resumed draft](../../assets/bndroid-android-resumed.png)
is still unsaved. The [file check](APK_PREVIEW.md#open-a-read-only-file)
imports the repository's sample through a content URI and verifies a
save, clear and read-back via SQLite. These checks are separate from the
eight-workflow suite above.

## Launching with data

These [additional captures](APK_PREVIEW.md#open-an-app-with-a-request)
use Android 16 and a fresh temporary disk for each launch. They run
separately from the eight-app suite.

| Request | App and workflow | Evidence |
| --- | --- | --- |
| SEND | Notebook v10 receives Chinese text via EXTRA_TEXT. Save the draft, clear the editor and restore the SQLite revision. | `check.skHY58` · four screens, three taps and three text checks |
| VIEW | Google Contacts 3239333 opens a typed content URI in QuickContactActivity. | `check.mGZ8id` · three imported cards, one entity record, name, number and email regions matching the reviewed detail view |
| SEARCH | The same signed Contacts APK opens PeopleActivity with the query `ada`. | `check.pU0LRE` · the search box contains the query and the only visible result is Ada Chen |

The two Contacts captures use the same unmodified SDK APK and temporary
provider. The direct launches require no injected taps or keystrokes to
reach the result. The VIEW check compares the three label regions with
the independently reviewed list-to-detail capture. The SEARCH result was
reviewed visually. The built-in `--demo directory --search ada --capture`
shortcut in `check.kDl9SU` produced the same PNG digest as the local APK command. Neither workflow covers calls, messaging, account
sync or Play services. Generic entry checks establish Intent delivery. Each app's
behavior after delivery needs its own verification.

## Foreground Activity reuse

The [Counter v29 capture](APK_PREVIEW.md#reusing-the-foreground-activity)
in `check.nUqyBT` used install digest prefix `0aaf09abbe00`. The
Android 16 guest took 119.1 seconds and saved 13 images. The manager
delivered two new Intents without opening a child. The first changed
all three increment previews and the second restored their original
labels. The host compared each label area and verified both results
through the Details page and root. The guest made 337,421 Linux calls
with zero unsupported calls and zero bad addresses.

The same manager build (`0c98a9c6b77c`) ran the original SDK Contacts
in `check.eUXXTS`. The manager reassembled three parts totaling
1,148,456 bytes. Switching tabs, searching for Ada, clearing the
query, opening details and returning to the list produced nine images
in 172.7 seconds. The large kernel SHA-256 was
`535aa09c293d6f00b314cd6213ab983d5f1eb04ca5f17ff5eb449dfe2bc8e046`.
All 76 workers exited. The Play Store and XR flags were unavailable.

The offline review `suite.rd57g7x2` includes these two launches and
six earlier captures. They are Paint (`check.qQICoH`), temporary
Notebook (`check.gP4Iy2`), Clock (`check.AhtCyE`), OpenCalc
(`check.7BFXLc`), Bill splitter (`check.Gc0SFU`) and Contact card
(`check.vqGLQ5`). The 84 images span four app manager builds and five
kernel binaries. Each gallery card identifies the manager digest and
links to the original run.

## Saving across boots

These five additional ARM64 HVF captures cover two applications on
five fresh disks. The four [profile launches](APK_PREVIEW.md#reproduce-a-cold-restart)
used kernel `b23d99ca27bc8974aa709947a7c2e0ea82b6718ebb58c7cd157b066f5302fe77`.
The temporary launch used `b438ec5334ab4b17fa4023b41d9552c0fcc734ad10351ada330e432951d82264`.
All used the launch policy recorded in the role and spelling checks below.

| Application | Run | Install SHA-256 prefix | Action | Screens | Guest seconds |
| --- | --- | --- | --- | ---: | ---: |
| Notebook v9 | check.5BLr9W | 2391a80790f7 | Type 15 characters and save two revisions | 5 | 51.2 |
| Notebook v9 | check.YTas3X | 2391a80790f7 | Open the saved database and navigate both revisions | 3 | 49.3 |
| Notebook v9 | check.gP4Iy2 | d1b05a8f1d54 | Run the temporary input, clipboard, SQLite and search workflow | 20 | 91.0 |
| OpenCalc 3.2.1 | check.7BFXLc | 43b6befd1fec | Calculate 6 × 7 and exit | 5 | 64.7 |
| OpenCalc 3.2.1 | check.MdCe5g | 43b6befd1fec | Open history and verify 42 with one tap | 2 | 77.8 |

The first Notebook save was 17,349 bytes. The first OpenCalc save was
1,788 bytes. In each pair, the second guest imported the exact SHA-256
and generation exported by the first. Neither second launch typed
text. The temporary capture used its own instrumented Notebook build
and opened no profile. All 116 worker threads were reaped. The five
runs recorded 228 frames and 1,554,133 Linux calls, with zero unsupported
calls or bad addresses. The phone image still lacks the XR factory flags.

## Role and spelling checks

Two additional boots checked the [role and spelling services](../../../user/android-runtime/manager/README.md#roles-and-spelling).
Both retained the same SDK, Framework and factory flags as the captures
above. The new launch policy SHA-256 is
`691f909e1741bd25395bc745185b975f48b3036f4fcc288898617efedab666d3`.

| Application | Local run | Install SHA-256 prefix | Screens | Guest seconds |
| --- | --- | --- | ---: | ---: |
| Contact card v3 | check.vqGLQ5 | 3ff49162a011 | 15 | 116.3 |
| Google Contacts 3239333 | check.wh7sei | 2b0d72b6af32 | 9 | 222.6 |

Contact card verified both dialer role queries and the absence of
enabled spell checkers. Its editors also requested the current subtype
five times. All 14 taps passed. The original Contacts app checked role
membership once and looked up the default SMS package three times in
the detail workflow. There was no registered SMS app. Both launches
completed without missing role or text services or unsupported calls
to these interfaces. The Play Store dependency in Contacts remains.

The refreshed gallery `suite.kfyoey8p` uses these two captures and
the six earlier non-contact workflows. The 82 images span three kernel
binaries and two launch policies. The new 320 MiB kernel SHA-256 is
`db1bdfe2b1fa1ad247aee3988efa1ef80b26054a630367f2328bbe014d3fef2e`.
The new 352 MiB kernel SHA-256 is
`4d25c3bbfad9bf1edf6802c07c4565afc590b578722a5b3b96d38066a4a1f537`.

## Default network callbacks and explicit HTTPS sockets

[Message board](APK_PREVIEW.md#local-message-board) v4 in
`check.OszEGK` queried the [virtual Android network](APK_BINDING.md#virtual-android-network)
through Android 16 ConnectivityManager. Both actions registered and
released a default listener. The main Looper received availability,
capabilities, link properties and unblocked status in order. Modern
and legacy lookups agreed on a connected, metered test network.
The app confirmed that neither INTERNET nor VALIDATED was advertised.
It resolved both host names and matched them to the two /32 routes.

The POST used the default URL connection. The read action used
Network.openConnection on the Network from the second callback.
The kernel recorded explicit selection of network 100 on sockets 23
and 28 before the GET and its cross-host redirect. The servers reported
200, 302 and 200 over TLS 1.3. TrafficStats and both sides of the
bridge agreed on 2,576 bytes sent and 5,284 received. Three screens
captured the initial state, receipt and final text. This checks a
fixed pair of local services on a single virtual link.

## HTTPS redirect and Android traffic counts

[Message board](APK_PREVIEW.md#local-message-board) v3
(`org.bndroid.relay`, min SDK 30, target 36) completed a POST, GET
and automatic cross-host redirect with HttpsURLConnection in
`check.Dp2i0Q`. The two local services checked the SNI name and Host
header. The second returned the stored UTF-8 text for the receipt
issued by the first.
All three connections negotiated TLS 1.3. AndroidCAStore contained
143 roots. The demo trusted a separate ephemeral issuer for both names.

| Service | HTTP results | Android bytes sent | Android bytes received |
| --- | --- | ---: | ---: |
| board.bndroid.test | POST 200, GET 302 | 1,759 | 3,017 |
| read.bndroid.test | GET 200 | 817 | 2,267 |
| TrafficStats, kernel and host totals | 3 connections closed | 2,576 | 5,284 |

These counts belong to this capture. TLS framing and receipts can
vary between runs. The guest rejected both lookups for an unlisted
name. This run used only IPv4 services on the Mac.

## HTTPS on a temporary server

[Message board](APK_PREVIEW.md#local-message-board) v2
(`org.bndroid.relay`, min SDK 30, target 36) used Android's
HttpsURLConnection with [a pinned host name](APK_BINDING.md#host-names-and-https).
In `check.SSNlsk` the service negotiated TLS 1.3 for both POST and GET.
Android reported TLS_AES_256_GCM_SHA384. The signed APK trusted its
own temporary issuer only for board.bndroid.test. AndroidCAStore
separately enumerated all 143 factory roots. The kernel recorded
two permitted lookups and rejected two lookups for another name.
The screenshot and service records agreed on the receipt and UTF-8
message. This verifies a local TLS exchange and system store discovery.
Public CA validation against a remote server remains untested.

## Earlier local HTTP outside the suite

[Message board](APK_PREVIEW.md#local-message-board) v1
(`org.bndroid.relay`, min SDK 30, target 36) used Android's
HttpURLConnection over [one explicit TCP mapping](APK_BINDING.md#one-tcp-service).
Two tablet taps sent a UTF-8 message and read it back. The capture
checked a fresh server receipt, the returned text, three screenshots
and matching guest and host byte counts. The test used a temporary
HTTP server on 127.0.0.1. It did not exercise public Internet services,
DNS or TLS.

## Additional packaging check

A localized build of Notebook v7 exercised [indexed APKS selection](APK_BINDING.md#indexed-apks)
outside the suite. The English and Chinese installation sets each matched
the three files chosen by bundletool 1.18.1 from twelve APKs. The English
guest (check.xivix0) displayed the selected language and showed Cleared
after tapping Clear. Chinese selection was checked on the host. See the
[recorded results](../../../IMPLEMENTATION_STATUS.md#indexed-apks-device-selection--december-13-2026).

## Earlier observations outside the suite

These earlier runs used the same Framework. With the default permission
profile, Contacts could not get past its permission request. The working
SDK demo explicitly enables an isolated address book. Calendar still
requires an unavailable service. Run `./Bndroid.command --history` to
compare sessions with the same package, entry point and permission profile.

| App and package | Version code | Min / target SDK | Observed blocker |
| --- | ---: | --- | --- |
| Contacts, default permissions · `com.google.android.contacts` | 3239333 | 29 / 36 | PeopleActivity transferred control to RequestPermissionsActivity. The app found no requestable permissions and closed before drawing its first frame. |
| Calendar · `com.google.android.calendar` | 2017693769 | 26 / 36 | The first screen required Google Play services. Although the process completed its lifecycle check, calendar interaction was blocked. |

## Environment and evidence

The guest used QEMU with HVF on Apple Silicon, one virtual CPU, 1 GiB
of RAM and a software-rendered 720 × 1600 display at 320 dpi. Each
application used an independent temporary disk with an 8 MiB writable
storage overlay. The default suite discards app files on exit. Local capture files
survive. The eight suite guests have no external network or Google Play services.
[Loopback connections](APK_BINDING.md#process-private-loopback) stay
inside one authorized process. The suite does not establish general
IME, GPU, audio, background execution or physical-device support.

| Identity | Recorded value |
| --- | --- |
| SDK fingerprint | `google/sdk_gphone64_arm64/emu64a:16/BP41.250916.009.A1/14246511:user/release-keys` |
| Framework SHA-256 | `d034b45d297fd6a113ed320ba39362e92acd93dcab2f9e49f14ce5cb2ebcd1d4` |
| [Factory flag tables](APK_BINDING.md#factory-feature-flags) SHA-256 | `9aeb9f4e1bd5cccdc479db02336f3341c18a0a644ecee8bded8f42aec344388e` |
| 320 MiB archive kernel SHA-256 | `f447a1bb06b0e6098ce0e4f6ebf0b544d4367d2fefe3c8580301ab71d3198795` |
| 352 MiB archive kernel SHA-256 | `828d9446ea6c807c75581eca95fcd93fd80c526ab908b52cce300c0cecdb7090` |
| Launch policy SHA-256 | `5e51eb45c9beba48a3750820159299c4afe11f2de3764b95e29253ae72b00bbe` |

The guest selects the [archive capacity](APK_BINDING.md#configuration-apks)
from its actual read-only image size. Google Contacts uses the larger
image. All use a 1 MiB initial user stack and a verified 40 MiB ART heap
ceiling for display sessions. The eight APKs ran in separate boots
with the same Android 16 Framework and factory flags. Before APK parsing,
Android read back the same 45 samples from 2,722 factory defaults on
each boot. All eight runs logged that the phone image lacks the
`android.xr` flag package. XR functionality is outside these workflows.
A rerun creates new directories.
APKs, disk images, screenshots and guest logs stay local.

| Application | Local run | Install SHA-256 prefix | Locale | Screens | Guest seconds |
| --- | --- | --- | --- | ---: | ---: |
| Paint | check.qQICoH | c1a8d15e2ccd | en-US | 2 | 42.0 |
| Notebook | check.3rnVpJ | ddcf76514a50 | en-US | 20 | 87.8 |
| Counter | check.y7NiNl | 6c82b43c07ac | en-US | 11 | 139.9 |
| Clock | check.AhtCyE | 2aba6cf39d51 | zh-CN | 8 | 98.5 |
| OpenCalc | check.KeRoWt | 43b6befd1fec | zh-CN | 5 | 61.9 |
| Bill splitter | check.Gc0SFU | 1313f2d1f165 | zh-CN | 12 | 66.9 |
| Contact card | check.dDEOD0 | d033b021ceaf | zh-CN | 15 | 88.1 |
| Google Contacts | check.IS89zI | 2b0d72b6af32 | zh-CN | 9 | 125.1 |
