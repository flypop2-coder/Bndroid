# Bndroid OS

Bndroid OS is an experimental Rust-first operating system that aims to reimplement the Android mobile experience on a non-Linux foundation. Its long-term goal is to become an alternative to Android while running Android applications through AndroidBox.

The repository contains a custom AArch64 kernel, supervised services, storage and UI subsystems, and AndroidBox: a bounded compatibility layer for verified APK ingestion, resource parsing, DEX interpretation, Activity projection, and lifecycle recovery.

The current system is a QEMU research prototype. General-purpose APK compatibility, a complete Android runtime, and production support for physical phones remain future work.

## 小米 Civi 4 Pro 手机预览

[国行机型说明和功能验证](docs/milestones/androidbox/CHENFENG.md) ·
[Android 16 模拟器](docs/milestones/androidbox/ANDROID_SDK.md)

~~~sh
./Bndroid.command --demo hardware --locale zh-CN
./Bndroid.command --device-kit
./Bndroid.command --device-check
~~~

The first command launches a disposable Android SDK phone with Bndroid's
Camera2 app, dial pad, voice recorder and one-shot location page. Add
`--capture` for a simulated hardware check. The second command builds
locally signed Android 15+ ARM64 applications. The third reads an authorized
USB handset's hardware declarations. None of these commands flashes a phone.
The Civi 4 Pro test confirmed installation and launch on stock firmware.
Hardware operations were exercised separately on the SDK emulator.

## Start a temporary phone

