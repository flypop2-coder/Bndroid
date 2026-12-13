# Bndroid Home on an Android 16 SDK device

Option **30** starts an independent Android emulator from the local SDK.
Select it when an APK needs standard Android services, a system input
method, an installed companion or a full Android task stack. Bndroid Home
is an Android application registered for the HOME role. The system image
supplies Android, its kernel, PackageInstaller, SystemUI and Quickstep.
The [custom kernel](APK_PREVIEW.md) remains the default for `--apk` and
its own workflows. There is no automatic change of runtime. Results from
this page are separate from the [custom kernel matrix](APK_MATRIX.md).

## Run

Use the Android SDK on Apple Silicon with an arm64-v8a Android 16 image,
Platform 36, Build Tools 36.1.0, the Android Emulator, platform-tools, a
JDK and Python 3.10 or newer. The tested emulator is 36.5.10 with the
Google Play ARM64 API 36.1 image, revision 3. The SDK defaults to
`$HOME/Library/Android/sdk`. You can set `ANDROID_SDK_ROOT` or
`ANDROID_HOME` and optionally `BNDROID_ANDROID_IMAGE` to the matching
system image directory. No SDK packages or binaries from third-party
applications are distributed here.

```sh
./Bndroid.command --android --locale zh-CN
./Bndroid.command --android --apk /path/to/one.apk --install /path/to/two.apk
./Bndroid.command --android --install /path/to/one.apk --install /path/to/two.apk --locale ja-JP
./Bndroid.command --android --bndroid-keyboard --locale ko-KR
```

Double-click [Bndroid.command](../../../Bndroid.command) and choose **30**
to start from the menu. Drop a trusted APK onto the prompt or press Enter
to open the desktop. Option **23** selects the language before startup.
Close the emulator window or press Ctrl+C in this terminal to end the session.

- `--android` starts from the desktop. `--demo android` is a menu alias.
- `--apk` launches one installed app. Add `--component package.Activity`
  to request an exported entry point. Android enforces component access.
- Repeat `--install` to add companions. Up to 16 external packages fit
  within the host input budget of 2 GiB combined. A single APK can be
  up to 1 GiB. Android can still reject a package due to space, signature,
  ABI, platform, policy or other constraints. System apps are never replaced.
