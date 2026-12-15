# Bndroid Home on an Android 16 SDK device

Option **30** starts an independent Android emulator from the local SDK.
Select it when an APK needs standard Android services, a system input
method, an installed companion or a full Android task stack. Bndroid Home
is an Android application registered for the HOME role. The system image
supplies Android, its kernel, PackageInstaller, SystemUI and Quickstep.
The [custom kernel](APK_PREVIEW.md) remains the default for `--apk` and
its own workflows. There is no automatic change of runtime. Results from
this page are separate from the [custom kernel matrix](APK_MATRIX.md).

The [Rust SDK route](../../../tools/bndroid/README.md#android-sdk-route)
runs locally, including terminal commands and automated captures. The
custom kernel's Python scenario helpers are separate.

## Run

Use the Android SDK on Apple Silicon with an arm64-v8a Android 16 image,
Platform 36, Build Tools 36.1.0, the Android Emulator, platform-tools, a
JDK and the [pinned Rust toolchain](../../../rust-toolchain.toml).
Cargo builds the [host tools](../../../tools/bndroid/README.md) and the
`aarch64-linux-android` launcher library with Rust's bundled linker.
The SDK device alone needs no NDK. The tested emulator is 36.5.10 with the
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
to start from the menu. Drop one or several trusted APKs onto the prompt
or press Enter to open the desktop. The first APK opens and the rest
are installed. The shortcut also accepts paths before the flags, as in
`./Bndroid-Android.command "My App.apk" tool.apk --locale ja-JP`.
Option **23** selects the language before startup.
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
  up to 1 GiB of APKs and expansions per set, with up to 4 MiB of container overhead.
  It checks the signatures, module graph and a 3 GiB combined declared
  uncompressed size for the selected base and at most 16 splits. The
  AndroidBox guest has a separate 128 MiB APK limit. Indexed sets use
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

## XAPK expansion files

~~~sh
./Bndroid-Android.command /path/to/your.xapk --locale en-US
./Bndroid-Android.command --demo postcards --capture --locale ja-JP
~~~

Use a trusted XAPK with the [standard main and patch layout](APK_BINDING.md#xapk-expansion-files).
The transfer runs after Android confirms installation and before the
first launch. Each OBB is copied to `/sdcard/Android/obb/<package>`
and verified there with SHA-256. The APK signature does not authenticate
these data files. The app can modify its own copies under Android's normal
storage rules. An OBB transfer error on a running device leaves the
installed package and counts the entire set toward the session budget.
Close the temporary device to discard that installation and start over.
The same limits apply when installing by dropping an XAPK into Terminal.

## Install while running

In a foreground Terminal window, drop trusted local APKs onto the
**launcher terminal** and press Enter. This is available after Home starts
and in interactive app sessions. Multiple paths on one line install as a
batch, with the first opened once all succeed. Use Finder's normal drag and
drop or quote paths with spaces. APKS, XAPK, APKM and split directories use
the same SDK selection and signature checks as startup. The command
interpreter does not evaluate shell expressions.

| Terminal input | Effect on this temporary Android system |
| --- | --- |
| `apps` | Show the numbered apps supplied to this session and their versions |
| `open 0` | Bring Notes to the front |
| `open 1` | Open or resume the first supplied app. Use the number from `apps` |
| `file 1 "/path/to/my file.pdf"` | Hand a read-only snapshot to app 1 with Android's View action |
| `share 0 "list.txt" "coast.webp"` | Share one to eight files with Notes or change the number for an installed receiver |
| `send 0 Meet at the station` | Share the text with Notes. Use another app number for a different receiver |
| `view 2 https://example.org` | Ask app 2 to view a web link. Network access still requires `--online` |
| `search 3 Tokyo` | Pass the query to app 3 if it has a matching Android Search activity |
| `home` | Return to Bndroid Home |
| `wide` or `tall` | Simulate turning the phone to landscape or portrait |
| `?` | Print a reminder in the startup language |

For `file` and `share`, drop paths after the app number or quote them.
For `send` and `search`, everything after the number is literal text.
Choose the recipient with `apps`. App 0 accepts plain text and one image per share. Receivers
choose how to handle a new request. Each delivered file has a separate
URI and digest, even when two files share a name. Opening another file
does not replace an earlier copy. Android decides how long the receiving
task keeps its read grant. The temporary phone accepts up to 64 requests or attached files
including startup, and up to 2 GiB of file data in total, with the
[per-request restrictions](#open-and-share) below. A rejected request
can still count once copying starts. Incoming content lives only on
the temporary phone. Export is a separate, opt-in action.

The 16-package and 2 GiB installation budgets cover the entire session.
Once verified, each APK or split set goes to Android's own installer.
A duplicate name, including a preinstalled app, is rejected before any
package in that batch is installed. An OS-level rejection can leave earlier
members installed. Errors after startup keep the device available.
Closing the terminal input alone leaves Android running. The console is
disabled for noninteractive input and `--capture`.

New launchable packages appear on Home and in the app library.
Rearranging or hiding an icon does not remove an app. The launcher
retains the chosen order when further installations arrive. In one
[continuous session](../../assets/bndroid-sdk-live-draft.png), Notes
opened a 113-byte multilingual file, OpenCalc and TextPad were added,
OpenCalc computed 42, and the restored draft exported unchanged.
After adding a four-part APKS, returning to OpenCalc still showed 42.

## Landscape apps

Use `--landscape` at startup, or `wide` and `tall` while the device is
running. The launcher simulates the accelerometer. Apps that request a
fixed orientation keep it. Home is portrait. The emulator can capture
both 720 × 1600 and 1600 × 720 within one session. `--check-home` and
the fixed demos use portrait for their scripted interactions.

~~~sh
./Bndroid-Android.command --landscape --capture --locale en-US
./Bndroid-Android.command .bndroid/demos/OpenCalc.v3.2.1.apk --landscape --capture --flow fixtures/art-runtime/opencalc.json
~~~

Notes lays out its controls alongside the editor, giving the keyboard
the available width. Rotating retains the draft, cursor, version search
and a loaded picture. The observed SDK runs checked mixed English, Chinese,
Japanese and Korean in Notes (`run.yam5h2eg`) and the four arithmetic
actions in OpenCalc (`run.efw2yxys`).

<p>
  <img width="48%" src="../../assets/bndroid-sdk-wide-input.png" alt="Horizontal keyboard with Pinyin candidates">
  <img width="48%" src="../../assets/bndroid-sdk-wide-draft.png" alt="Restored draft in four scripts">
  <img width="48%" src="../../assets/bndroid-sdk-wide-image.png" alt="Notes with a picture after turning the device">
  <img width="48%" src="../../assets/bndroid-sdk-wide-calc.png" alt="OpenCalc with the result 42">
</p>

## One-click demo

Double-click [Bndroid-Android.command](../../../Bndroid-Android.command),
choose **31** in the original menu or use `--demo phone`. With no
external APKs, the launcher builds Home, Notes and the four APKs making
up Split. It selects the local Bndroid keyboard, stages the two sample
wallpapers in Pictures, enables two virtual cameras and leaves Android offline. The system image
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
| [MuPDF mini 1.28.5a](https://f-droid.org/packages/com.artifex.mupdf.mini.app/) | `com.artifex.mupdf.mini.app_270.apk` |

When MuPDF mini is included, the demo copies [Field notes](../../../output/pdf/field-notes.pdf)
to `Download/Bndroid/field-notes.pdf`. To open it immediately in a
separate session, use `./Bndroid-Android.command --demo reader`.
With `--capture`, the SDK driver checks the focused Activity and the
illustrations and text on pages one, two and one again. The Korean
device `run.t5e4krg_` passed. The [custom kernel check](APK_PREVIEW.md#native-pdf-reader)
uses the same application and file.

~~~sh
./Bndroid.command --demo phone --locale zh-CN
./Bndroid.command --demo phone --locale ko-KR --capture --check-home
~~~

## Desktop

Tap the calendar or the analog clock to open the corresponding Android app.
Both widgets read the local time. Tap the short line below the battery
or pull down on it to open Control Center. Ctrl+Space opens it as well.
Swipe up on a gap to dismiss it. The Home brightness slider darkens the
launcher alone. The other slider sets media volume in the temporary
device. Playback keys go to Android's active media session and may have
no player to control. Network, Bluetooth and sound controls open Android
settings. The very top system edge still opens Android's own shade.

### Notification Center

Swipe down just below the clock or press Ctrl+N. The date, time and
background follow the current device and Home settings. Tap a running
countdown to return to it. Swipe up or use Back to close the panel.

Save a draft in Notes and allow its Android notification prompt. The
paired launcher can now show the current version number and save time.
It gets those two values directly from Notes. The editor never sends
the draft through this interface. Tap the card to return to Notes or
swipe it left to dismiss the Android notification. Dismissing the alert
in Android's system shade also removes it from the next Home view.

For other apps the sliders button explains Android's **Notification
Access** setting. It is off by default. That setting can give a listener
access to **all** device notifications. Home displays up to 24 recent
cards from launchable apps in the current profile. It hides secret
notifications and uses only public text or a generic label. It keeps
no notification log. Revoke access from the same Android settings page.
The launcher works without this permission. The camera shortcut opens
the installed camera, or a timer if no camera app is available.

<p>
  <img width="28%" src="../../assets/bndroid-sdk-center.png" alt="A current save receipt over the Cove wallpaper">
  <img width="28%" src="../../assets/bndroid-sdk-live-timer.png" alt="Running countdown in Notification Center">
  <img width="28%" src="../../assets/bndroid-sdk-notification.png" alt="Android system notification for the current save">
</p>

### Tools and appearance

Tap **Timer** to choose a countdown, use a preset or pause and resume.
Switch to **World Clock** to compare eight cities and select a local date
and time, or **Convert** to pick a unit pair, swap the direction and copy
a result. The conversion pad also accepts the physical keyboard.
These tools keep state while Home is alive. A countdown does not schedule
a system alarm and ends when the launcher process is destroyed.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-timer.png" alt="Timer durations and presets">
  <img width="23%" src="../../assets/bndroid-sdk-timer-paused.png" alt="Paused countdown with Resume">
  <img width="23%" src="../../assets/bndroid-sdk-world.png" alt="Shanghai and seven more cities">
  <img width="23%" src="../../assets/bndroid-sdk-convert.png" alt="Seven kilometres in miles">
</p>

Hold empty space on the desktop or press the plus in Control Center to
customize Home. Try Light, Dark, Clear or Tinted, adjust glass opacity,
resize the icons, hide the two widgets or turn on **Reduce motion**.
Larger desktop icons omit captions but keep their accessibility labels.
The clock and calendar return to the tools row when widgets are hidden.
These controls affect Bndroid Home. Android owns the system bars, Recents,
app permissions and the appearance of other apps.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-prism.png" alt="Live widgets and icons on Home">
  <img width="23%" src="../../assets/bndroid-sdk-controls.png" alt="Media and display controls">
  <img width="23%" src="../../assets/bndroid-sdk-customize.png" alt="Customizing the launcher">
  <img width="23%" src="../../assets/bndroid-sdk-dark.png" alt="Dark icons">
</p>

Use **Wallpaper** on the desktop or **Change wallpaper** in Customize
to switch between Prism, Alpine, Cove and a local picture.
Choose a photo in Android's Files picker, inspect its crop and tap
**Set wallpaper**. Back cancels. The image must be local, no larger
than 12 MiB or 64 megapixels, with a maximum side of 16,384 pixels.
Home stores one flattened 720 × 1600 crop inside the temporary device.

Press and hold an application to see its package and open Android's
app information screen. Apps outside the fixed tools and dock can
be added to Home from the library, moved to the first page or removed
without uninstalling. Empty pages disappear. The order, photo and
language survive a restart of Home during this session.

Long-press an app in the shortcut row and choose **Edit Home Screen**.
Movable icons get a small grip. Drag one over another to preview the order.
Hold at the left or right edge to turn a page, then release inside the
shortcut grid. Drop outside the grid or cancel to restore the old order.
Tap **Done** to leave edit mode. Accessibility actions can also move
a shortcut one place at a time. With reduced motion, grips remain visible
and the icons stay still.

The [Android view](../../../user/android-home/Desktop.java) keeps the dock
in place. [HomeApps](../../../user/android-home/HomeApps.java) owns installed
identities and preferences. [HomeEdit](../../../user/android-home/HomeEdit.java)
tracks one pointer across layout changes. The [Rust desktop rules](../../../crates/bndr-handset/src/desktop.rs)
compute the row, page, insertion preview, pull resistance and release action.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-edit-home.png" alt="Editable icons with grips">
  <img width="23%" src="../../assets/bndroid-sdk-moved.png" alt="Calculator and Split exchanged">
  <img width="23%" src="../../assets/bndroid-sdk-moved-page.png" alt="Split moved to another page">
  <img width="23%" src="../../assets/bndroid-sdk-search-action.png" alt="World Clock shortcut found using an English search">
</p>

The press-and-hold menu also shows up to four Android shortcuts from
the selected activity in the current user profile. Android supplies
the icons and localized labels and starts the chosen shortcut. Home
rechecks it on selection. To try this, open Notes, save a version, type
a few more characters, then press Home. Hold the Notes icon and choose
**History** or **Import**. Go back without picking anything to recover
the current draft. Other apps decide which shortcuts they publish.

<p>
  <img width="26%" src="../../assets/bndroid-sdk-shortcuts.png" alt="Long press on Notes showing two Android shortcuts">
  <img width="26%" src="../../assets/bndroid-sdk-quick-history.png" alt="Notes history opened from the launcher">
</p>

The language sheet changes the launcher labels and date. It also links
to Android's language settings for apps that follow the system locale.
App labels can fall back to the resources provided by their publishers.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-actions.png" alt="App actions">
  <img width="23%" src="../../assets/bndroid-sdk-pinned.png" alt="Split pinned to the front">
  <img width="23%" src="../../assets/bndroid-sdk-choose.png" alt="Choose a wallpaper">
  <img width="23%" src="../../assets/bndroid-sdk-preview.png" alt="Local photo preview before applying">
</p>

Apps supplied on the command line have a row of their own on the first
page. Timer, World Clock, Convert and Customize fill unused space in
the row. Each subsequent page has room for sixteen app shortcuts.
Swipe past the final page to open the app library. Tap a miniature
cluster to expand its group. Tap the group caption to collapse it.
Search includes apps in collapsed groups, wallpapers, language settings
and desk tools. Try `worldclock`, `计时器`, `単位換算` or `배경화면`
in any launcher language. Select a result to open that tool directly.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-groups.png" alt="App groups with expandable clusters">
  <img width="23%" src="../../assets/bndroid-sdk-clear.png" alt="Clear appearance">
  <img width="23%" src="../../assets/bndroid-sdk-wall-picker.png" alt="The three built-in wallpapers">
  <img width="23%" src="../../assets/bndroid-sdk-cove.png" alt="Dock and search colors sampled from Cove">
</p>

Swipe left or right to change pages. The dock holds Notes, Files when
installed, the app library and system settings. Swipe up on the desktop
away from the navigation handle to open the library. Swipe down in the
middle of the wallpaper to focus search. Type an app name or package.
Common tools have aliases across all four languages. For example, `suishouji`
finds Notes even when its label is メモ. The search also accepts full-width
Latin text, hiragana and katakana. Ctrl+F focuses search, Enter opens
the first match, and Esc dismisses the panel.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-japanese.png" alt="Home in Japanese">
  <img width="23%" src="../../assets/bndroid-sdk-quick-search.png" alt="Find Notes from the middle of the desktop">
  <img width="23%" src="../../assets/bndroid-sdk-reader-home.png" alt="First row of four apps with page indicator">
  <img width="23%" src="../../assets/bndroid-sdk-second-page.png" alt="Second page after changing wallpaper">
</p>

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
code. Do not enter private accounts or secrets. The device configuration
disables microphone input. Cameras are off by default, with virtual lenses
available for the phone and camera demos and via `--camera`.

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

## Camera

Choose **33** in the original menu to open the system camera directly.
The rear camera looks into the [Android Emulator virtual scene](https://developer.android.com/studio/run/emulator-commandline).
The front camera shows the emulator's test image. Neither source uses a
Mac camera. The location tag can be turned off in the first-run screen.
Tap the controls near the shutter to change lenses. Take a photo, then
swipe left to review it. To keep a JPEG, start a visible session with
`--share-out`, choose Share, select **Save to Mac** and confirm.

~~~sh
./Bndroid-Android.command --demo camera --locale ko-KR
./Bndroid-Android.command --demo camera --locale ja-JP --capture
mkdir -p .bndroid/exports
./Bndroid-Android.command --demo camera --share-out .bndroid/exports
./Bndroid-Android.command /path/to/your.apk --camera
./Bndroid-Android.command /path/to/your.apk --camera-poster /path/to/poster.jpg
~~~

The optional wall poster is separate from the phone wallpaper. The
emulator starts facing the television. Use its virtual scene controls to
look around. A trusted local PNG or JPEG up to 8 MiB, 4,096 pixels per
side and 12 megapixels is staged for this session. Every app granted
camera access could photograph the poster. Avoid sensitive images.
Other applications still use Android's ordinary permission dialogs.

On the tested API 36 image, the camera capture check uses the built-in
`com.android.camera2` version 20002000. It turns off the location checkbox
on the known introduction, verifies lens identity with CameraService,
opens both views, takes a picture on the rear camera, reads the new
completed MediaStore JPEG, checks dimensions and opens the filmstrip.
Use a visible session if another system image has different controls.

<p>
  <img width="27%" src="../../assets/bndroid-sdk-camera-rear.png" alt="Rear virtual lens in Android Camera">
  <img width="27%" src="../../assets/bndroid-sdk-camera-photo.png" alt="Camera filmstrip after saving a photo">
</p>

## Video

Pass a movie to a trusted local APK, or choose **34** for a fixed
offline demonstration. Only that demo requires [Just (Video) Player
0.217](https://f-droid.org/packages/com.brouken.player/) from F-Droid
as `.bndroid/demos/com.brouken.player_2174.apk` and a local FFmpeg
build with gradients, drawtext, libx264 and AAC. It checks the package,
APK digest and signer, then generates a 60-second H.264 clip in the
temporary folder. The clip uses a moving gradient and a quiet tone.
The four optional apps in the one-click demo are independent of this
player. No movie or APK is bundled.

~~~sh
./Bndroid-Android.command /path/to/player.apk --open-file /path/to/movie.mp4
./Bndroid-Android.command --demo video --locale zh-CN
./Bndroid-Android.command --demo video --capture
~~~

Tap outside the first-use green spotlight to dismiss it, tap the video
for controls or drag sideways to seek. In capture mode the launcher
suppresses the system's first-use immersive navigation tip for the
temporary device. Its video check compares paused media positions and
two playing frames away from controls. Headless mode disables sound
output. Audio quality, hardware decoding and protected streams remain
untested.

<p>
  <img width="48%" src="../../assets/bndroid-sdk-video-controls.png" alt="Paused Just Player with the generated clip">
  <img width="48%" src="../../assets/bndroid-sdk-video-playing.png" alt="Playing a later frame in landscape">
</p>

## Open and share

~~~sh
mkdir -p .bndroid/exports
./Bndroid-Android.command --open-file fixtures/art-runtime/notes/example.txt --share-out .bndroid/exports
./Bndroid-Android.command --share-file fixtures/art-runtime/notes/example.txt \
  --share-file user/android-preview/assets/coast.webp \
  --share-file fixtures/art-runtime/notes/weekend.txt --locale zh-CN --capture
./Bndroid.command --android --locale ko-KR --share-text 'Bndroid · 海湾 · 日本語 · 안녕하세요' --capture
./Bndroid.command --android --apk .bndroid/demos/TextPad-v1.31.4.apk --open-file fixtures/art-runtime/notes/weekend.txt
./Bndroid.command --android --apk /path/to/browser.apk --view 'https://example.org/' --online
./Bndroid.command --android --apk /path/to/catalog.apk --search 'seaside'
~~~

Choose **one** launch action. Android opens it within the selected
package. The target must handle that Android intent, including its URI
and MIME type. Supply `--component` for a particular exported Activity.
Links and search need an APK. Avoid sensitive arguments in the shell,
which may retain command history. Apps can keep and share received data.

* `--open-file` stages one nonempty regular file of up to 1 GiB for
  the selected external app. It streams a private snapshot, verifies
  its SHA-256 in the Android provider and grants
  read access to a temporary `content://` URI for `ACTION_VIEW`. The
  destination receives the base name and content. No host directory is
  mounted. `--mime-type` overrides detection or specifies a type for a link.
  Use the receiver's Save As command when the editor requires a writable copy.
* Repeat `--share-file` to deliver one to eight attachments in order.
  A single file uses `ACTION_SEND`. Several files use `ACTION_SEND_MULTIPLE`.
  The transfer app supplies the stream URIs in `EXTRA_STREAM` and `ClipData`.
  Each URI points to a separate read-only copy. The receiving app needs
  to handle the action and common MIME type. Each attached file uses one
  unit of the session budget. For a single document opened for viewing,
  use `--open-file`.
* `--share-text` sends `ACTION_SEND`. `--view` and `--search` request
  `ACTION_VIEW` and `ACTION_SEARCH`. Links cannot grant file or content
  access. This mode uses a private shell pipe to send the request and
  checks the SHA-256 of the staged bytes.
* With no specified APK, a UTF-8 text file or text share opens in Notes.
  Its editor accepts up to 2,000 UTF-16 code units. The input file limit
  here is 8,192 bytes per text file. A group share may contain one PNG,
  JPEG or WebP of up to 6 MiB. Notes joins the text files with newlines.
  `--capture` checks the text and presence of an image preview where
  applicable, along with foreground ownership. Omit `--flow` and `--check-home` with these actions.

**Saving a copy.** In a visible session `--share-out` enables a destination
in Android's share sheet. Specify an existing, writable directory on the
Mac. In Android tap Share and choose **Save to Mac** (存到 Mac).
Expand the share panel if needed. Check the preview and size. Cancel
leaves the destination available. Confirm **Save copy** to save one
nonempty text or file of up to 6 MiB per boot. Wait for confirmation
from the Mac before closing the window. The terminal prints the path.

The receiver uses the private staged bytes for both preview and export.
It recognizes the case where a receiving app shares the original read-only
input back using Android's [caller URI permission check](https://developer.android.com/reference/android/app/ComponentCaller#checkContentUriPermission(android.net.Uri,%20int)).
The host checks the length and SHA-256 and creates a new random name with
mode 0600 in the opened directory. It never opens an exported file.
Plain text uses `.txt`, recognized image signatures select `.png`, `.jpg`,
`.gif` or `.webp`, and other data uses `.bin`. Only the saved file survives
normal exit. Automated capture and the one-click demo exclude this option.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-incoming.png" alt="Original Chinese document in Notes">
  <img width="23%" src="../../assets/bndroid-sdk-share-again.png" alt="Android share chooser with Save to Mac">
  <img width="23%" src="../../assets/bndroid-sdk-share-confirm.png" alt="Preview of the 109-byte text file">
  <img width="23%" src="../../assets/bndroid-sdk-share-ok.png" alt="Mac confirmed the write">
</p>

Fossify Gallery 1.14.3 requests full photo access, even with an input
URI. The session below held only the two sample photos. Both were
available after the Android permission choice. The exported WebP
matched the original 217,450 bytes. The text workflow above also
produced an identical 109-byte file. Cancelling a share and attempting
a second confirmed export produced no extra files.

<p>
  <img width="23%" src="../../assets/bndroid-sdk-read-editor.png" alt="TextPad in read-only mode">
  <img width="23%" src="../../assets/bndroid-sdk-gallery2-picture.png" alt="Cove opened in Gallery">
  <img width="23%" src="../../assets/bndroid-sdk-gallery2-confirm.png" alt="Image preview before confirmation">
  <img width="23%" src="../../assets/bndroid-sdk-apps-ja.png" alt="App library after switching the desktop to Japanese">
</p>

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
runs are marked explicitly. A failed foreground check records the last
completed step and, where available, a final frame from the target,
Home, Notes or the Android permission dialog. No APKs are retained in that record.

A plain APK capture checks installation, a foreground window belonging to
the app and return to Home. Use `--settle 10` for a longer wait, up to
60 seconds. A first screen alone is insufficient to establish usability.
A permission dialog can prevent a foreground assertion. Use the interactive
window for initial setup. The optional [flow format](APK_PREVIEW.md#opencalc-and-local-interaction-scripts)
additionally checks package, entry and install digest, finds an exact
Android accessibility resource ID and compares visible text after
actions. The SDK flow driver accepts ASCII letters, digits and spaces
for typing. Apps with custom surfaces may expose no accessible nodes.

With no APK or launch action, the capture driver taps the Notes icon, enters a draft,
goes Home and reopens the task. It checks the text and opens Android's
notification shade. With `--bndroid-keyboard` it also uses the on-screen
keyboard to enter the four writing systems. Add `--check-home` for the
extended desktop check. The driver switches language, changes wallpaper,
searches the app library and pulls up Recents using a drag and hold.
It checks the Notes card and restores the draft before saving. This
guided check accepts the notification prompt for the locally built Notes
app only. It queries revision history, reopens a search match and taps
the resulting Android notification. It also opens a live countdown
from Home, verifies the Notes receipt and checks it disappears after
opening the Android notification. It saves two further revisions to test
opening and dismissing the card from Home. This journey never grants
notification listener access. Use `--install` to include more launcher icons.

Devices with different system images may expose different launchers,
permissions and navigation implementations. Device attestation, DRM,
physical hardware, special accounts and unsupported native ABIs can
prevent individual applications from working. No universal application
compatibility is claimed.

The one-click demo with `--capture --check-home` additionally opens
the Split shortcut menu, removes the shortcut and swipes up on the
wallpaper. It finds the same package, adds it to the front, checks
dragging and cancellation when a neighbor exists, then opens the
four-part app and verifies [a saved and restored bill](../../assets/bndroid-sdk-bill.png).
The December 15 checks used the current top-left gesture, pulled the OS
shade above the live receipt and returned through an empty notification
list. The four complete sessions produced [244 verified images](../../../IMPLEMENTATION_STATUS.md#notification-gesture-corrections--december-15-2026).

The earlier Simplified Chinese (`run.JRviQW`) and Japanese (`run.dINPQ9`)
runs recorded 58 screens each. Both included dragging Split to the next
page and back. The Korean run (`run.6fR8Qw`) recorded 27 screens with
the stock keyboard and a shorter list of installed apps.

The earlier Chinese run `run.0wz_spfv` recorded 39 screens, including both pages
and the shortcut restored in first position. The Japanese run
`run.a3kht41l` recorded 37 screens without the optional reader. The English desktop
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
  --photo user/android-preview/assets/coast.webp \
  --photo user/android-preview/assets/alpine.webp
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