On an Apple Silicon Mac with the [required local SDK](docs/milestones/androidbox/ANDROID_SDK.md#run),
double-click [Bndroid-Android.command](Bndroid-Android.command). This
launches Bndroid Home on Android 16 with Notes, Split, a four-language
keyboard, two virtual cameras and two sample photos. The launcher can also install four
[optional local demo APKs](docs/milestones/androidbox/ANDROID_SDK.md#one-click-demo).
No APK download or account is required to try the built-in apps.
Wait for the terminal to report that the desktop is ready.

Pull down below the time for **Notification Center** or below the battery
for **Control Center**. Open a saved Notes reminder or swipe it left to
dismiss it. The very top edge opens Android notifications. Hold empty space for
**Customize** and try translucent icons, the glass tint slider, large
icons, live widgets or reduced motion. Tap **Timer** in Control Center
to start a countdown, compare eight world clocks or convert units.
[See the controls](docs/milestones/androidbox/ANDROID_SDK.md#desktop).

Swipe up on the wallpaper for the app library, or down from the middle
to search in English, Simplified Chinese, Japanese or Korean. Long-press
an app for its shortcuts and pinning. Choose **Edit Home Screen** on a
pinned app. Drag by the icon to reorder, or hold at an edge to turn
the page. Tap **Done** to return to normal use. Open Notes and save
a draft to try **History** and **Import** from the icon. To navigate,
swipe in from either edge for Back, and swipe up and hold from the bottom
for Recents. Close the emulator to **erase the temporary session**.

~~~sh
./Bndroid.command --demo phone --locale zh-CN
./Bndroid.command --android --apk /path/to/trusted.apk --locale en-US
~~~

While the Android SDK device is running, drop more trusted APKs into
its Terminal window and press Enter. Type `apps` to see what you can
open. Use `file 1 "/path/to/report.pdf"` to open a read-only copy in
app 1 or `send 0 A note for tomorrow` to send text to Notes. You can
also use `share 0 "trip.txt" "beach.jpg"` to send a group of attachments. `open 0` brings Notes forward,
`home` shows the desktop and `wide` or `tall` turns the phone. [Running device controls](docs/milestones/androidbox/ANDROID_SDK.md#install-while-running)
also work with split packages.

<p>
  <img width="23%" src="docs/assets/bndroid-sdk-prism.png" alt="Prism wallpaper with live Calendar and Clock">
  <img width="23%" src="docs/assets/bndroid-sdk-controls.png" alt="Home control center">
  <img width="23%" src="docs/assets/bndroid-sdk-groups.png" alt="Grouped app library">
  <img width="23%" src="docs/assets/bndroid-sdk-center.png" alt="Notification Center on the Cove wallpaper">
</p>

## Rust system components

The [Android userspace guide](user/android-runtime/README.md) maps each
process to its owners and reproducible checks. The kernel, Init, package
preparer, application manager, display broker and runtime service are Rust.
Android applications and instrumentation run on the installed Android
Framework. The two Android launchers share [Rust rules](crates/bndr-handset/src)
for gestures, pagination, drag previews, animation, countdowns, preferences and conversions.
The AndroidBox library also uses Rust to rank matches and resolve taps.
The [Rust host tools](tools/bndroid/README.md) handle both desktop
shortcuts and the 35-option, four-language menu, select and verify packages,
build the launcher APKs and own the temporary Android device. The
[SDK route](tools/bndroid/src/phone) also handles input, exports,
gestures, capture and reports directly in Rust. It uses the SDK and JDK.
[Rust boot tools](tools/bndroid/src/boot) select public NDK libraries,
validate the factory flag tables and compile the Bionic property area
and AndroidBox launch profiles.
The [native ABI checks](fixtures/README.md) and APK JNI libraries also use Rust.
The [guest image builder](tools/bndroid/src/rootfs) verifies runtime inputs
and assembles the Bionic and ART images in Rust. The custom guest still
uses Python and shell for APK scenario files, QEMU control and reports.
For the custom kernel, the pinned toolchain includes both
`aarch64-unknown-none` and `aarch64-linux-android`.

## Choose a runtime

| Launch | Runtime | Best for |
| --- | --- | --- |
| `./Bndroid.command --apk /path/to/app.apk` | Custom AArch64 kernel in QEMU | [AndroidBox and Framework compatibility](docs/milestones/androidbox/APK_PREVIEW.md) |
| `./Bndroid.command --android` | Bndroid Home on a temporary Android 16 SDK device | [Installed apps and system services](docs/milestones/androidbox/ANDROID_SDK.md) |
| `./Bndroid.command --demo desktop` | Offline Bndroid desktop | [Standalone phone interface](docs/DEMO.md) |

For the SDK device, choose **30** and press Enter for Home or drop a
trusted local APK at the prompt. Drop several APKs together to launch
the first with the rest installed. The shortcut also accepts paths
directly and enables the four-language keyboard.

```sh
./Bndroid-Android.command /path/to/app.apk /path/to/companion.apk
./Bndroid.command --android --locale zh-CN --bndroid-keyboard
./Bndroid.command --android --apk /path/to/app.apk --install /path/to/companion.apk
./Bndroid.command --android --locale en-US --capture --check-home
```

Try the [virtual cameras](docs/milestones/androidbox/ANDROID_SDK.md#camera)
with `./Bndroid-Android.command --demo camera`. For a local
[video](docs/milestones/androidbox/ANDROID_SDK.md#video) use
`./Bndroid-Android.command /path/to/player.apk --open-file /path/to/movie.mp4`.
The SDK launcher can pass one read-only file up to 1 GiB to an external app.

To [open a document and save a copy](docs/milestones/androidbox/ANDROID_SDK.md#open-and-share),
try this sample in Notes. Tap Share, choose **Save to Mac** and confirm
the preview. Wait for the success message before closing Android.

~~~sh
mkdir -p .bndroid/exports
./Bndroid-Android.command --open-file fixtures/art-runtime/notes/weekend.txt --share-out .bndroid/exports
~~~

The SDK device uses Android's own package and task managers, system
settings and notification shade. The desktop includes an app library,
search, wallpapers, four languages and a dock. Applications live on a
temporary disk. Close the emulator to finish. Installation starts with
Wi-Fi and mobile data disabled unless `--online` is requested. The
[device guide](docs/milestones/androidbox/ANDROID_SDK.md) covers
requirements, data handling, capture records and unsupported cases.
The default `--apk` path stays on the custom kernel. Each runtime has
its own report.

<p>
  <img width="23%" src="docs/assets/bndroid-sdk-home.png" alt="Bndroid Home with four installed apps, Notes and the Files dock">
  <img width="23%" src="docs/assets/bndroid-sdk-library.png" alt="Android app library and search">
  <img width="23%" src="docs/assets/bndroid-sdk-coast.png" alt="Installed apps over the cove wallpaper">
  <img width="23%" src="docs/assets/bndroid-sdk-overview.png" alt="Android Recents with the active Notes task">
</p>

## Try the phone interface

<p>
  <img width="23%" src="docs/assets/bndroid-prism-lock.png" alt="Prism lock screen">
  <img width="23%" src="docs/assets/bndroid-prism-rust.png" alt="Rust Home with launcher shortcuts and dock">
  <img width="23%" src="docs/assets/bndroid-prism-shade.png" alt="Control center, alerts and language selection">
  <img width="23%" src="docs/assets/bndroid-android-overview.png" alt="Android task card with an unsaved note">
</p>

Open [Bndroid.command](Bndroid.command) and choose **21** for the
[mobile desktop](docs/DEMO.md) or **22** for the
[Android gesture demo](docs/milestones/androidbox/APK_PREVIEW.md#phone-gestures).
Each boots its own temporary disk in QEMU. The images above are guest screenshots.

```sh
./Bndroid.command --demo desktop
./Bndroid.command --demo gestures
```

Swipe up to unlock the desktop. Pull down from the top to adjust the
display. Drag inward from the left edge to go back, or swipe up a short
distance from the bottom bar to see the recent app. The offline desktop
includes a bounded AndroidBox example. Full Framework sessions launch
separately with the local Android SDK. In the interactive Android
window, swipe up a little from the bottom edge for Recents or farther
for Home. Tap the app icon in the dock to resume the same Activity.
Add `--capture` to either command to run a guided check without a window.

<p>
  <img width="28%" src="docs/assets/bndroid-session-home.png" alt="Android Home with the live date, clock, wallpaper and language tools">
  <img width="28%" src="docs/assets/bndroid-session-calculator.png" alt="Calculator with a product copied to the session clipboard">
  <img width="28%" src="docs/assets/bndroid-session-pasted.png" alt="The original notebook draft after pasting the result">
</p>

On AndroidBox, pull down from the right corner for Control Center.
Pull from the left for notifications. Tap a running countdown on Home
to return to the timer. Swipe down in the middle for search, or up from
the wallpaper to see installed tasks and local tools. Type `wor` and
press Enter to open World Clock without changing the parked draft.
Use `./Bndroid.command --demo notifications --capture --locale zh-CN`
to record the complete sequence.

<p>
  <img width="23%" src="docs/assets/bndroid-session-countdown-home.png" alt="Live one-minute countdown on AndroidBox Home">
  <img width="23%" src="docs/assets/bndroid-session-tinted.png" alt="Tinted icons with the customization panel">
  <img width="23%" src="docs/assets/bndroid-session-london.png" alt="London local time and day">
  <img width="23%" src="docs/assets/bndroid-session-reverse.png" alt="Seven miles converted to kilometres">
</p>

In option **22**, type a draft, go Home and use the calculator.
Tap **Copy**, swipe in from a side, open the notebook in the dock and
press **Ctrl+V**. The dock has one installed Android application and
local tools. See the [gesture guide](docs/milestones/androidbox/APK_PREVIEW.md#phone-gestures)
for controls and the [APK checks](docs/milestones/androidbox/APK_MATRIX.md#android-home)
for reproducible examples.

<p>
  <img width="23%" src="docs/assets/bndroid-glass-pair.png" alt="Notes and Counter on AndroidBox Home">
  <img width="23%" src="docs/assets/bndroid-glass-overview.png" alt="AndroidBox recent tasks">
  <img width="23%" src="docs/assets/bndroid-glass-shade.png" alt="AndroidBox controls with a live notification">
  <img width="23%" src="docs/assets/bndroid-glass-rest.png" alt="Rest in Korean over the coast">
</p>

Swipe down from the top to change brightness, choose Prism, Alpine
or Cove and switch the shell language. Tap the date for a
calendar or the time for a stopwatch. The [wallpaper and icon notes](docs/milestones/androidbox/ANDROID_ARTWORK.md)
describe the original artwork and how app icons reach the display.

<p>
  <img width="23%" src="docs/assets/bndroid-session-walls.png" alt="Select mountain or coast wallpaper">
  <img width="23%" src="docs/assets/bndroid-session-coast.png" alt="Full screen aerial beach wallpaper">
  <img width="23%" src="docs/assets/bndroid-session-month.png" alt="Monthly calendar">
  <img width="23%" src="docs/assets/bndroid-session-notifications.png" alt="Control Center with a live save notification">
</p>

## Open and edit documents

Choose **26** to try the [Android file picker](docs/milestones/androidbox/APK_PREVIEW.md#file-picker).
The Notes example opens selected text and a picture while preserving your
draft. Option **27** enables [in-guest notifications](docs/milestones/androidbox/APK_PREVIEW.md#notifications).
Save a revision and pull down to see it.

For a third-party editor, put the official [TextPad 1.31.4 APK](https://github.com/maxistar/TextPad/releases/tag/v1.31.4)
in `.bndroid/demos/`. Choose **28** to edit a new document. Press Ctrl+S
to save. Use `--demo edit` for an existing text file. Choose **Open** in
the ⋮ menu, select the document and save the edited copy. The original
stays untouched. Files stay on a temporary disk unless you select an existing
output folder with [`--save-to`](docs/milestones/androidbox/APK_PREVIEW.md#editable-documents).

```sh
./Bndroid.command --demo picker --locale zh-CN
./Bndroid.command --demo notifications --locale ko-KR
./Bndroid.command --demo textpad --locale en-US
./Bndroid.command --demo edit --locale zh-CN
./Bndroid.command --demo textpad --edit-copy /path/to/source.txt --save-to /path/to/output
```

<p>
  <img width="23%" src="docs/assets/bndroid-picker-chosen.png" alt="Three read-only files selected">
  <img width="23%" src="docs/assets/bndroid-picker-imported.png" alt="Text and picture in Notes">
  <img width="23%" src="docs/assets/bndroid-textpad-create.png" alt="Create a new file from the original TextPad editor">
  <img width="23%" src="docs/assets/bndroid-textpad-saved.png" alt="Updated file in TextPad">
</p>

## Read an illustrated PDF

[Menu 32](docs/milestones/androidbox/APK_PREVIEW.md#native-pdf-reader)
opens [Field notes](output/pdf/field-notes.pdf) in MuPDF mini. Put
the [F-Droid build](https://f-droid.org/packages/com.artifex.mupdf.mini.app/)
`com.artifex.mupdf.mini.app_270.apk` in `.bndroid/demos/`. Tap the
right side to turn the page and the left side to return.

~~~sh
./Bndroid.command --demo reader
./Bndroid-Android.command --demo reader --locale ja-JP
~~~

<p>
  <img width="27%" src="docs/assets/bndroid-reader-lake.png" alt="MuPDF mini rendering Alpine lake on the Bndroid kernel">
  <img width="27%" src="docs/assets/bndroid-reader-cove.png" alt="MuPDF mini on the second page, Pacific cove">
</p>

## Run an XAPK with expansion files

Choose **35** to build the four-language **Postcards** sample locally.
Tap the picture or either place name to change landscapes. The signed app
opens its two [Android expansion files](docs/milestones/androidbox/APK_BINDING.md#xapk-expansion-files)
through `getObbDir()`. Both commands use a fresh temporary device.

~~~sh
./Bndroid.command --demo postcards --locale zh-CN
./Bndroid-Android.command --demo postcards --locale ja-JP
~~~

<p>
  <img width="27%" src="docs/assets/bndroid-postcards-lake.png" alt="Chinese Postcards reading the main expansion on the Bndroid kernel">
  <img width="27%" src="docs/assets/bndroid-postcards-coast.png" alt="Selected coastal view supplied by the patch file">
</p>

To run your own trusted package, use `./Bndroid.command --apk /path/to/example.xapk`
or `./Bndroid-Android.command /path/to/example.xapk`. APK signatures
cover the installed APKs only. Obtain the OBB data from a trusted source.

## Exercise a published Android app

Run a [supported release](docs/milestones/androidbox/APK_MATRIX.md#reproducible-external-apk-interactions)
in an offline temporary system. The Rust runner checks the APK digest
and launcher before sending input. Both commands record screen changes.
On a Sudoku board they locate a blank cell, enter a digit, undo it and
check all 81 cells. Supply your own copy of the exact release.

```sh
./Bndroid.command --apk /path/to/SudokuYou-v3.1.0.apk --exercise --capture
./Bndroid.command --android --apk /path/to/SudokuYou-v3.1.0.apk --exercise --capture
```

## Browse a temporary album

Choose **29** with [Fossify Gallery 1.14.3](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3)
in `.bndroid/demos/gallery-52-foss-arm64-v8a-release.apk`. Tap above the
optional file-management dialog, select **Show all** and open a thumbnail.
Swipe inward from the edge to return. The demo uses the two wallpapers.
To try a trusted APK with your own files, select each [photo](docs/milestones/androidbox/APK_PREVIEW.md#temporary-photo-album)
individually. This shares the entire photo, including embedded metadata.

```sh
./Bndroid.command --demo album --locale zh-CN --capture
./Bndroid.command --apk /path/to/gallery.apk --photo /path/to/a.jpg --photo /path/to/b.png
```

<p>
  <img width="28%" src="docs/assets/bndroid-album-grid.png" alt="Fossify Gallery displaying the two wallpapers from MediaStore">
  <img width="28%" src="docs/assets/bndroid-album-viewer.png" alt="Coastal wallpaper opened in the Gallery viewer">
</p>

## Switch between two Android apps

Choose **25** or run one of these commands on a machine with the local Android SDK.

```sh
./Bndroid.command --demo pair --locale zh-CN
./Bndroid.command --demo pair --locale ja-JP --capture
./Bndroid.command --apk /path/to/first.apk --pair-with /path/to/second.apk
./Bndroid.command --apk /path/to/app.apk --pair-notes
```

<p>
  <img width="28%" src="docs/assets/bndroid-pair-home.png" alt="Notes parked on Home with a card for Counter">
  <img width="28%" src="docs/assets/bndroid-pair-second.png" alt="Android Counter showing 42 with a successful clipboard copy">
  <img width="28%" src="docs/assets/bndroid-pair-pasted.png" alt="The unsaved note with 42 pasted from Counter">
</p>

In Notes type `41`, press **Ctrl+A** and **Ctrl+C**, then swipe from
the bottom edge to the middle and tap the Counter card. Tap **Paste**,
**Add one** and **Copy**. Return to Notes through Home and press
**Ctrl+A** and **Ctrl+V** to replace 41 with 42. Both tasks remain
resident. The foreground task can read copied text inside this guest.
Swipe sideways along the bottom bar to switch directly between apps.
For a preview, swipe up a short distance, scroll sideways and tap the
card. Use mutually trusted APKs. F12 ends the session. The [paired session guide](docs/milestones/androidbox/APK_PREVIEW.md#paired-sessions)
covers resource limits, supported inputs and the automated round trip.

You can also tap **Share** in Counter, then **Send to Notes**. Android
delivers the number directly to the open note. The new line leaves the
clipboard and the rest of the draft intact. See the [receiver requirements](docs/milestones/androidbox/APK_PREVIEW.md#share-text-directly).

<p>
  <img width="28%" src="docs/assets/bndroid-pair-chooser.png" alt="Android share sheet offering the running Notes app">
  <img width="28%" src="docs/assets/bndroid-pair-shared.png" alt="Notes with 43 received on a new line below the original draft">
</p>

**Share as image** creates a landscape card with the current number.
Choose **Send to Notes** to preview it below the draft. Tap the image
to dismiss it. Saving the note saves only the text.
Use `--pair-notes` to run your own APK alongside Notes. The
[paired file guide](docs/milestones/androidbox/APK_PREVIEW.md#share-a-file)
shows how to share a photo from Gallery.

<p>
  <img width="28%" src="docs/assets/bndroid-pair-card-sheet.png" alt="Image share sheet with a thumbnail of the landscape card">
  <img width="28%" src="docs/assets/bndroid-pair-picture.png" alt="Notes displaying the card for 44 below the intact draft">
  <img width="28%" src="docs/assets/bndroid-pair-replacement.png" alt="The same draft with its preview updated to 45">
</p>

## Choose a language

Choose **23** in the launcher, or pass a language tag to a single session.

| Language | Tag |
| --- | --- |
| English | `en-US` |
| 简体中文 | `zh-CN` |
| 日本語 | `ja-JP` |
| 한국어 | `ko-KR` |

```sh
./Bndroid.command --demo desktop --locale zh-CN
./Bndroid.command --demo gestures --locale ja-JP
./Bndroid.command --demo notes --locale ko-KR
./Bndroid.command --apk /path/to/app.apks --locale en-US
```

<p>
  <img width="23%" src="docs/assets/bndroid-alpine-control-center.png" alt="English Control Center">
  <img width="23%" src="docs/assets/bndroid-language-display.png" alt="Chinese Display settings">
  <img width="23%" src="docs/assets/bndroid-language-ja.png" alt="Japanese Android task switcher">
  <img width="23%" src="docs/assets/bndroid-language-ko.png" alt="Korean Notes with a Chinese document">
</p>

Pull down the desktop shade or open Settings → Display to change languages
without restarting. Android sessions use the language selected at launch.
The selection also drives language split matching for indexed APKS archives.
Apps use their own translations and Android fallback resources. The detailed
terminal guide and diagnostic messages are primarily in Chinese.

### Type in an Android app

Tap an ordinary text field or press **F3**. The row above the keys lets you
choose an input method independently of the interface language.

| Keyboard | Physical shortcut | Try this |
| --- | --- | --- |
| ABC | Press the active mode shortcut again | Type English directly |
| 拼音 | F2 | Type `nihao` and select 1 for 你好 |
| 日本語 | F4 | Type `nihongo` and select 3 for 日本語 |
| 한국어 | F5 | Type `gksrmf` for 한글 |

Japanese input offers hiragana, katakana and a small offline word list.
Korean uses the two-set layout. See [keyboard controls](docs/milestones/androidbox/APK_PREVIEW.md#touch-keyboard)
for editing and input restrictions.

<p>
  <img width="23%" src="docs/assets/bndroid-input-pinyin.png" alt="Choosing 你好 with the touch keyboard">
  <img width="23%" src="docs/assets/bndroid-input-kana.png" alt="Japanese romaji with hiragana, katakana and kanji candidates">
  <img width="23%" src="docs/assets/bndroid-input-hangul.png" alt="Korean two-set keyboard in the same Android editor">
  <img width="23%" src="docs/assets/bndroid-input-restored.png" alt="Korean interface after restoring a note in four languages">
</p>

[Reproduce the touch and physical keyboard runs](docs/milestones/androidbox/APK_MATRIX.md#multilingual-editor-input)
on temporary disks with the included notebook. See how
[Notebook and the original SDK Contacts app](docs/milestones/androidbox/APK_MATRIX.md#app-controlled-keyboard)
open the keyboard when entering search and dismiss it when leaving.

## Run Android apps

On a Mac with the [required local SDK and build tools](docs/milestones/androidbox/APK_BINDING.md#running-the-profile),
double-click [Bndroid.command](Bndroid.command) for the launcher.
Choose 18 to open Ada Chen directly in the original SDK Google Contacts app,
14 to browse three fictional contacts,
2 to write notes and [search saved versions](docs/milestones/androidbox/APK_PREVIEW.md#find-a-saved-version),
12 to edit a card and copy fields from its [details](docs/milestones/androidbox/APK_PREVIEW.md#local-content-addresses),
11 to split a bill or 4 to run a trusted local APK. Each guest uses a fresh
temporary disk. F12 ends a session. Choose 15 for a [saved notebook](docs/milestones/androidbox/APK_PREVIEW.md#keep-files-between-launches)
or 16 to keep a trusted APK's files on this Mac. These options store
unencrypted files locally after a verified exit. Options 2 and 4 stay
temporary. Choose 17 to send a message from an Android app to a
[temporary HTTPS server](docs/milestones/androidbox/APK_PREVIEW.md#local-message-board)
on the Mac, follow a redirect to a second service and see the app's byte counts.

Choose 19 to open a text file as a notebook draft, or 20 to
[open a file in a trusted APK](docs/milestones/androidbox/APK_PREVIEW.md#open-a-read-only-file).
The guest gets a read-only snapshot of the chosen file, up to 8 MiB.

Choose **24** to [share a note](docs/milestones/androidbox/APK_PREVIEW.md#share-from-an-app).
Select an existing folder, type some text, tap the share icon, then tap
**Save to Mac**. Press F12 and wait for the terminal to confirm the export.
The share sheet also lets you copy text within Android. For a trusted
local APK, enable the same one-file export with `--share-out DIR`. This
option uses a temporary volume and supports one file up to 6 MiB.
The app and the share sheet run in the same process.

The [APK guide](docs/milestones/androidbox/APK_PREVIEW.md#demo-launcher)
covers keyboard input, original SDK apps, capture and troubleshooting.
See the [APK compatibility matrix](docs/milestones/androidbox/APK_MATRIX.md)
for tested versions, the eight-app suite, the separate HTTPS demo and known limitations.

```sh
./Bndroid.command --check
./Bndroid.command --demo directory --search ada
./Bndroid.command --demo contact-card --capture
./Bndroid.command --demo notes --share-text '周六去图书馆，带上借书证。' --capture
./Bndroid.command --demo bill
./Bndroid.command --demo relay --capture
./Bndroid.command --demo notes --profile default
./Bndroid.command --demo notes --open-file fixtures/art-runtime/notes/example.txt --capture
./Bndroid.command --inspect /path/to/application.apk
./Bndroid.command --apk /path/to/application.apk
```

The next run after an upgrade may extend the local SDK cache with
[Android 16 feature flags](docs/milestones/androidbox/APK_BINDING.md#factory-feature-flags).
It uses the installed SDK image and local extraction tools.

An [indexed APKS](docs/milestones/androidbox/APK_BINDING.md#indexed-apks)
can select its APKs for Android 16, arm64-v8a, 320 dpi and the requested
language. Try `./Bndroid.command --inspect /path/to/app.apks --locale zh-CN`.
For a [folder or archive without an index](docs/milestones/androidbox/APK_BINDING.md#single-device-archives),
supply one matching set of APKs. These guest
sessions have no external network by default. A trusted app declaring
INTERNET can use [up to 16 explicit TCP mappings](docs/milestones/androidbox/APK_BINDING.md#multiple-services).
Use `--tcp api.example.com:443` for a service you control, replacing
the example with its actual host name. This looks up the name on the Mac
and fixes the destination for that boot. Repeat `--tcp` for each service,
including cross-host redirects. Google Play services are unavailable.
Only an explicit profile keeps app files across boots. The mobile shell below
is a separate demonstration.

## Current scope

- A custom kernel targeting QEMU `virt` AArch64, with capability-based handles, VMOs, channels, events, and supervised processes.
- Storage, package, graphics, input, and application-data services with recovery tests.
- A 20:9 mobile shell with grouped Settings, Display and Accessibility pages, shared dynamic colors, semantic text sizes, and high-contrast appearance.
- Session-local Overview gestures, verified package icons, lock-screen notification dismissal, and SurfaceServer-owned minute-clock updates.
- Mapped double buffering for the mobile and bounded DEX0 previews; up to two damage regions in the 64-byte mobile `BufferPresent` v6 transaction.
- Region-based rendering and copying for layered AndroidBox, with separate written/presented caches, system-chrome reuse, and measured copy-volume checks.
- ABI 69 fixed-and-weighted horizontal layouts for controlled Android SDK/D8/AAPT2 APK fixtures.
- An isolated ABI 70 native-entry profile for NDK-compiled arm64 ELF programs, with a Linux startup stack, a small syscall subset, and supervised process cleanup.
- Static native Bionic startup with ELF TLS, Scudo allocation, stdio, constructors/destructors, and sparse private memory on the custom kernel.
- Unmodified Android dynamic linker and shared Bionic execution, with plugin loading, ELF TLS, immutable runtime files, private file mappings, and exit cleanup.
- [Copy-on-write file mappings](docs/milestones/androidbox/APK_PREVIEW.md#private-file-mappings) for Java FileChannel and native clients, including files passed between processes by Binder.
- Real Bionic pthreads with shared process memory/files, private TLS, futex waits, joins/detach, and thread-group exit/fault cleanup.
- Unmodified ART interpreter execution of a standard DEX program, with two Java startup/exit cycles and complete process/thread cleanup.
- Process/VM snapshots, stack guards, anonymous remapping, read-only shared runtime files, and real linker namespaces advance ART through ICU/core native-library initialization.
- AArch64 signal handlers and safe return, alternate stacks, interrupted waits, futex requeue and RTC-backed realtime clocks in the isolated ART profile.
- APK-contained DEX/JNI execution through upstream ART/linker, with real Java threads, GC/weak references, attached native threads and anonymous discard/demand-zero memory.
- Upstream `app_process64`/AndroidRuntime loading with verified Framework inputs, immutable boot properties and fixed-address memory relocation; complete system-service/Activity startup remains unfinished.
- Original Framework Parcel/Bundle round trips, cross-thread Looper wakeups and delayed callbacks in two normal startup/VM-shutdown cycles, using shared code-cache backing and runtime-loaded JNI.
- Real eventfd counters and epoll waits, including semaphore reads, edge/one-shot notification, nested watches, descriptor reuse, timeouts, signal masks and interrupted/restarted I/O.
- Cross-process Binder byte/object transactions, connection-scoped handles, reference handshakes, nested callbacks, per-object one-way ordering and death notifications, with read-only receive pools.
- Binder flat-FD transfer, atomic descriptor reception, cross-process memfd resize/seals and thread-owned Binder readiness through nested epoll. See [Binder Files-2](docs/milestones/androidbox/BINDER_FILES_2.md).
- Original app_process/ART now runs a Java service client through Framework Binder/Parcel and a main Looper, including native-provider death/restart, distinct maintenance permissions, normal VM shutdown and full cleanup. A reusable Java binding is included. See [Framework Service-3](docs/milestones/androidbox/FRAMEWORK_SERVICE_3.md).
- Original ActivityThread binds a signed APK, launches a manifest-matched Activity and runs its callbacks on the main Looper. An optional [software preview](docs/milestones/androidbox/APK_PREVIEW.md) displays Android's View hierarchy, composites application popups and routes touch and keyboard input to the focused window. The native Counter variant loads its own arm64 library through JNI.
- The host and the guest Framework independently verify APK signatures. The [session package service](docs/milestones/androidbox/APK_BINDING.md#session-package-queries) exposes the app's own signing history, launch entry, device features and permission status. An app declaring network state access can [query connectivity and receive default network callbacks](docs/milestones/androidbox/APK_BINDING.md#virtual-android-network) when TCP services are configured. A declared INTERNET permission allows [process-private loopback](docs/milestones/androidbox/APK_BINDING.md#process-private-loopback). The optional TCP mapping supports [pinned host names and Android system certificates](docs/milestones/androidbox/APK_BINDING.md#host-names-and-https). General Internet and camera access remain unavailable.
- A native runtime provider now registers with the original ServiceManager, returns actual system/caller facts, and supports separately authorized shutdown. Independent app/controller processes exercise denied access, death notifications, stale references and service rediscovery after Init restarts it. See [Service Bridge-2](docs/milestones/androidbox/SERVICE_BRIDGE_2.md).
- Init-issued service permissions, authenticated Binder SIDs and writable shared readiness properties now start the unmodified ServiceManager; original NDK lookup/ping and denied spoofing pass. See [Service Policy-1](docs/milestones/androidbox/SERVICE_POLICY_1.md).
- Init-selected Linux executables and credentials, Binder manager authority, timerfd and direct ppoll waits. The subsequent native policy bridge supplies original service startup. See [Service Bootstrap-0](docs/milestones/androidbox/SERVICE_BOOTSTRAP_0.md).

The shared software frame clock provides a nominal 50 Hz grant ceiling. It does not establish hardware VSync, measured FPS, or physical-device performance.

## Quick start

Install the Rust toolchain specified in `rust-toolchain.toml`, QEMU with AArch64 support, and Python 3.10 or newer. Run commands from the repository root:

```sh
./scripts/run-mobile-ui.sh
```

This opens the interactive phone demo with a temporary disk overlay. Swipe upward to unlock, click the dock icons, and swipe upward on Home to open All apps and the bundled AndroidBox demo. Close the QEMU window to stop. The demo uses a checked-in APK and does not require an Android SDK.

For a guided demonstration, or a repeatable check without a window:

```sh
./scripts/run-mobile-ui.sh --tour
./scripts/run-mobile-ui.sh --headless
```

The tour exercises Calculator, shared appearance and accessibility settings, the bundled APK callback, Control Center, edge navigation and recent-app reopening. Each run retains its own logs and screenshots under `target/mobile-ui/demo.*/`. See [the demo guide](docs/DEMO.md) for controls, prerequisites, and troubleshooting.

### Run an APK through Android Framework

The launcher can [send plain text, open a link or pass a search query](docs/milestones/androidbox/APK_PREVIEW.md#open-an-app-with-a-request)
to an exported Activity in a trusted APK. Run `--inspect` first to see
candidate pages. Requests can appear in shell history, logs or captures.
Use fictional data.

Use `./Bndroid.command --history` or menu option 9 for a [searchable local history](docs/milestones/androidbox/APK_PREVIEW.md#compare-local-runs) with target APIs, captured screens and observed gaps. It reads previous guest receipts without booting QEMU.

For a Chinese walkthrough, run `./Bndroid.command --guide` or type `?` in the launcher. The guide runs without an SDK or VM.

Install the [local SDK prerequisites](docs/milestones/androidbox/APK_BINDING.md) first. On macOS, double-click [Bndroid.command](Bndroid.command) for a Chinese menu with Paint, Clock, Notes, Counter, the message board, local APKs and a [combined capture and review](docs/milestones/androidbox/APK_PREVIEW.md#demo-launcher). Run `./Bndroid.command --check` to check for local tools without starting QEMU.

Use option 7 or `./Bndroid.command --inspect /path/to/trusted.apk` to examine a local package without running it. Option 4 also checks the selected file and offers a choice of public MAIN entry points. The build verifies the selected file's hash again before launch. To capture a screen after asynchronous loading, use `./Bndroid.command --apk /path/to/trusted.apk --capture --settle 12`. The default delay is five seconds.

An optional [OpenCalc 3.2.1 example](docs/milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts) runs an unmodified third-party application. Menu option 10 opens the locally supplied APK. Run `./Bndroid.command --demo opencalc --capture` to tap 6 × 7 and verify 42. Use `--apk /path/to/trusted.apk --capture --flow /path/to/steps.json` for your own package-specific checks. Run all eight demos with `./Bndroid.command --suite --with-clock --with-opencalc --with-bill --with-address --with-contacts`.

Options 13 and 14 open the [original SDK Contacts app](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts). Option 13 starts empty. Option 14 loads three fictional contacts. The tabs 通讯录 and 整理 work without a Google account. For your own [vCard file](docs/milestones/androidbox/APK_PREVIEW.md#import-selected-vcards), run `./Bndroid.command --demo contacts --vcard /path/to/example.vcf`. The guest data is temporary. Screenshots and application logs may retain contact details.

Use option 12 or `./Bndroid.command --demo address` to edit a [temporary contact card](docs/milestones/androidbox/APK_PREVIEW.md#temporary-address-book). A trusted local app can use an empty session-only address book with `--apk /path/to/app.apk --temporary-contacts`. The guest cannot read your Mac's contacts.

Use option 11 or `./Bndroid.command --demo bill` for [一起算](docs/milestones/androidbox/APK_BINDING.md#install-time-feature-modules), a local bill splitter built from four signed APKs. Enter 100, change the group to three people and enter .02. The amount per person updates to ¥33.34. Use 暂存 to save the bill and 取回 to recover both values after editing. The draft lasts until the app exits. Add `--capture` for eleven automated presses, or add `--with-bill` to a suite.

Sessions with matching launch policies can [reuse the same kernel](docs/milestones/androidbox/APK_BINDING.md#reusable-apk-kernel) when switching APKs. Each run uses a fresh temporary disk. App-private files and [package-scoped emulated storage](docs/milestones/androidbox/APK_PREVIEW.md#temporary-application-files) share an 8 MiB budget for the session. The following commands use hardware acceleration on Apple Silicon. Omit the environment variable to use TCG.

```sh
BNDROID_ART_ACCEL=hvf python3 scripts/run-android-sdk-demo.py --window
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --window
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --capture --native
BNDROID_ART_ACCEL=hvf ./scripts/run-android-apk.sh --capture fixtures/androidbox-resource-demo/androidbox-resource-demo.apk
```
The first command opens the [original Android 16 Paint Activity](docs/milestones/androidbox/APK_PREVIEW.md#original-android-16-sdk-paint-demo) from the local SDK image. Draw with the pointer inside its canvas. Use `--capture` with the SDK helper for a headless drawing check. The second command opens the Counter. Tap 加一 and then 查看详情 to visit a second Activity. Press Esc or tap 返回计数器 to keep the count. Tap 加一并返回 to send the updated count to the original screen. Use [选择增量](docs/milestones/androidbox/APK_PREVIEW.md#package-directed-activities) to preview steps of 1, 5 or 10 on a third screen. [Switch ranges](docs/milestones/androidbox/APK_PREVIEW.md#reusing-the-foreground-activity) for steps of 20, 50 or 100. In QEMU, Esc delivers Android Back and F12 finishes the session. The Counter also exercises [local Android services](docs/milestones/androidbox/APK_PREVIEW.md#local-android-services) through repeated starts, shared Binder reads and rebinding. Android runs pause, stop and destroy before Init reclaims the process.

The third command captures eleven guest screens and verifies increment, nested navigation, cancellation, returned results and a reset confirmation popup. A supplied APK gets one capture without automatic taps. The [preview guide](docs/milestones/androidbox/APK_PREVIEW.md) explains the separate Instrumentation APK, software Canvas, controls and compatibility limits.

Option 8 or `./Bndroid.command --demo clock` launches the [original Google Clock APK](docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-clock) from the local SDK product image. It defaults to Chinese and uses the host time zone when available in Android. This foreground demo has no persistent alarm or background wakeup. Use `./Bndroid.command --suite --with-clock` for the four-application capture.

To type into an Android EditText, run the [temporary notebook](docs/milestones/androidbox/APK_PREVIEW.md#temporary-notebook-and-keyboard) with the command below. Tap the editor or press F3 for the [touch keyboard](docs/milestones/androidbox/APK_PREVIEW.md#touch-keyboard). Tap 拼音 to switch to Pinyin. For [Chinese input](docs/milestones/androidbox/APK_PREVIEW.md#typing-chinese), press F2 or Ctrl + Space, type `nihao`, and press Space for 你好. Use 保存 to save, 清空 to clear the editor and 读回 to read back the latest save. A [text toast](docs/milestones/androidbox/APK_PREVIEW.md#text-toasts) shows the saved revision after the database reopens. 上一版 and 下一版 navigate the last 20 versions in the temporary SQLite database. Use Ctrl+A/C/X/V to select all, copy, cut or paste, and Ctrl+Z/Y to undo or redo. The [Android text clipboard](docs/milestones/androidbox/APK_PREVIEW.md#session-clipboard) stays inside the guest. Files and clipboard contents expire when the session ends.

    BNDROID_ART_ACCEL=hvf ./Bndroid.command --demo notes --locale zh-CN

With no options, the APK runner checks Application startup and its private providers. Use `--activity` for a headless launcher check through `onStart()`. All modes report the evidence directory and verify cleanup. The runner accepts a trusted local APK or a [folder or archive of matching APKs](docs/milestones/androidbox/APK_BINDING.md#configuration-apks). The [compatibility report](docs/milestones/androidbox/APK_PREVIEW.md#compare-local-runs) compares saved results without starting another guest. General compatibility remains in progress.

For the underlying kernel boot checks:

```sh
./scripts/build-kernel.sh
./scripts/check-qemu-boot.sh
```

For the mobile UI acceptance gate:

```sh
./scripts/check-mobile-ui-runtime.sh
```

AndroidBox SDK fixture gates additionally require the locally installed Android SDK/JDK tools described in their fixture READMEs. Generated builds, screenshots, and logs stay in the ignored `target/` directory.

Acquired ART/Bionic inputs and their new runtime acceptance records live under
ignored `.bndroid/`, independently of Cargo's build cache. The fixture guides
document extraction, existing-cache overrides and current limitations.

With a locally installed Android NDK, `./scripts/check-linux-abi-runtime.sh` validates the [native Linux ABI entry foundation](docs/milestones/androidbox/LINUX_ARM64_ENTRY.md). This separate profile does not yet initialize Bionic or ART.

`./scripts/check-bionic-runtime.sh` runs the [real static Bionic fixture](fixtures/bionic-arm64/README.md) using the installed NDK's unmodified libraries and temporary storage. It verifies native C execution independently of ART.

With locally extracted SDK runtime files, `./scripts/check-bionic-dynamic-runtime.sh` runs the [real Android dynamic linker fixture](fixtures/bionic-dynamic/README.md), including shared libc and a dynamically loaded plugin. The guide includes an isolated extraction helper and a fault-containment check.

`./scripts/check-bionic-threads.sh` verifies real pthread synchronization and four normal/fault lifecycle paths using those same local runtime inputs.

The [ART fixture guide](fixtures/art-runtime/README.md) provides local runtime extraction and managed Java, frontend, memory and signal gates. `./scripts/check-art-runtime.sh` runs the standard DEX fixture twice through real ART; `./scripts/check-art-signals.sh` verifies signal handling and five fault-containment cases. Full APK/Framework support remains incomplete.

`BNDROID_ART_MODE=managed ./scripts/check-art-runtime.sh` runs Java thread/GC/JNI checks from a signed APK, including direct loading of its native library. This mode exercises a command-line entry in the APK.

`BNDROID_ART_MODE=binder ./scripts/check-art-runtime.sh` runs two concurrent native Bionic processes against the Binder adapter. It verifies object handles, nested callbacks, shared memory/event files, Binder epoll wakeups, peer death, failed receives and complete cleanup on a temporary disk. Full Android service integration remains open.

`BNDROID_ART_MODE=poll ./scripts/check-art-runtime.sh` validates event notification and blocking I/O through native Bionic. With the full local Framework receipt, `BNDROID_ART_MODE=framework ./scripts/check-art-runtime.sh` verifies Parcel/Bundle, cross-thread wakeups, delayed callbacks and normal VM shutdown twice. The APK profile below exercises the application startup path.

## Documentation

- [Documentation index](docs/README.md): directory layout and milestone navigation.
- [Whitepaper](WHITEPAPER.md): architecture, technical position, and research boundaries.
- [Roadmap](TODO.md): the single source of truth for future work.
- [Implementation status](IMPLEMENTATION_STATUS.md): implemented behavior and recorded validation.
- [Project milestones](PROJECT_MILESTONES.md): historical evidence index.
- [Settings and accessibility](docs/milestones/ui/SETTINGS_DISPLAY_UI.md).
- [Mapped buffers and region rendering](docs/milestones/ui/MOBILE_MAPPED_BUFFERQUEUE.md).
- [AndroidBox mixed layouts](docs/milestones/androidbox/ANDROIDBOX_LAYOUT_MIXED_19.md).
- [Native arm64 entry and Linux ABI subset](docs/milestones/androidbox/LINUX_ARM64_ENTRY.md).
- [Real static Bionic startup](docs/milestones/androidbox/BIONIC_STATIC_0.md).
- [Android dynamic linker and shared Bionic](docs/milestones/androidbox/BIONIC_DYNAMIC_0.md).
- [Bionic threads and synchronization](docs/milestones/androidbox/BIONIC_THREADS_0.md).
- [ART frontend and low-address memory](docs/milestones/androidbox/ART_FRONTEND_0.md).
- [ART process metadata and core native initialization](docs/milestones/androidbox/ART_PROCESS_0.md).
- [ART signals and first managed Java execution](docs/milestones/androidbox/ART_SIGNALS_0.md).
- [ART managed threads, GC and JNI from an APK](docs/milestones/androidbox/ART_MANAGED_0.md).
- [Framework frontend, boot properties and fixed relocation](docs/milestones/androidbox/FRAMEWORK_FRONTEND_0.md).
- [Binder byte transport and Framework Parcel progress](docs/milestones/androidbox/BINDER_TRANSPORT_0.md).
- [Framework Looper, event notification and normal shutdown](docs/milestones/androidbox/FRAMEWORK_LOOPER_0.md).
- [Original ActivityThread attachment](docs/milestones/androidbox/ACTIVITY_THREAD_0.md).
- [Signed APK binding and Application startup](docs/milestones/androidbox/APK_BINDING.md).
- [Android Activity preview, pointer input and arm64 JNI](docs/milestones/androidbox/APK_PREVIEW.md).

Markdown documentation is maintained in English. Original multilingual milestone records are retained as verbatim text evidence in [the archive](docs/archive/README.md); English milestone pages summarize them and link to their full sources.

## Collaboration

External contributions should use a fork and pull request. Keep changes focused and provide reproducible checks, compatibility implications, and known limitations. See [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [SECURITY.md](SECURITY.md).

Bndroid does not accept contributions intended to attack, damage, bypass authorization on, or abuse existing platforms. The main branch should be protected against force-pushes and deletion, with review required for external contributions.

## License

Source code is licensed under Apache License 2.0. Bndroid Sans Raster font data remains under the SIL Open Font License 1.1. See [LICENSE](LICENSE), [NOTICE](NOTICE), [LICENSES/](LICENSES/), and [.reuse/dep5](.reuse/dep5) for the license texts and file mapping.