- A split APK folder must contain `base.apk`. The existing
  [APKS, XAPK and APKM checks](APK_BINDING.md#single-device-archives)
  apply to the container names and device selection. The SDK path streams
  up to 1 GiB of APKs per set, with up to 4 MiB of container overhead.
  It checks the signatures, module graph and a 3 GiB combined declared
  uncompressed size for the selected base and at most 16 splits. The
  AndroidBox guest retains its own 48 MiB APK limit. Indexed sets use
  API 36, arm64-v8a, 320 dpi and the chosen locale.
- `--locale` accepts `en-US`, `zh-CN`, `ja-JP` or `ko-KR`. The launcher sets
  and reads back the actual Android locale. The Google Play image uses
  `zh-Hans-CN` for Simplified Chinese. Apps determine their translations.
- Android's own keyboard is initially selected. `--bndroid-keyboard`
  enables the local input method in this temporary device. Use ABC,
  Pinyin, Japanese and Korean on its mode strip. The local Pinyin and
  kana dictionaries cover a limited set of readings.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-home.png" alt="Home screen">
  <img width="23%" src="../../assets/bndroid-sdk-library.png" alt="Installed apps">
  <img width="23%" src="../../assets/bndroid-sdk-coast.png" alt="Coast wallpaper">
  <img width="23%" src="../../assets/bndroid-sdk-overview.png" alt="System recents screen">
</p>

## One-click demo

Double-click [Bndroid-Android.command](../../../Bndroid-Android.command),
choose **31** in the original menu or use `--demo phone`. With no
external APKs, the launcher builds Home, Notes and the four APKs making
up Split. It selects the local Bndroid keyboard, stages the two sample
wallpapers in Pictures and leaves Android offline. The system image
provides the other apps. Select **23** first to set the device language.

When these exact files are present in `.bndroid/demos/` the shortcut
also includes them. It checks the installation digest, package name and
signing certificate against the selected release. A mismatch stops the
demo. Use `--android` for other versions or your own selection.

| Optional app | File in the local demo folder |
| --- | --- |
| [OpenCalc 3.2.1](https://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1) | `OpenCalc.v3.2.1.apk` |
| [TextPad 1.31.4](https://github.com/maxistar/TextPad/releases/tag/v1.31.4) | `TextPad-v1.31.4.apk` |
| [Fossify Gallery 1.14.3](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3) | `gallery-52-foss-arm64-v8a-release.apk` |

~~~sh
./Bndroid.command --demo phone --locale zh-CN
./Bndroid.command --demo phone --locale ko-KR --capture --check-home
~~~

## Desktop

Tap the time or the clock icon to open the system clock. If a calendar
is installed, the date opens it. The primary row presents the available
clock and calendar, wallpaper and language controls. Press and hold
empty space to switch between Alpine, Cove and a local picture.
Choose a photo in Android's Files picker, inspect its crop and tap
**Set wallpaper**. Back cancels. The image must be local, no larger
than 12 MiB or 64 megapixels, with a maximum side of 16,384 pixels.
Home stores one flattened 720 × 1600 crop inside the temporary device.

Press and hold an application to see its package and open Android's
app information screen. Apps outside the fixed tools and dock can
be added to Home from the library, moved to the first page or removed
without uninstalling. Empty pages disappear. The order, photo and
language survive a restart of Home during this session.
The language sheet changes the launcher labels and date. It also links
to Android's language settings for apps that follow the system locale.
App labels can fall back to the resources provided by their publishers.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-actions.png" alt="App actions">
  <img width="23%" src="../../assets/bndroid-sdk-pinned.png" alt="Split pinned to the front">
  <img width="23%" src="../../assets/bndroid-sdk-choose.png" alt="Choose a wallpaper">
  <img width="23%" src="../../assets/bndroid-sdk-preview.png" alt="Local photo preview before applying">
</p>

Apps specified on the command line appear above the search button.
Swipe left or right to change pages. The dock holds Notes, Files when
installed, the app library and system settings. Swipe up on the desktop
away from the navigation handle to open the library. Search by app
name or package. Ctrl+F focuses search, Enter opens the first match,
and Esc dismisses the panel.

Pull down from the status bar for Android's own settings and notifications.
Swipe from either side to go back. Swipe up quickly from the bottom edge
for Home or swipe up and hold for Recents. Select an app card to resume
the task. These controls are provided by the system image. An Activity
can decide how it handles Back.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-hangul.png" alt="Korean input after choosing Chinese and Japanese candidates">
  <img width="23%" src="../../assets/bndroid-sdk-history.png" alt="Four languages in one saved note">
  <img width="23%" src="../../assets/bndroid-sdk-notification.png" alt="Android notification for the saved revision">
  <img width="23%" src="../../assets/bndroid-sdk-opencalc.png" alt="OpenCalc returning 42">
</p>

## Temporary device and data

The launcher creates a unique directory for the AVD, a separate private
staging directory for the exact APK bytes checked with `apksigner` and a
new guest data partition. It checks the temporary AVD's name on the
selected emulator console before each [adb](https://developer.android.com/tools/adb)
operation. The [emulator options](https://developer.android.com/studio/run/emulator-commandline)
disable snapshot loading and saving. The launcher terminates the process
it created and removes the temporary directories on ordinary exit or a
handled interrupt. It never loads a personal AVD or runs commands against
a physical phone. An uncatchable process termination can leave temporary
files. Use the SDK's own license terms.

Wi-Fi and mobile data are turned off before application installation by
default. `--online` permits normal emulator networking, including access
to reachable network services. Only use trusted apps. The emulator and
Android's controls do not establish an isolation guarantee for hostile
code. Do not enter private accounts or secrets. Cameras and microphone
capture are disabled in the device configuration.

```sh
./Bndroid.command --android --photo /path/to/one.jpg --photo /path/to/two.webp
./Bndroid.command --android --picker-file /path/to/example.txt
```

Select one to eight regular files, up to 8 MiB each and 16 MiB in total.
Pictures go to `Pictures/Bndroid`. Other files go to `Download/Bndroid`.
The copies are numbered, verified by SHA-256 and exposed to Android's
media scanner. Apps with access can read the original bytes and metadata,
edit or delete copies in Android shared storage. No change is written back
to the host originals. Notes supports plain text and one picture per
import. Grant media or notification access through Android when needed.
No blanket permission grant is issued to third-party packages.

## Reproduce a capture

```sh
./Bndroid.command --android --capture --locale ja-JP
./Bndroid.command --android --capture --check-home --bndroid-keyboard
./Bndroid.command --android --apk .bndroid/demos/OpenCalc.v3.2.1.apk \
    --locale en-US --capture --flow fixtures/art-runtime/opencalc.json
```

Headless `--capture` writes a local gallery, screenshots and a JSON
record under `.bndroid/android-sdk/run.*`. Deleting that run directory
removes the saved result. Screens and logs may contain private data.
The record identifies the runtime, language, package names, versions,
signer and input digests, checks, focus and screenshot digests. Failed
runs are marked explicitly. No APKs are retained in that record.

A plain APK capture checks installation, a foreground window belonging to
the app and return to Home. Use `--settle 10` for a longer wait, up to
60 seconds. A first screen alone is insufficient to establish usability.
A permission dialog can prevent a foreground assertion. Use the interactive
window for initial setup. The optional [flow format](APK_PREVIEW.md#opencalc-and-local-interaction-scripts)
additionally checks package, entry and install digest, finds an exact
Android accessibility resource ID and compares visible text after
actions. The SDK flow driver accepts ASCII letters, digits and spaces
for typing. Apps with custom surfaces may expose no accessible nodes.

With no `--apk`, the capture driver taps the Notes icon, enters a draft,
goes Home and reopens the task. It checks the text and opens Android's
notification shade. With `--bndroid-keyboard` it also uses the on-screen
keyboard to enter the four writing systems. Add `--check-home` for the
extended desktop check. The driver switches language, changes wallpaper,
searches the app library and pulls up Recents using a drag and hold.
It checks the Notes card and restores the draft before saving. This
guided check accepts the notification prompt for the locally built Notes
app only. It queries revision history, reopens a search match and taps
the resulting Android notification. Use `--install` to include more launcher icons.

Devices with different system images may expose different launchers,
permissions and navigation implementations. Device attestation, DRM,
physical hardware, special accounts and unsupported native ABIs can
prevent individual applications from working. No universal application
compatibility is claimed.

The one-click demo with `--capture --check-home` additionally opens
the Split shortcut menu, removes the shortcut and swipes up on the
wallpaper. It finds the same package, adds it to the front, opens
the four-part app and verifies [a saved and restored bill](../../assets/bndroid-sdk-bill.png).
The Chinese run `run.y_zs1t8k` recorded 36 screens. The English desktop
run `run.7u7k61ve` exercised Android's default keyboard. An independent
58,792,156-byte APKS test with an extra zero-filled asset in the locally
built resource split passed the same eleven bill steps in `run.vxmhko13`.
The test checks install size handling only for this sample.

## Four apps on one temporary disk

A visible session on December 14 used the following locally supplied
packages. The original [Fossify Gallery release](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3),
OpenCalc and [TextPad](https://github.com/maxistar/TextPad/releases/tag/v1.31.4)
shared one Android system with Notes. The commands assume the release
APKs have already been placed in `.bndroid/demos/`.

```sh
./Bndroid.command --android --locale zh-CN --bndroid-keyboard \
  --apk .bndroid/demos/gallery-52-foss-arm64-v8a-release.apk \
  --install .bndroid/demos/OpenCalc.v3.2.1.apk \
  --install .bndroid/demos/TextPad-v1.31.4.apk \
  --photo user/app-manager/preview/assets/coast.webp \
  --photo user/app-manager/preview/assets/alpine.webp
```

1. Android indexed both images under Pictures. With selected-photo
   access only, this Gallery release asked for more access and exited
   when the prompt was cancelled. The test used Photos and Videos
   permission in an otherwise empty, disposable device. The optional
   all-files prompt was dismissed. The launcher leaves this decision to
   the user in the emulator window.
2. Tapping the folder showed [both photos](../../assets/bndroid-sdk-grid.png).
   The viewer opened the [coast](../../assets/bndroid-sdk-photo.png).
   Swipe horizontally to the mountain. Go Home and open OpenCalc.
   Swipe up and hold to see Recents. The [Gallery card](../../assets/bndroid-sdk-prev.png)
   restored the same image. Share it locally to [Notes](../../assets/bndroid-sdk-notephoto.png).
3. In TextPad type `coast paper`, press Ctrl+S and save the new text file
   through Android DocumentsUI. Select all, replace it with `sunset` and
   save again. The first and second writes were checked by file size and
   digest on the guest storage. The file shrank from 11 bytes to 6.
4. Open the folder button in Notes. Long-press the text file and also
   select the coast image. The draft shows the new text and the imported
   image. Return to the calculator, use Recents to select Notes and the
   same draft reappears. Closing the emulator removes the temporary disk.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-grid.png" alt="Gallery browsing the two guest photos">
  <img width="23%" src="../../assets/bndroid-sdk-both.png" alt="TextPad file and wallpaper selected in Android DocumentsUI">
  <img width="23%" src="../../assets/bndroid-sdk-bothread.png" alt="Text and image opened together in Notes">
  <img width="23%" src="../../assets/bndroid-sdk-multi2.png" alt="Notes between TextPad and OpenCalc in Recents">
</p>
