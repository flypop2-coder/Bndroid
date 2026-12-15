# Android Activity preview

This guide describes the custom kernel. For an independent temporary
Android 16 emulator with Bndroid Home, use [menu option 30](ANDROID_SDK.md).
The two runtimes keep separate checks and data.

The [APK runner](../../../scripts/run-android-apk.sh) opens one signed application on
Bndroid in QEMU. It uses the [local SDK inputs and package admission checks](APK_BINDING.md).
Run one guest build at a time. Use trusted APKs on this experimental system.
The runner saves its receipts, screenshots and logs in a local
`.bndroid/art-runtime/check.*` directory. Avoid sharing that directory.

## Demo launcher

Double-click [Bndroid.command](../../../Bndroid.command) on macOS or start
it from a terminal. Type `?` or run `./Bndroid.command --guide` to read
the Chinese walkthrough offline. Its menu opens the SDK Paint Activity,
SDK Clock, SDK Contacts, SQLite notebook, JNI Counter, OpenCalc, 一起算, 临时名片, 本地留言板 or a trusted local APK. You can drag an APK
path or a [folder of base, feature and configuration APKs](APK_BINDING.md#configuration-apks)
into the terminal after choosing option 4. It also accepts a
[single-device APKS, XAPK or APKM](APK_BINDING.md#single-device-archives).
An [indexed APKS](APK_BINDING.md#indexed-apks) can contain multiple
device variants. Choose option 23 or use `--locale` with `en-US`, `zh-CN`,
`ja-JP` or `ko-KR` on `--demo`, `--inspect` and `--apk`. Use the same
tag for inspection and launch to keep the selected language splits consistent.
The guest publishes the locale to Android and the gesture overlay. Notes,
Counter, the contact card editor, bill splitter and local message board
include four sets of resources. Other APKs supply their own resources.
The SDK Contacts automated capture still uses its reviewed Chinese screen
positions. For other languages open Contacts interactively.
The Chinese button names used in this guide correspond to `--locale zh-CN`.
The launcher detects
HVF support on Apple Silicon and otherwise selects TCG. Set
`BNDROID_ART_ACCEL` to override this choice. The menu disables the crash
probe and always releases generated disk images after a normal exit.

```sh
./Bndroid.command --check
./Bndroid.command --demo paint
./Bndroid.command --demo notes
./Bndroid.command --demo counter
./Bndroid.command --demo clock
./Bndroid.command --demo bill
./Bndroid.command --demo address
./Bndroid.command --demo relay
./Bndroid.command --demo contacts
./Bndroid.command --inspect /path/to/trusted.apk
./Bndroid.command --apk /path/to/trusted.apk --capture
./Bndroid.command --suite
./Bndroid.command --suite --with-clock
./Bndroid.command --suite --with-clock --with-opencalc --with-bill --with-address --with-contacts
./Bndroid.command --history
```

Option 7 or `--inspect` uses the local SDK build tools to inspect an APK
without compiling the system, booting a guest or executing app code. It
shows the package, version, SDK levels, code and library counts, signer
and APK hashes, permissions, public MAIN candidates and supported request types. Inspection
checks the archive and signature. Only the guest can verify runtime
compatibility. APK files may total 128 MiB. Declared uncompressed entries
may total 384 MiB. The APKs plus extracted arm64 libraries may total 160 MiB.
Inspection prints all three measurements. The builder sizes the read-only
guest archive after adding runtime files and USTAR padding. In a single-app
session the 320 and 352 MiB archives use 1 GiB of RAM. An archive above
352 MiB uses a 640 MiB capacity and 2 GiB of RAM. Application page limits
remain the same across these sizes.

Option 4 runs the same inspection before launch. If aapt2 omits the desktop
icon in its summary, inspection can select a unique public MAIN + LAUNCHER
filter from the full manifest. The guest rechecks the component.
When several entry
points are available, select a number or press Enter for the default
icon. If there is no single default, the command line accepts
`--component org.example.MainActivity`. The build checks the inspected
digest again and rejects a changed file. The guest still verifies its
manifest, process, signer and component policy.

When capturing a local APK, the launcher waits five seconds after the first
frame to allow asynchronous content to load. Use `--apk /path/to/trusted.apk
--capture --settle 12` to wait twelve seconds instead. Supported delays are
0 to 60 seconds. If the first capture is still a single solid color, the
launcher waits up to 15 more seconds within its remaining budget. A crash,
exit or permanently blank frame fails the capture. Later steps require
the normal visual evidence. A supplied APK receives only the session exit key by
default. Add an explicit [interaction script](#opencalc-and-local-interaction-scripts)
to send taps and verify text.
Review the resulting screen to check for a splash screen or a dialog.
A successful capture alone cannot establish that an app's features work.

Option 5 or `--suite` runs the three built-in captures sequentially with
independent disks. The launcher checks the guest receipts, replays
the log checks, verifies screenshot hashes and requires the same Android
Framework build for all three. It prints a local `index.html` with 33
screens and links to Markdown and JSON results. The page reads PNGs from
their original local folders. Keep those folders alongside the report.

Add `--with-clock` for SDK Clock, `--with-opencalc` for the locally
supplied calculator or `--with-bill` for the [four-APK bill splitter](APK_BINDING.md#install-time-feature-modules).
Add `--with-address` for the [contact card](#temporary-address-book)
and `--with-contacts` for [Google Contacts](#original-sdk-contacts).
Use `--review` with the three existing capture directories and any
combination of the extra demos, in any order, to
repeat the verification and build a new gallery without starting QEMU.
The gallery reports whether the kernel hashes match, differ or are
unavailable on older runs. A second note shows whether each of the
reviewed applications used the same [factory flags](APK_BINDING.md#factory-feature-flags).
For each retained app manager executable the report compares its SHA-256
to the guest file manifest. Each card shows the verified prefix, or marks
the build as unverified if the executable is absent. A review can combine
captures from multiple app manager builds on the same Android Framework.
The eight demos now give 86 images. Counter v28 has two fewer
images than v29. Notebook v13 adds two keyboard images to the v9 set.
Relative to v9, v8 has three fewer images and v7 has seven fewer. The version 1 bill splitter
has four fewer than v2.
Replace the example directory names with the ones from your runs.

```sh
./Bndroid.command --review .bndroid/art-runtime/check.{tJKTlC,EGowVg,mlhXlU}
```

The launcher checks the presence of build tools and SDK files. Actual
builds still validate signatures, runtime sources and guest behavior.
Run only one guest build at a time, including when using the lower-level
commands below.

## Paired sessions

Option **25** launches the bundled notebook and JNI Counter in a single
2 GiB AArch64 guest. Use trusted offline APKs with different package names.
Both installations and the Framework files must fit the same 640 MiB
archive limit. The normal single-app configuration uses 1 GiB.

```sh
./Bndroid.command --demo pair --locale zh-CN --capture
./Bndroid.command --apk first.apk --pair-with second.apk --locale ko-KR
./Bndroid.command --apk first.apk --pair-notes --locale en-US
```

Wait for both applications to load. A long swipe up from the bottom
opens Home. The card above Search becomes available when the other
Activity has stopped and can be restored. Tap the card to change apps,
or use the dock icon to return to the current task. A short upward swipe
opens Recents. Scroll horizontally between the two live task previews
and tap the selected card. You can also swipe sideways along the bottom
handle in either direction to switch directly. The manager waits for the
outgoing Activity to stop before resuming its peer. A secure window
uses a placeholder. Sharing and document sheets never enter the thumbnail.
If the last frame still contains a sheet after dismissal, [Rust](../../../crates/bndr-handset/src/recents.rs)
requests a new app-only frame. A failed or incomplete draw keeps the
placeholder. Closing a task removes it from the session.
F12 requests normal Activity shutdown on both sides.

The [capture verifier](../../../tools/bndroid/src/pair) checks the demo
apps' screens independently of the input driver. It compares the two
editor lines at their actual font baselines in each locale, ignoring only
an intact blinking cursor at its expected insertion point. The text share
and both image shares each require a new sender frame before the switch.

The apps use UIDs 10000 and 10001 with separate temporary data, ART
processes, package catalogs, property areas and Binder service managers.
A native broker on each side submits frames. Only the active broker can
publish to the display or consume input. Each app sees its own package
and services. The pair has no shared installation database. Only run
two apps you trust with each other's copied text.
This experimental kernel does not provide a production isolation boundary.

### Copy text between tasks

1. In Notes enter `41` and press **Ctrl+A**, then **Ctrl+C**.
2. Swipe up to Home, open Counter and tap **Paste**. The count should be 41.
3. Tap **Add one** and **Copy**. Return to Notes through Home.
4. Press **Ctrl+A** and **Ctrl+V**. The editor should now show 42.
   **Ctrl+Z** undoes the paste.

Counter accepts numbers from 0 to 9999 written with up to four ASCII
digits. It leaves the previous count intact if the clipboard contains
other text. The [session clipboard](#session-clipboard) is also available
to other compatible APKs, including the calculator on Home.

### Share text directly

In Counter tap **Share** and choose **Send to Notes**. Notes opens
and appends the number on a new line, leaving your clipboard unchanged.
An existing draft is preserved. Notes rejects an insertion that would
exceed the editor limit of 2,000 UTF-16 units.

The sheet offers a second task for implicit `ACTION_SEND` with
`text/plain` when that task is stopped on its public launcher Activity.
Its Android manifest must accept the action, MIME type and DEFAULT
category without a permission. Only standard and singleTop launchers in
the primary app process are eligible. The receiver gets `onNewIntent`
with a single `EXTRA_TEXT` String, bounded to 8,000 UTF-16 units.
Apps that only process startup intents may ignore it.

### Share a file

In Counter tap **Share as image** and **Send to Notes**. A preview of
the numbered card appears below the draft. Tap the image to dismiss
it. Only text is included in saved revisions. A second image replaces
the first preview. A shared UTF-8 text file appends to the current
draft subject to the same editor limit and an 8 KiB input limit.

Paired apps can send one local `content://` stream of up to 6 MiB
through `ACTION_SEND` directly or inside an Android chooser. The sheet
supports PNG, JPEG, WebP, PDF and UTF-8 plain text. The receiver must
match that MIME type on its stopped launcher as described above. Notes
accepts the three image types and plain text. A PDF needs a different
receiver. Multiple streams, write grants and delivery to an arbitrary
component are unsupported. Any caption and original filename are omitted.

The sending task reads its own provider. The transfer retains one sealed
memory file. The receiving task gets a fresh private `content://` URI in
`EXTRA_STREAM` and `ClipData` with the read flag. `ContentResolver`
supports MIME lookup, display name, byte size and independent seekable
read-only opens. Each task can reopen its latest attachment until a
replacement or session shutdown. Existing open descriptors retain the
original data. The source URI and host filesystem stay private.
The receiver can copy the bytes, so share only with apps you trust.

To open an image in an installed photo viewer and send it to the bundled
notebook, run this from the project root with a local copy of Fossify
Gallery 52. Open Share in Gallery and choose **Send to Notes**.

```sh
./Bndroid.command --apk /path/to/gallery-52-foss-arm64-v8a-release.apk \
  --pair-notes --open-file docs/assets/bndroid-mobile-ui-home.png \
  --temporary-media --locale ja-JP
```

`--open-file` supplies a read-only snapshot to the first APK only.
`--temporary-media` is optional for viewers that accept a plain content
URI. For automated verification add `--capture --settle 26 --send-to-notes bottom_share`.
This clicks a visible Android control by resource ID, confirms the transfer
and checks the SHA-256 of the image read by Notes against the original.
Use a public test image. The check expects the original bytes and will
fail if the source app recompresses or transforms them. It returns to the
viewer and exits. No host export directory is used.

### Session options and capture

Both launch paths accept `--locale` and `--capture`. The first APK can
also take `--component`. Use the regular single-app mode for persistent
profiles, forwarded TCP, host export, contacts and custom
flows. Interactive sessions do not require a switch. Automatic capture
checks registration, process identities, lifecycle transitions,
disk and resource cleanup. A normal local pair produces five PNGs with
the two foreground apps, both Home screens and the restored first task.
With `--send-to-notes` the chooser replaces the first Home screenshot.
The bundled capture copies 41, types a new draft `alpine`, sends 41
to Counter via Paste and copies the incremented value back to the
end of the draft. It saves five additional frames to verify the source,
recipient, pasted text, undo and independently typed reference.
The next round trip shares 43 through the chooser, appends it to
the original draft and verifies that Paste still inserts 42. Five more
PNGs record this delivery. The last two round trips share cards for 44
and 45. Seven additional frames cover both share sheets, image previews,
the return to Home and the draft after dismissal. The receiver checks
the byte count, independent file positions, read-only mode, invalid path
and expiry of the previous URI. Captures and logs can contain private
data. Keep them private.

## Phone gestures

Choose option 22 or run `./Bndroid.command --demo gestures`. Type in the
notebook, then swipe up from the bottom and tap the card to continue.
Interactive APK windows offer the same controls. Coordinates below refer
to the 720×1600 image before QEMU window scaling.

In interactive sessions and the phone demonstrations the Android window
publishes a 56-pixel status inset and 48-pixel navigation inset. Edge-to-edge
apps can still use that space. The status line shows local time and external
power. Its corner taps reach the Android window. The shell suppresses the
line for full-screen windows, popups and the on-screen keyboard. Open the
[wallpaper notes](ANDROID_ARTWORK.md) for the three backgrounds and icon sources.

| Action | Gesture |
| --- | --- |
| Open Control Center | Pull from the top right. Drag brightness vertically. Use a shortcut, resume the current app or toggle reduced motion |
| Open notifications | Pull from the top left or middle. Use the compact controls, adjust brightness horizontally or read available alerts |
| Use the tools | Tap Timer for a countdown, World Clock for eight cities or Convert for ten unit pairs. Tap a running countdown at the top of Home to return to it |
| Change icon style | Tap Customize. Choose light, dark, clear or tinted with one of nine colors. Large icons hide labels. Reduce Motion suppresses the opening animation |
| Dismiss the panel | Tap below it, swipe upward outside the slider, or go back |
| Choose wallpaper or system language | Tap a shortcut on Home or in Control Center. Choose Prism, Alpine or Cove, English, 简体中文, 日本語 or 한국어 |
| See the month | Tap Calendar, then swipe left or right, use the arrows, or tap Today |
| Time something | Tap Clock, then Start, Pause or Reset. Elapsed time uses the monotonic clock |
| Rest | Tap the padlock in Control Center. Swipe upward to return to the current screen. This display cover has no authentication |
| Switch directly | In a paired session, drag at least 176 pixels horizontally along the bottom handle |
| Browse paired apps | Swipe horizontally across the cards in Recents, then tap a card to bring that app forward |
| Back | Drag inward from the left or right 30 pixels. Back closes the panel, keyboard or dialog first, then reaches the Activity |
| Show Recents | From the bottom 48 pixels, swipe up 166–479 pixels, or swipe farther and hold still before releasing |
| Go Home | From the bottom 48 pixels, swipe up 480 pixels or more and release without pausing |
| Use Home | The dock opens the current app, calculator, Recents or Control Center |
| Search | Swipe down in the middle of Home, tap Search above the dock or press Ctrl+F. Type on the screen or a hardware keyboard. Tap a row or press Return for the top match |
| Browse apps | Swipe left or up from the wallpaper for App Library. Tap the field to search, or swipe right to leave |
| Calculate | Tap numbers and operations, then =. Copy puts the result on the Android clipboard. Swipe in from the edge to go Home, open the app and use Ctrl+V |
| Return from a task card to Home | Tap outside the card or swipe up from the bottom handle |
| Resume | Tap the card or press Esc on the overview screen |
| Close the page | Swipe the card up more than 280 pixels. A child Activity can return to its caller |
| End the session | Press F12. Wait for the terminal to confirm cleanup |

<p>
  <img width="31%" src="../../assets/bndroid-android-shade.png" alt="Control Center">
  <img width="31%" src="../../assets/bndroid-android-overview.png" alt="Paused notebook">
  <img width="31%" src="../../assets/bndroid-android-resumed.png" alt="Restored draft">
</p>

The Android session has its own Home with a live clock, localized
calendar, the current application icon and a calculator. When the app
supplies an icon, the launcher reads its installed drawable. Recents
shows the actual stopped Activity with its draft. Secure windows and
secure dialogs hide their thumbnail. Home and the calculator run in
the display adapter. They use no extra Android task or host clipboard.
Control Center changes the shell appearance and display brightness.
The separate [offline desktop](../../DEMO.md) runs without an Android SDK.

Search includes the current app, the other live app if available, and the
local tools. Try `wor` for World Clock, `rili` for Calendar or an app's
package name. The editor supports English, Pinyin, Kana and Hangul. The
search term belongs to the launcher. The app's composing span, saved
revisions and clipboard are outside the search index. Clearing the field
restores the grid. Enter on a query without matches leaves it open.
F3 toggles the software keyboard. Back returns to Home.

<p>
  <img width="30%" src="../../assets/bndroid-session-library.png" alt="Chinese session app library">
  <img width="30%" src="../../assets/bndroid-session-search.png" alt="Calendar found with a Pinyin shortcut on the Japanese desktop">
  <img width="30%" src="../../assets/bndroid-session-search-result.png" alt="Calendar opened from the result">
</p>

The single APK session has one card. [Paired sessions](#paired-sessions)
have two cards and share a display language, wallpaper, theme and software
brightness. A language change updates the system UI immediately. Start the
session with `--locale` to choose the application's resource language.
The calculator uses
12 significant decimal digits and immediate operations. Tap the keys or
use the number row, keypad, +, −, *, /, %, Backspace and Enter.
AC or C resets the calculation. Ctrl+C copies the displayed result.
Its memory and clipboard contents are local to this boot.
There is no recovery of unsaved UI state after process death.

`./Bndroid.command --demo gestures --capture` types an unsaved draft,
checks that a short swipe cancels, opens and dismisses the shade, parks
the Activity and restores it. A longer swipe requests Home through
Android's `Activity.moveTaskToBack(true)`. The script opens Control
Center on Home, returns to the dock, calculates 6 × 7 using a mix of
touch and physical keys and copies the result to the Android clipboard. It returns to the original app, pastes,
undoes, then types the two digits as a separate reference for the screenshot.
It finishes by dismissing the task card. The check covers pointer and
keyboard events, manager acknowledgements, Activity callbacks and guest
frames.

Use `--apk /path/to/app.apk --capture --check-home` to exercise Home, the
shade, Recents and task restoration with a local APK. Choose a stable root
screen and add `--settle 15` if needed. The check compares the main screen
region before and after the round trip. It sends no typing to the app.
A screen with continuous animation, a new Activity or a modal that
intercepts the system edge may need manual inspection. Other scripted
captures keep the full touch area for app interactions.

## File picker

Choose **26** or use the following commands.

```sh
./Bndroid.command --demo picker --locale zh-CN
./Bndroid.command --demo notes --picker-file /path/to/a.txt --picker-file /path/to/b.jpg
./Bndroid.command --apk /path/to/app.apk --picker-file /path/to/example.pdf
```

Tap the folder in Notes. Select up to one supported picture and several
plain text documents, then tap Open. Text is appended to the draft in
selection order. Tap a selection again to remove it. Drag down or use
Cancel to return without changing the draft. Saving a note saves text
only. You can also use Up, Down, Space, Enter and Esc in the file sheet.

The temporary package accepts up to eight unique regular files, 8 MiB
per file and 16 MiB combined. File types are inferred from extensions.
Photos, video, text and other recognized MIME types are filtered by the
requesting app. Notes accepts UTF-8 text, PNG, JPEG and WebP and has a
2,000 UTF-16 unit limit including the original draft.

The picker handles implicit Android OPEN_DOCUMENT, GET_CONTENT, PICK_IMAGES
and media PICK requests for a result. It never enumerates the Mac filesystem.
Only use this feature with an app you trust to read **all** supplied files.
The adapter and app share a process. Files, names and typed text might appear
in local screenshots, logs or app data. Avoid sensitive inputs.

## Editable documents

Choose **28** to run the unmodified [TextPad 1.31.4 release](https://github.com/maxistar/TextPad/releases/tag/v1.31.4).
Place the official `TextPad-v1.31.4.apk` in `.bndroid/demos/`.
The launcher verifies the APK digest and signer. The repository does not
redistribute the application. Use the release APK for this automated
example. Other builds can use the regular `--apk` path.

```sh
./Bndroid.command --demo textpad --locale en-US
./Bndroid.command --demo textpad --capture
./Bndroid.command --demo edit --capture
./Bndroid.command --demo textpad --edit-copy /path/to/source.txt --save-to /path/to/output
./Bndroid.command --apk /path/to/app.apk --documents
./Bndroid.command --apk /path/to/editor.apk --documents --picker-file /path/to/source.txt
```

Type text. Press Ctrl+S and choose Save in the Android sheet. Edit and
press Ctrl+S again. Apps using ACTION_CREATE_DOCUMENT get a private
seekable content URI. Fresh files can be opened again during this session.
Imported files stay read-only. Use Save As to write a new copy.
`--documents` allows up to eight total slots with at least one reserved
for a new document. They share the guest's temporary private storage
budget with other app data. A normal exit discards these files.

Use `--edit-copy PATH` on a trusted local APK or the TextPad demo
to edit **one existing file** of up to 6 MiB. In TextPad, tap ⋮,
then **Open**, select the file and confirm. The popup uses the
Framework's visible display frame and a standard Android list adapter.
ACTION_OPEN_DOCUMENT creates a private, seekable copy after confirmation.
The supplied Mac path never becomes a writable path in the guest.
This mode uses a single slot and does not support creating a second
document. Ordinary `--picker-file` inputs remain read-only. The
automated `--demo edit` uses only the bundled example. To open other
files, use an interactive session and avoid sensitive data.

<p>
  <img width="23%" src="../../assets/bndroid-edit-menu.png" alt="TextPad overflow menu">
  <img width="23%" src="../../assets/bndroid-edit-open.png" alt="Editable copy selected">
  <img width="23%" src="../../assets/bndroid-edit-original.png" alt="TextPad displaying the existing note">
  <img width="23%" src="../../assets/bndroid-edit-rewritten.png" alt="Edited document">
</p>

To keep **one** new or changed document, add `--save-to /path/to/existing/directory`.
The launch authorizes that APK to export a single file. Only enable this
for trusted apps. The output is limited to 6 MiB and gets a new random name.
The original Mac file and app-suggested name are never used as a write
target. Finish editing before pressing F12. Wait for the launcher to print
the saved path. The host validates the temporary volume and file length
and digest before creating a private file. A copy with the original
digest and length produces no export. The export is unencrypted.
Arbitrary local APKs require interactive confirmation. Only the pinned
TextPad workflow can automate saving to a specified directory.

## Notifications

Choose **27** or run `./Bndroid.command --demo notifications`. Save a note
twice, then pull down from the top. The latest saved revision replaces
the previous one. Tap the notification to return to the note or swipe
it sideways to dismiss. Scroll vertically within the notification area
to browse more items. Clear removes dismissible notifications.

Use `--apk /path/to/app.apk --notifications` for a trusted APK that declares
POST_NOTIFICATIONS. The normal session leaves posting disabled. The
guest displays plain titles and text for the active package. It supports
only immutable local broadcast actions. There are no notification sounds,
remote views, network push, host notifications or background launch rights.
The notification list disappears when the guest exits.


## Open an app with a request

Menu option 18 opens the SDK Contacts quick-contact Activity directly
with a typed contact URI. It uses the three fictional vCards in the
repository. No account, network or Mac address book is involved.
Choose option 14 to start in the list instead.

```sh
./Bndroid.command --demo contact-card
./Bndroid.command --demo directory --search ada
./Bndroid.command --demo notes --share-text '周六去图书馆，带上借书证。'
./Bndroid.command --inspect /path/to/trusted.apk
./Bndroid.command --apk /path/to/trusted.apk --view 'example://item/123'
./Bndroid.command --apk /path/to/trusted.apk --share-text 'Meeting at 2'
./Bndroid.command --apk /path/to/trusted.apk --search 'ada'
```

Use `--demo contacts --vcard /path/to/contacts.vcf --search ada`
to query your own temporary cards. With no imported cards,
`--demo contacts --search ada` starts with an empty address book.
A direct search skips the scripted list navigation in capture mode.

The last three commands illustrate separate requests. Use an action
and URI the installed app actually handles. A package can expose a
matching Activity without a launcher icon. For multiple candidates add
`--component` and the fully qualified name. Inspection filters candidates
by action, DEFAULT category, type, scheme and authority. The guest
checks the complete Android filter including path rules before launch.

| Option | Initial Android Intent |
| --- | --- |
| `--share-text TEXT` | ACTION_SEND, text/plain, Intent.EXTRA_TEXT |
| `--search QUERY` | ACTION_SEARCH, SearchManager.QUERY |
| `--view URI` | ACTION_VIEW with data. Add `--mime-type TYPE` for typed data, including local contact records |

The total UTF-8 request including its action name, separators and MIME
type is limited to 8192 bytes. Use a lowercase scheme and concrete
lowercase type. File, intent, data, javascript and android.resource
schemes are excluded. This starts one installed app. It does not
choose among apps, fetch URLs, import files, grant permissions to
content providers or publish host services. The normal network and
temporary contacts options still apply.

The notebook accepts up to 2000 UTF-16 units. A share opens a draft.
Press Save to add a version. With `--capture` and a temporary notebook,
the launcher taps Save, Clear and Restore and checks the returned
text against the original. A named profile skips these automatic taps.
Profiles remain bound to their installation digest. A newer APK
cannot reopen an earlier build's profile. Use a fresh profile name
to keep the earlier records intact.

History groups requests by action and payload digest. A digest is
not encryption. Commands, guest files, logs, images and optional local
profiles may reveal the input. Use only non-sensitive examples.

## Share from an app

Use launcher option **24**, drop an existing output folder into the
terminal and write a note. Tap the arrow in the top bar. **Copy in
Android** puts plain text on this session's clipboard. **Save to Mac**
queues the displayed content. Press F12 and wait for the terminal to
print the new file's path. Closing the sheet after queuing leaves that
export pending. To cancel before queuing, swipe down, press Esc or tap
the dimmed area. Option 23 selects English, Simplified Chinese, Japanese
or Korean. Without an output folder, the copy action still works.

```sh
folder="$(mktemp -d)"
./Bndroid.command --demo notes --locale ja-JP --share-out "$folder"
```

With a trusted local APK, use `--apk /path/to/app.apk --share-out "$folder"`.
The foreground Activity can launch an implicit `ACTION_SEND` directly or
inside `ACTION_CHOOSER`. The local sheet accepts plain text up to 8,000
UTF-16 code units or a single `content:` stream from a provider in the
app process or the exact [document snapshot](#open-a-read-only-file).
It reads the stream once and previews decodable images. No outside
process receives access to the original stream. The [paired file action](#share-a-file)
sends a read-only copy to a compatible receiving Activity in the guest.
It runs separately from host export.
Explicit recipients, multiple attachments, `file:` URIs and general
cross-app routing are outside this implementation.

An export session uses a fresh temporary disk. The host opens the chosen
directory before boot. The guest receives a boolean and can queue one
nonempty file up to 6 MiB, subject to free space in the 8 MiB volume.
The host checks the completed Android lifecycle, sealed volume, exact
slot, size and SHA-256 before writing. It chooses a new random filename,
uses exclusive creation with mode `0600` and never opens the result in
another application. Text is UTF-8. PNG, JPEG, WebP and GIF signatures select image
extensions. Other streams receive `.bin`. There is no saved app profile.
The export option cannot be combined with TCP forwarding, temporary
contacts, a saved profile or a custom interaction script.

Only enable this with trusted APKs. The sheet runs **inside the app
process**, so enabling export gives that process the ability to supply
a file. The confirmation UI and log entries are not a security boundary.
Keep the directory private and avoid sensitive inputs. Captures include
the preview, and logs contain sizes and hashes. The optional
`--capture --share-action ID` mode taps the indicated first-screen
control and confirms export automatically. It also copies plain text
inside the guest. Use it only with an app and screen you have reviewed.

The notebook is now version 15. Prior saved versions stay bound to
their original APK. Use a fresh profile name when switching versions.

## Open a read-only file

Choose 19 to open a UTF-8 text file in the notebook. Press Enter at
the file prompt to use the [sample](../../../fixtures/art-runtime/notes/example.txt).
Option 20 accepts a trusted APK followed by a file. If more than one
Activity can display the content, choose a candidate by number.

```sh
./Bndroid.command --demo notes --open-file fixtures/art-runtime/notes/example.txt --capture
./Bndroid.command --apk /path/to/viewer.apk --open-file /path/to/photo.jpg
./Bndroid.command --apk /path/to/viewer.apk --open-file /path/to/book --mime-type application/pdf
```

The launcher reads one nonempty regular file of up to 8 MiB. Symbolic
links are rejected. It chooses the MIME type from the extension or
uses a concrete `--mime-type` supplied by the caller. The type identifies
which Activity to select. It does not validate the format or install a
decoder. The chosen app needs to handle ACTION_VIEW for that type and
a content URI. The file must fit alongside the APK and the runtime in
the selected temporary system image.

The file is copied to read-only guest storage. The original directory
is never mounted. The app gets the original display name, the size,
the MIME type and access to all the bytes. Apps may retain copies in
a named profile. Use trusted apps and avoid sensitive documents, since
logs, captures and application data may survive the session. TCP
forwarding is disabled for this launch mode.

Some gallery applications also check Android's media permissions
before using even a single URI. Add `--temporary-media` explicitly
for an image or video. For apps targeting API 33 or later, the session
can grant the declared READ_MEDIA_IMAGES and READ_MEDIA_VIDEO permissions
after verifying their platform definitions. The isolated provider
lists just one record under external and external_primary. Basic
ID, display-name, MIME and media-type equality queries are supported.
Unsupported filters yield no rows. Neither write permission nor
general filesystem access is granted. The host Photos library is
never queried.

The launcher checks both file and display-name digests again during
assembly. Android verifies the installed copy before publishing the
session provider. History distinguishes the provider being ready from
the app actually opening the file. An open descriptor alone does not
prove the app rendered or processed the data correctly.

The notebook accepts up to 2000 UTF-16 units of plain text, with an
optional UTF-8 BOM. It opens the text as a draft. Save creates a
notebook revision without overwriting the original file. A temporary
`--capture` verifies the saved text after Clear and Restore.

## Native PDF reader

Place the [MuPDF mini 1.28.5a build from F-Droid](https://f-droid.org/packages/com.artifex.mupdf.mini.app/)
at `.bndroid/demos/com.artifex.mupdf.mini.app_270.apk`. The launcher
checks both the signed APK and the fixed [sample PDF](../../../output/pdf/field-notes.pdf).
It makes no APK download. Choose **32** in the menu or run

~~~sh
./Bndroid.command --demo reader --locale zh-CN
./Bndroid.command --demo reader --capture
./Bndroid.command --apk .bndroid/demos/com.artifex.mupdf.mini.app_270.apk --open-file /path/to/document.pdf
~~~

Tap right for the next page and left for the previous page.
For the fixed demo only, `--capture` sends two taps. The report verifies
a read-only document open, the native library load, both pointer
sequences, new application frames, the page illustrations and the
presence of title and body text. A single static first frame fails.
This check covers a local two-page PDF. Passwords, form edits, printing,
large books and multi-touch zoom have no coverage here.

The APK profile includes the Android SDK image's `libstdc++.so` in
its checked public library set. Older caches are extended from that same
image. The application, signer and original native library stay unchanged.
The [SDK device](ANDROID_SDK.md#one-click-demo) can also run this example.

| Input | SHA-256 |
| --- | --- |
| APK, version code 270 | `1a8a97cc9c8e8647b60d8c0f22eb3693d2d494a8982cc881e6fbef5b45830d6a` |
| APK signing certificate | `a886f9238d09334766adb32d161fe7ad42ae5786a34b8de6a48ea28ffa973b6e` |
| Two-page document | `e687ceae30324b279a36224936f07c8e238d130c8daa6801bab82435e21e548d` |

<p>
  <img width="28%" src="../../assets/bndroid-reader-lake.png" alt="First PDF page in MuPDF mini">
  <img width="28%" src="../../assets/bndroid-reader-cove.png" alt="Second PDF page after tapping the right edge">
</p>

## Temporary photo album

For option **29** download the arm64-v8a APK for
[Fossify Gallery 1.14.3](https://github.com/FossifyOrg/Gallery/releases/tag/1.14.3)
to `.bndroid/demos/gallery-52-foss-arm64-v8a-release.apk`. The launcher
checks the signing certificate and APK digest. This demo launches the
original gallery with a new album containing both desktop wallpapers.
Tap outside the optional file-management prompt. Select **Show all** and
open a thumbnail. Swipe from the left edge to return to the grid.
Use `--capture` for a [guided run](APK_MATRIX.md#photo-album).

```sh
./Bndroid.command --demo album --locale zh-CN
./Bndroid.command --demo album --capture
./Bndroid.command --apk /path/to/gallery.apk --photo /path/to/a.jpg --photo /path/to/b.png
```

For your own session, specify one to eight separate files. Each must be a
regular JPEG, WebP, PNG or GIF up to 8 MiB, with a combined limit of 16 MiB.
File signatures are checked, but malformed content may still fail to decode.
The target app must target API 33 or later and declare READ_MEDIA_IMAGES.
The app gets this permission, plus READ_MEDIA_VIDEO and ACCESS_MEDIA_LOCATION
if declared. There is no video in the album. The app can read every original
byte including any embedded coordinates. It gets neither device location
nor management of external storage. Use trusted APKs and non-sensitive
pictures. Logs and screenshots can remain on this machine.

The MediaStore provider exposes only the numbered files under
`/storage/emulated/0/Pictures/Bndroid`. This guest path is read-only.
Folder listings, collection and item queries, media type detection and
read-only file opens are supported. Some Android filters and gallery
actions, including permanent edits and deletion, are unavailable.
Use this option independently from the single-file `--open-file` mode,
profiles, paired apps, network forwarding and export.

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
and **清零** resets it. Above 1, confirm with **确认清零** or press Esc to keep
the count. Tap **查看详情** to open the private DetailsActivity,
then press Esc or tap **返回计数器** to resume counting on the original screen.
**加一并返回** sends an updated value back to the root Activity.
For a larger increment, open **选择增量**. The third Activity previews the
new totals for steps of 1, 5 and 10. Select a step to change the button
on the details page. Esc dismisses the picker without changing the step.
Tap the updated button on the details page to apply the change. The picker
also shows the Shanghai time using Android's TextClock. Capture checks its
time-format observer and receiver registration and release on both visits.
The Counter also checks content notification filters, a cancelled alarm,
replacement and delivery of an elapsed-time alarm, a partial wake lock,
a thermal callback and its own process identity. The Notes capture checks
that a wake lock request without a manifest declaration is denied.

Use Tab and Shift+Tab to move forward and backward through controls, the
arrow keys to move by direction, and Enter to press a focused button.
The first navigation key can move focus to the default control. A touch
switches the display back to touch mode.
Give the QEMU window focus and press F12 to finish
the session (Fn-F12 on some keyboards). The preview also expires after about
ten minutes. Closing QEMU directly interrupts the cleanup checks.

| Option | Last observed operation |
| --- | --- |
| No mode | Application creation and synchronous finish-attach reply |
| `--notes` | Build and sign the notebook app. Defaults to window mode |
| `--activity` | MAIN/LAUNCHER through start and an ordered main-thread callback |
| `--window` | Resume, software display, pointer and keyboard input |
| `--capture` | Resume, capture the guest scanout and finish via Esc (Counter) or F12 |
| `--component CLASS` | Select an exported, permission-free MAIN entry by its fully qualified name. Defaults to --activity if no mode was given |
| `--native` | Use the Counter build containing `libcounter.so` with any mode |

Pass a signed APK or a folder with base.apk and its matching splits in place of `--native` to try a
different app. The original file is never rewritten. With no path, the
runner builds a Java Counter by default. The two Counter variants differ in
how they compute an increment.

A successful run prints `framework-apk-passed` and the evidence directory.
Open `summary.json` for the package name, APK hash, selected checks, resource
cleanup, disk hash comparison and diagnostics. Capture saves `activity.png`.
The Counter adds `increment.png`, `details.png`, `returned.png`,
`steps.png`, `large.png`, `small.png`, `chosen.png`, `kept.png`,
`updated.png`, `confirm.png`,
`retained.png` and `reset.png`.
Before sending any taps, the Counter
capture uses Tab, Tab, Shift+Tab, Enter, Down and Enter. It checks focus,
increments and resets through the actual buttons, and then switches to
touch input. Capture opens Details twice. Back cancels
the first visit and keeps 1 on screen. The second visit opens the picker,
[switches ranges twice](#reusing-the-foreground-activity), chooses 5,
opens the picker again and cancels. The details screen retains
the step of 5 and returns 6 to the root through onActivityResult. Capture
checks both parent windows, the count region, private file readback,
request codes, lifecycle order and ten rejected requests. At 6 it opens
the reset PopupWindow, uses Back to retain the count, opens it again and
confirms by touching a control in the separate decor tree.
Screenshots come from QEMU's RAM framebuffer.
Hashes in the receipt refer to the saved PNG files. A single uniform image
cannot pass the capture check. The check rejects a process crash even after
a successful first frame.

## Package-directed activities

The [step picker](../../../fixtures/art-runtime/app/StepActivity.java)
in Counter is private. Its caller can open it by action without
knowing the class name. The [manifest](../../../fixtures/art-runtime/app/AndroidManifest.xml)
declares the action in a filter with the DEFAULT category.

```java
Intent pick = new Intent("org.bndroid.counter.PICK_STEP").setPackage(getPackageName());
pick.putExtra("count", value).putExtra("session", session).putExtra("routed", true);
startActivityForResult(pick, 71);
```

In `./Bndroid.command --demo counter`, tap 加一, 查看详情, 选择增量
and 5. The first picker opens by action. Open the picker again and press
Esc. The second call uses the class directly. The previous choice of 5
stays selected. Tap 加 5 并返回 to see 6 on the parent page.

The package must be the caller's own. The parser uses Android's filter
matching for an action with no data, MIME type or supplied categories.
The action must be unique among default handlers and use an ASCII
letter followed by up to 254 letters, digits, dots, underscores, dollar
signs or hyphens. MAIN retains its separate launcher rules. The target
must already be eligible for explicit navigation. Resolution and list
queries use the same record as startup. Scalar extras, result codes
and the immediate caller's identity survive the round trip. A disabled
component can appear with MATCH_DISABLED_COMPONENTS but cannot start.
Action-only resolution has no resolver UI or cross-app dispatch.

## Reusing the foreground Activity

In the Counter, tap 查看详情 and 选择增量. Tap 切换到 20、50、100 and
then 切换到 1、5、10. Each change uses `startActivity` to give the top
Activity a new Intent. It pauses, receives `onNewIntent` and resumes
with its original task, caller and View hierarchy. Select 5 and apply
it. Both calls to `onActivityResult` still go to the original callers.

A same-package target declaring `android:launchMode="singleTop"`
receives an Intent in place when already on top. An explicit component
can request the same behavior with `FLAG_ACTIVITY_SINGLE_TOP`.
Without another navigation flag a target below the current Activity
opens as a new instance. The usual eligibility, token and extras checks
still apply. Reuse requires a negative request code.

### Returning to the task root

If the installed launcher uses [singleTask](https://developer.android.com/guide/components/activities/tasks-and-back-stack),
an Activity in its task can start it again. The manager removes the
child screens and delivers `onNewIntent` to the original launcher.
When that launcher is already on top it simply pauses, receives the
Intent and resumes. The target sees the effective `FLAG_ACTIVITY_NEW_TASK`,
the original extras and any matched package action.

The same route can return to a singleTask main screen that replaced
the splash Activity. The initial forward must be a local start with
ordinary task affinity, no nested Intent and no result request. Once
resumed, the requested component must still be the live root. Missing roots, reordering this launcher and starts affecting a
pending result are rejected. Other components cannot use
`FLAG_ACTIVITY_NEW_TASK` to create tasks. Cross-process resolution and
`singleInstance` are outside this profile.

### Replacing the task

A foreground Activity can explicitly request
[`FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_CLEAR_TASK`](https://developer.android.com/reference/android/content/Intent#FLAG_ACTIVITY_CLEAR_TASK).
The old windows are destroyed from the top down, including duplicate
instances. A new Activity with a fresh token becomes the only root,
including when it has just replaced itself. A currently absent target
can also become the root.

Both the destination and the existing root must use the package's
default affinity and ordinary document mode. The request must be local,
without a result or nested start. The manager refuses to discard any
pending result. No other app or task can be cleared.

### Returning to an earlier screen

For explicit destinations in this task, the Rust manager searches from
the top. A missing target opens normally. A start that would lose a
pending result or transfer it to another caller is rejected.

| Flags | Result for an existing target |
| --- | --- |
| `FLAG_ACTIVITY_REORDER_TO_FRONT` | Move the same Activity to the top, deliver a new Intent and preserve the other windows in their original order. |
| `FLAG_ACTIVITY_CLEAR_TOP` | Remove the intervening windows and replace a standard target. Clear takes priority over reorder. |
| Clear with `singleTop` or `FLAG_ACTIVITY_SINGLE_TOP` | Deliver to the original target after removing intervening windows. |

`FLAG_ACTIVITY_NO_ANIMATION` may accompany these operations. The
[navigation APK](../../../user/android-runtime/README.md#run-and-verify)
covers both paths with the same text assertions on the SDK and the
custom kernel. See the Android [Intent flags](https://developer.android.com/reference/android/content/Intent#FLAG_ACTIVITY_REORDER_TO_FRONT).

## Local content addresses

An already resumed Activity can send a `content://` address directly
to an eligible Activity in its own process. For example, the contact
card uses this call to open [its detail page](../../../fixtures/art-runtime/address/DetailActivity.java).

```java
Uri saved = ContentUris.withAppendedId(Contacts.CONTENT_URI, contact);
startActivity(new Intent(Intent.ACTION_VIEW, saved, this, DetailActivity.class)
        .putExtra("starred", favorite));
```

The address must name an enabled provider installed by this app or the
opted-in temporary address book. The child reads the record through
ContentResolver with the same permissions as the parent. This adds no
new access. The recipient can read the original action, address and
scalar extras. VIEW, EDIT and an omitted action are accepted. Android
and legacy QUICK_CONTACT actions are constrained to the contacts path. The
address does not select a destination. It must have an explicit target,
a path-only content URI of up to 1,024 encoded bytes, no MIME type,
identifier or fragment, and no URI grant flags. The only
query supported is `directory=0` on the local contacts authority.
Cross-package dispatch, URI-based implicit resolution, startup handoff
with data and returning a URI in an Activity result are still unsupported.

## Application panels

The [panel host](../../../user/android-preview/PanelHost.java) presents
up to eight additional application decor trees on display 0. The adapter
installs a process-local WindowManager facade for Activity and application
contexts. It delegates ordinary queries, checks the owning Activity token
for a subwindow and refuses system windows. A paused or finishing
Activity may still clear flags on its own primary decor during onStop.
No guest process receives a new device handle.

The window roots measure and lay out their Views with Android gravity.
The software renderer clips each tree to its frame and composites it over
the parent. Each gesture stays with the selected target through release.
Focusable panels can consume Back. Nonmodal panels may request an outside
touch. Closing or parking an Activity also detaches or hides its panels.
System surfaces, other displays, transition timing, drag and drop and
global window management remain out of scope.

## Original SDK Contacts

Option 13 runs the unmodified Google Contacts APK from the local SDK
image. The [Rust SDK reader](../../../tools/bndroid/src/sdk_image/originals.rs) reads
the product partition without mounting it and verifies the APK digest.
The APK is staged in a temporary directory. The guest checks the package
signature and opens the public MAIN alias
`com.android.contacts.activities.PeopleActivity` with Chinese resources.
Each run opts into a new [temporary address book](#temporary-address-book).

```sh
./Bndroid.command --demo contacts
./Bndroid.command --demo directory
./Bndroid.command --demo contacts --vcard /path/to/example.vcf
./Bndroid.command --demo contacts --capture
```

Allow time for the initial layout. Option 13 starts with 尚无联系人.
Option 14 (`--demo directory`) opens the same app with
[three fictional contacts](../../../fixtures/art-runtime/contacts.vcf).
Select 整理 to see this device's options, then 通讯录 to return to the
list. In option 14, click the search field and type `ada`. Ada Chen
should be the only match. Press Backspace three times to clear the
query. Use the arrow at top left to leave search, tap Ada Chen and
wait for the phone and email to appear. The app opens a fragment within
the list Activity. Press Esc to return to the same list. F12 ends the
session. Phone, video, SMS and email actions have no external handlers.

The [capture check](../../../scripts/android_contacts.py) uses the three
sample cards by default. It verifies the selected tabs, changed content
and restored list in `activity.png`, `organize.png` and `contacts.png`.
It then focuses the search field, types and clears `ada` using the
virtual keyboard and saves `search.png`, `filtered.png` and `cleared.png`.
It leaves search, opens the first contact and returns. The last three
images are `list.png`, `detail.png` and `returned.png`. The checks combine
provider reads, AppSearch initialization, input frames and visible
content for this APK and display size. With an explicit `--vcard`,
capture runs only the two tab checks and skips sample interactions.

The app queries role membership and the default SMS package. Both
[queries](../../../user/android-runtime/manager/README.md#roles-and-spelling) use
the offline user. The app still logs a missing Play Store. The Google editor,
settings, in-app file picker, ringtones, login and sync have no passing workflow.
Use option 12 to create, edit, find and delete a contact in the separate
repository example. Its data never crosses into options 13 or 14.

### Import selected vCards

Use `--vcard /path/to/file.vcf` with `--demo contacts` or `--apk /path/to/trusted.apk`.
This enables a temporary address book for that run. A local APK must
declare READ_CONTACTS. The app can read the imported information, even
when it has no write permission. Use fictional data for demos. The
launcher never reads the host address book.

The [reader](../../../scripts/android_vcard.py) accepts one regular UTF-8
file of up to 512 KiB with complete vCard 3.0 or 4.0 records. Each
requires one FN. It accepts up to eight plain TEL and eight EMAIL
properties per card, including grouped labels, folded lines, typed
values and simple `tel:` numbers. It ignores other fields, including
photos and notes. It does not fetch URLs. Binary, quoted-printable,
non-UTF-8 and malformed selected fields fail the import. The normalized
payload must fit 96 KiB, 256 cards and 2,048 data rows.

The guest rechecks the payload digest and [imports all rows](../../../user/android-preview/ContactImport.java)
in a SQLite transaction before the provider becomes available to the
app. The launcher records counts and a SHA-256 digest. Temporary images
are removed on exit. Screenshots and application logs can retain visible
or logged contact details. Keep the local evidence private. The SDK
app's own file picker and export functions are separate from this host
import path.

## Local message board

Choose 17 or run the first command below. Wait for the signed
[Android client](../../../fixtures/art-runtime/relay/MessageActivity.java)
to appear, edit the sample message and press 发送. The server assigns an
eight-character receipt. Change the draft without sending it, then press
读回. The dark panel shows the original message and receipt. The footer
shows both service names and cumulative app traffic. F12 ends the guest
and both services. Use sample text because screenshots and
application logs may remain on disk.

```sh
./Bndroid.command --demo relay
./Bndroid.command --demo relay --capture
```

The [launcher](../../../scripts/android_relay.py) starts two HTTPS
services on random ports on 127.0.0.1. Android reaches each service
through its own [TCP mapping](APK_BINDING.md#multiple-services). The
demo uses the local `openssl` command to create a temporary issuer
and a server certificate covering both names. Only the public issuer
certificate enters the APK. The app trusts that issuer for the two
exact names and disables cleartext traffic. The services share one
UTF-8 message in memory. No request leaves the Mac.

For each action the app registers a [default network callback](APK_BINDING.md#virtual-android-network),
waits for availability, capabilities, link properties and unblocked
status, then unregisters. It compares the callback to current and
legacy connectivity queries. It resolves both service names through
the returned Network and checks them against the two host routes.

Sending posts the text to `https://board.bndroid.test/message`
using the default URL connection. Reading uses Network.openConnection
to issue GET at the same URL. The server replies with a 302 redirect
to `https://read.bndroid.test/messages/<receipt>`. Android follows
the redirect automatically. Both GET sockets must bind to the
network returned by the callback. Each service requires its own
TLS SNI name and HTTP Host header.

The capture sends 你好，Bndroid and checks the issued receipt and
returned text on screen. It compares the three requests, TLS versions,
system certificate count and [TrafficStats](APK_BINDING.md#traffic-accounting)
with the app, kernel and host records. The initial frame, receipt and
final reply are saved as screenshots. The `relay.json` file records the
receipt and server events for offline replay in the local history.
This optional capture runs separately from the default suite.

## Temporary address book

Menu option 12 opens [临时名片](../../../fixtures/art-runtime/address/CardActivity.java).
Each launch gets an empty local address book. Type a name, phone and
email or choose 填入示例. Press 保存名片 to store the three fields.
Choose 修改示例 to change the sample name and phone number, or
edit the fields yourself. Save again, use 收藏 to mark the contact
or 查询 to search by name. Tap 详情 on the saved card to see the
last committed values. Either 复制 button copies its field to the
[session clipboard](#session-clipboard). Tap 返回名片 to return to
the editor. Unsaved changes remain in the editor. 删除 asks for
confirmation. 取消删除 preserves the entry. The UI edits one card
and the provider can hold more.

Version 3 also checks [roles and spelling](../../../user/android-runtime/manager/README.md#roles-and-spelling)
through Android's public services before showing the first frame. This
profile has no default dialer and no spelling provider. Name and email
fields can query the active spelling subtype as the editor gains focus.

```sh
./Bndroid.command --demo address
./Bndroid.command --demo address --capture
./Bndroid.command --apk /path/to/trusted.apk --temporary-contacts
```

The last command opts in for one trusted local APK. The default launcher
grants no contacts permissions. With the option enabled, Android must
verify a platform READ_CONTACTS declaration. The parser checks
WRITE_CONTACTS and GET_ACCOUNTS separately. The local provider checks
writes even for its own UID. There are no accounts, host contacts, SIM
entries or internet connections. The guest discards all contacts when
the process exits. Logs and screenshots remain on the host. Use fictional
values for demonstrations.

The [provider](../../../user/android-preview/LocalContacts.java)
uses Android ContentResolver, ContactsContract, SQLite and registered
content observers. A RawContact maps to one aggregate. Local data rows
can hold names, phone numbers and email addresses. Up to 256 contacts
and 2,048 data rows are available. Each batch accepts up to 128 operations.
Android assigns back references within the batch and an error rolls back
the entire transaction. Only committed changes send notifications.
Supported paths include contact lists and IDs, raw contacts, data,
name filters, filtered `_count` queries, address book index extras,
normalized phone lookup, local directories and status. The example
checks the aggregate ID by number and rejects stale matches after
editing and deleting the sample.
Account sync, aggregation, photos, device profiles, remote directories
and general ContactsProvider compatibility remain open.

In `--demo notifications` open Clock from Home and start the stopwatch.
Return Home to see the elapsed time in the status area. Tap the time in the
center to reopen Clock. Resetting the stopwatch clears this indicator. The
stopwatch uses the monotonic clock and is local to this session.

## Temporary notebook and keyboard

    BNDROID_ART_ACCEL=hvf scripts/run-android-apk.sh --notes
    BNDROID_ART_ACCEL=hvf scripts/run-android-apk.sh --notes --capture

The [notebook](../../../fixtures/art-runtime/notes) targets Android 15
(API 35). It starts with a focused multiline Android EditText on the
Android 16 runtime. Type with the physical keyboard or [tap the editor](#touch-keyboard). 保存 commits the note
to the current session, 清空 clears the editor, and 读回 restores the last
saved text. 上一版 and 下一版 move through the most recent 20 saves.
These actions replace the editor contents. Save a draft before navigating
away. Each operation closes the database and a fresh connection reads the
selected revision. Option 2 releases the private files on exit. Option 15
[keeps saved versions](#keep-files-between-launches) locally and opens
the latest one on startup. Notes versions 12 and later include all four languages.
Each new APK has a different installation digest, so its saved profile is
separate from earlier builds. Changing the locale alone keeps the same
Notes APK and profile. Save the editor before pressing F12. Wait
for 已保存应用文件 in the terminal before starting another session.
Avoid sensitive or irreplaceable data.

The editor portion of the capture sends 37 keys and shortcuts. The first line is
copied, deleted and pasted. After a line break and a Backspace correction,
the capture opens Pinyin, cancels one spelling, types `nihao`, changes pages
and selects 你好. It cuts both lines, pastes them, undoes the paste and redoes it.
Six taps save the first line, save the completed two-line version, clear,
restore and navigate in both directions. The
host checks that the candidate strip is visible before selection, then
compares Latin letters, digits and Chinese text separately without the
blinking cursor. The capture build checks the full text of both versions
after separate commits, rolled-back deletes and database reopens. It
requires WAL mode and a successful SQLite integrity check. The kernel
reports aggregate lock and mapping counts for the same application PID.

The same keyboard path is available to focused Android text editors in
other previewed applications. Android's InputManager exposes a virtual US
keyboard (ID -1) and a touchscreen (ID 0) on the software display. The
preview validates the reported X/Y ranges and key support before drawing.
The original PhoneWindow uses the virtual KeyCharacterMap for menu panels.
The display broker owns the keyboard and sends key presses and repeats to
the focused app. The adapter reads that same map and calls the
editor's Android InputConnection for printable US keys, Shift, Caps Lock,
line breaks, Backspace, Delete and Ctrl+A. Ctrl+C/X/V and Ctrl+Z/Y go to
the focused View as shortcut events. Android's TextView checks the selection,
password transformation and editability before copying or cutting. Its own
undo history handles Ctrl+Z and Ctrl+Y. Navigation uses Android KeyEvents. The adapter checks focus before each keystroke.
Android manages editor connections on focus changes and restarts. The
preview drops its reference on a change of editor, pause or teardown. App output and screenshot files can contain text.
The broker reports counts and frame sequence numbers without raw key codes.
The broker omits touch coordinates from interactive window sessions.
Automated captures retain coordinates, logs and images for replay.
Keep all such records private.

### Find a saved version

In option 2, save two or more versions and tap 查找版本. Enter a word
or prefix, then tap 搜索. Leave the field empty to list all saved
versions. Newer entries come first. Tap a result to load that saved
version into the editor. Tap 返回草稿 to keep the current draft.
Selection replaces unsaved text. Save it first if you need it.

The [search page](../../../fixtures/art-runtime/notes/VersionSearchActivity.java)
uses Android AppSearch on API 31 and above. It builds a private index
from the current SQLite history and asks for one hit per page. Selecting
a hit fetches its document by ID, checks its contents and returns just the
revision ID to the editor. The editor reopens SQLite to read the text.
A search error leaves the stored revisions intact. The
[temporary service](../../../user/android-runtime/manager/README.md#temporary-appsearch)
is limited to this app and process. Its simple word splitting does not
provide language-specific segmentation.

Notebook v9 capture adds three taps and three keyboard events after
the touch keyboard exercise. It opens 查找版本 (`versions.png`), types
`bnd` and searches (`matches.png`), then selects the second result
(`found.png`). The two rows come from separate AppSearch pages.
The editor must show the same text pixels as the first SQLite revision.

### Touch keyboard

In a foreground session, tap a focused editable area or press **F3**
(Fn + F3 on some Macs). The keyboard uses the application's Android
InputConnection. A touch outside the keyboard reaches the application.
A gesture starting inside stays with the keyboard through release.
Dragging off a key cancels it. A focus change or Activity pause discards
uncommitted Pinyin and finishes inline kana or Hangul. Tap the downward
chevron to hide the keyboard. Esc
cancels a pending spelling first, hides the keyboard on the next press
and then resumes normal Back behavior.

| Control | Action |
| --- | --- |
| Language row | Choose ABC, 拼音, 日本語 or 한국어 while no spelling is pending |
| Language key beside 123 | Cycle through the four layouts |
| Shift | Uppercase the next letter |
| 123 / ABC | Switch between numbers and letters |
| #+= | Switch symbol pages |
| Space | Select the first Pinyin choice, cycle Japanese choices or insert a space |
| Backspace | Erase spelling, selected text or one preceding Unicode code point |
| Enter | Accept the current Japanese choice, commit Pinyin spelling, add a line or request the editor's action |

The [keyboard](../../../user/android-preview/TouchKeyboard.java)
occupies the edge opposite the insertion point on the 720 × 1600
display. An open keyboard can cover app controls. Close it to reach
them. Password fields are excluded. Numeric and phone fields start on
the number page. Composition is disabled for email, URL and numeric
fields. In its bottom position the keyboard publishes the occupied area
through Android WindowInsets.Type.ime(). The keyboard alone takes 448 px,
the language row adds 76 px and a candidate strip takes 182 px in place
of the row. The app decides how to apply the inset. For a low caret the
floating keyboard near the top does not reserve bottom space.

In a foreground software window, Android's InputMethodManager can request
the keyboard with `showSoftInput` and dismiss it with `hideSoftInputFromWindow`.
An app that opts out of automatic display on tap can still request the
keyboard explicitly. Use F3 for manual control. Only the focused main-thread
editor is served. Scripted local APK flows keep automatic opening disabled.
The preview cannot install a system IME or access the host IME or clipboard.

After both SQLite revisions have been checked, Notebook versions 8–12
exercise 17 taps for Latin input, correction and Pinyin. Versions 13 and later
exercises 33 taps, including Japanese and Korean before dismissal.
The app checks the resulting text and reports its own keyboard insets.
The final mixed edit is left unsaved before the history search.

Notebook v14 opens the keyboard when history search gains focus, labels
the return key for search and hides the keyboard before displaying results.
The capture build requests an input restart before opening. It checks
the app's active editor and insets, keyboard pixels and focus on return
to the original editor.

### Japanese and Korean

Press **F4** to type Japanese romaji. The first choice is hiragana and
the second is katakana. Some readings offer additional offline word
choices. For example, type `nihongo` to choose にほんご, ニホンゴ or 日本語.
Use an apostrophe to separate a syllabic n before a vowel or y, as in
`shin'you` for しんよう. A hyphen inserts ー. Tap a choice, press its number,
or cycle with Space and confirm with Enter. The strip supports up to 40
letters and separators at once. It has no sentence segmentation or
predictive dictionary.

Press **F5** for the Korean two-set layout. Shift selects tense consonants
and the alternate vowels ㅒ and ㅖ. Typing `gksrmf` produces 한글. A vowel
following a final consonant moves the appropriate consonant to the next
syllable. Backspace removes one input key from the composing syllable.
Switch modes or type a separator to finish it. Repeat F4 or F5 to return
to ABC. Esc cancels an unfinished conversion.

### Typing Chinese

Focus a plain text field and press **F2** (Fn + F2 on some keyboards) or
**Ctrl + Space** if the host forwards it. A 中 indicator appears. Type
`nihao`, then press **Space** or **1** to enter 你好.

| Key | While composing |
| --- | --- |
| 1–5 or click a candidate | Commit the selection and keep any remaining syllables |
| Left / Right, minus / equals or click ‹ / › | Move between pages |
| Backspace | Erase the last letter |
| Enter | Insert the spelling as typed |
| Esc | Discard pending letters before Android Back |
| F2 | Discard pending letters and switch to the physical US layout |

Use `v` for ü and an apostrophe for explicit syllable boundaries, as in
`lv` and `xi'an`. Shift and Ctrl shortcuts interrupt composition. Tapping
outside the keyboard and candidate strip cancels the spelling. Moving focus to another editor
discards the input state. Password, URI, email and numeric fields are
excluded. A candidate is sent through the editor's real Android
InputConnection only on selection. Pending spelling stays in the preview
and is visible in screenshots. The preview logs mode changes and selection
events without the text.

The [dictionary](../../../user/android-preview/PinyinData.java) includes
6,763 GB2312 characters and a short phrase list. It accepts up to 24
letters and separators, without tones, adaptive ranking or network lookup.
For uncommon words, select one syllable at a time. Normal builds consume
the checked-in table. Maintainers can regenerate it with
`python3 scripts/generate_pinyin.py` when ICU 78.3 uconv is available on
PATH. See [Unicode-3.0](../../../LICENSES/Unicode-3.0.txt).

### Session clipboard

Use Control on Mac keyboards. The guest has its own clipboard for one
plain-text item. It is separate from the Mac clipboard. The app can read,
replace and clear it using Android ClipboardManager. Activities within
a task share the current clip. In a [paired session](#paired-sessions)
the foreground app and Home can also copy text to the other task. A
background app sees an empty clipboard and cannot change it. On return,
its registered listeners receive a single update for changes made away
from that task. The guest discards the clip when the session ends.
ClipData, package and attribution fields together must fit in 64 KiB.
Rich text, URIs, Intents and files are unsupported.
A rejected write leaves the previous value in place. The capture build
checks a Unicode round trip, rejection of HTML, the clip description,
three change notifications and the empty state after clearing.
The gallery retains support for older 16-image runs without these checks.

### Text toasts

After saving a revision, look for a short confirmation above the controls.
Apps can show and cancel plain-text Android toasts on display 0. Up to
five fit in the session queue. Each message is limited to 4096 encoded bytes
including its TextUtils fields. The overlay shows up to two lines without
changing focus. Custom toast windows are unavailable. This default
notebook session has no notification grant.

Apps can create, query and delete [session notification channels](../../../user/android-runtime/manager/README.md#session-notification-channels).
These metadata records are limited to 16 ungrouped channels and 48 KiB
per app. They cannot bypass Do Not Disturb or enable notification posting.
To try an immutable broadcast action, use the [notification demo](#notifications).

The notebook capture cancels a long toast and lets a short one expire.
It checks both callback pairs against the displayed frames, compares the
second toast with the clean editor and saves `toast.png`. The gallery
also accepts older 19-image runs that predate the overlay.

## Local Android broadcasts

The guest parses categories and bounded URI and MIME constraints on
dynamic registrations. Its data-free broadcasts cannot match filters
that require a scheme or MIME type. This includes sticky power queries.
Use `Context.registerReceiver` with an action-only IntentFilter and
`Context.RECEIVER_NOT_EXPORTED`. Each custom action starts with the app's
package name and a dot, for example `org.example.notes.SAVED`. Send an
ordinary unordered broadcast with the same action and an optional
`setPackage(getPackageName())`. Each matching receiver gets a separate
Intent on its Android handler. Repeated registrations share one delivery.
`unregisterReceiver` removes all actions registered by that receiver.

Actions are ASCII names up to 255 bytes. Extras use the same bounded
scalar Bundle format as Activity results. There is no cross-app delivery,
implicit manifest resolution, data URI matching, protected custom broadcast,
result callback or sticky app event. The guest remains the sole source of
the battery snapshot and minute tick.

An optional plain broadcast directed at another package can finish with
zero recipients. This covers apps checking for a companion app at startup.
The destination must be a distinct valid package name. Only a non-system
dotted action and optional include/exclude-stopped flag are accepted in
that case. No payload is forwarded or delivered locally.

### Explicit manifest receivers

In a foreground session, an explicit broadcast can target an enabled
BroadcastReceiver in the same package and process. The receiver must have
no component permission. The base APK and verified install-time code
features may supply the receiver. The guest accepts up to 64 such targets. The original ActivityThread instantiates the class and runs its
callback on the main thread. A receiver can have no action, or an action
from the app's namespace. An optional printable ASCII Intent identifier
without spaces can contain up to 255 bytes. The identifier and component
are part of the PendingIntent identity. Data URI and MIME matching remain
unsupported. An explicit target never also triggers a dynamic registration.

### Deferred broadcasts

Use `PendingIntent.getBroadcast` with `FLAG_IMMUTABLE` and a local action
or an explicit manifest receiver as above. The preview supports `send()`, `send(code)`, `cancel()`, creator
and type queries, `FLAG_NO_CREATE`, `FLAG_UPDATE_CURRENT`,
`FLAG_CANCEL_CURRENT` and `FLAG_ONE_SHOT`. Calling `AlarmManager.set`
with `RTC` or `ELAPSED_REALTIME` schedules an inexact, one-time broadcast
while the guest runs. Setting the same token again replaces its deadline.
`AlarmManager.cancel` removes only the scheduled delivery.

The session can hold 32 tokens. Activity and service senders, mutable
operations, fill-in data, completion callbacks, exact broadcast alarms,
device wakeups, persistence and delivery outside this app remain unavailable.

## User profile

Each session runs as Android user 0 with an empty account list and no work
profile. AccountManager supports read-only discovery, including asynchronous
queries by feature. CrossProfileApps exposes no target users. Synchronization
is off. Apps that request the normal READ_SYNC_SETTINGS and READ_SYNC_STATS
permissions can inspect the corresponding empty state. Host accounts are
never imported into the guest. UserManager returns just the current user
and RestrictionsManager exposes no managing administrators or restrictions.
UiModeManager matches the resource configuration on display 0 with normal
phone mode, light theme and default contrast. AppWidgetManager exposes
an empty host and provider list. Pinning, placing and rendering launcher
widgets are unsupported.

PackageManager can change a declared component's enabled setting for this
session. Counter checks that disabling a secondary Activity excludes it from
regular resolution, MATCH_DISABLED_COMPONENTS finds it, and clearing the
override restores normal navigation. See the [manager limits](../../../user/android-runtime/manager/README.md#empty-user-profile-and-component-overrides)
for installation and process restrictions.

## Local Android services

In a foreground window or capture, an app can start, stop and bind an
ordinary Service from its own package and process, including an
[installed code feature](APK_BINDING.md#install-time-feature-modules).
Use an explicit
component Intent with optional scalar extras. Bind with BIND_AUTO_CREATE
or bind an already started service. Each instance accepts eight distinct
ServiceConnection objects. New connections share the published Binder.
Only the first Intent supplies onBind arguments. Services end within the
temporary session, including any that return START_STICKY.

The JNI Counter tests repeated starts, an outdated stopSelfResult, a
stop followed by an immediate restart, shared Binder reads, onRebind and
onNullBinding. One service stays active during navigation. The manager
waits for its onDestroy callback before finishing the root Activity. A
foreign component and the permission-protected JobService are declined.
Foreground-service requests, special execution flags, action resolution,
cross-process binding and persistent work remain unsupported.

## Original Android 16 SDK Paint demo

The local SDK image contains a signed application with several public
MAIN activities and no launcher icon. Its Paint Activity is useful for
checking AndroidX startup, custom Views and continuous pointer input.

    BNDROID_ART_ACCEL=hvf bash tools/bndroid/host.sh sdk-demo --app paint --window
    BNDROID_ART_ACCEL=hvf bash tools/bndroid/host.sh sdk-demo --app paint --capture

Draw in the white area. Press F12 to finish. The second command saves the
initial screen and a second capture after a virtual tablet stroke. It
checks the actual down and up positions and changed pixels in three
separate regions of the canvas. The SDK helper is pinned to the APK hash
in emulator build BP41.250916.009.A1 / 14246511. It uses dump.erofs to
read the system partition without mounting or modifying it, checks the
hash and passes a temporary intact APK to the regular signature verifier.
The app runs as an ordinary UID 10000 application, without system privileges.
Only this pinned demo accepts the automatic stroke. Local APK captures
receive no taps unless a matching script is supplied.

For an eligible public MAIN entry that has no launcher icon, use the
fully qualified Activity name from the manifest. Supply an APK you trust.

    scripts/run-android-apk.sh --window --component org.example.MyActivity /path/to/local.apk

## Original SDK Clock

Option 8 opens the unmodified Google Clock 7.5 app from the local SDK
product partition on the same software display. The date and time come
from Android's clock and locale configuration. Wait for the digits to
appear beneath the toolbar before selecting a tab. Choose 秒表 to use
the stopwatch. F12 ends the session. Keep using a separate alarm for
real reminders. The guest has no background wakeup, audio or persistent
alarm storage. Google Play services and the store are unavailable.

    ./Bndroid.command --demo clock
    ./Bndroid.command --demo clock --capture
    BNDROID_ANDROID_LOCALE=en-US BNDROID_ANDROID_TIMEZONE=UTC ./Bndroid.command --demo clock

Clock, Contacts, OpenCalc, the contact card editor, bill splitter and
message board default to `zh-CN`. Local APK sessions default to `en-US`.
The override accepts all four supported language tags. A zone name from the host's
`/etc/localtime` symlink is used only if it exists in the verified Android
tzdata index. Otherwise the default is UTC. An explicitly requested
unknown zone fails before boot. No host zone file is copied. The parser
and first Activity each report the effective configuration for review.

Capture uses the real virtual tablet after matching the installed APK
hash, certificate, package, Activity and tab positions. It checks the
clock view, opens the stopwatch, starts it, samples the digits twice,
pauses and compares two visible nonzero readings at least a second
apart, allowing for the blinking display. It then checks reset,
visits the timer keypad and returns to the clock. This produces eight
images. The three default demos plus Clock have 38 images. The regular `--apk` path
does not run this sequence.

The foreground session does not execute background jobs. JobScheduler
declines schedule and enqueue requests. Its pending lists are empty.
ShortcutManager reports that no launcher accepts pinned or dynamic
shortcuts. The Counter exercise checks this policy through the SDK.
Clock can continue after its indexing request is declined.

The kernel defers initially read-only mappings of immutable rootfs files
of at least 1 MiB in APK sessions. This keeps large font collections,
DEX and resources from consuming a physical frame for each untouched
page. The guest still reserves the page tables. Faults copy from the
verified file into a zeroed frame with the current mapping permissions.
The final page can contain a partial file, and pages beyond it stay
unmapped. MAP_POPULATE retains eager loading. The guest memory and
resident page limits are unchanged.

## OpenCalc and local interaction scripts

Option 10 opens the original [OpenCalc 3.2.1 release](https://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1).
Place the 2,298,891-byte upstream file `OpenCalc.v3.2.1.apk` in
`.bndroid/demos/` on the host. This is a local test input under
[its upstream license](https://github.com/clementwzk/OpenCalc/blob/v3.2.1/LICENSE).
The launcher does not download it. No third-party APK or source is distributed
with this example. The [four taps](../../../fixtures/art-runtime/opencalc.json)
pin the package, public MAIN component and release SHA-256. The launcher
also checks the certificate fingerprint
`21050fd6d36798d9758b6ca5202aeb50a5bbbdc756141d94e36f6c8c168c0959`.
Using a different version or distribution requires a separate review.

```sh
./Bndroid.command --demo opencalc
./Bndroid.command --demo opencalc --capture
./Bndroid.command --suite --with-clock --with-opencalc
./Bndroid.command --apk .bndroid/demos/OpenCalc.v3.2.1.apk --capture --flow fixtures/art-runtime/opencalc.json
```

The first command opens an interactive window with no automatic taps.
Capture sends four real tablet presses. It waits for the calculator's
input field to show 6, selects multiplication, checks that the preview
after 7 reads 42 and verifies the input field after equals. The adapter
only observes Views. It never calls a button listener or changes a field.
The guest display stays on and unlocked. The Activity can change its own
show-when-locked and turn-screen-on preferences without affecting the host.

To check another trusted APK, start with `--inspect`. Set the script's
`package`, `component` and `install_sha256` from the inspection.
Use the aggregate digest for feature or configuration APKs. A tap names
one clickable resource entry in `tap`. Optionally specify `expect` with
a TextView resource `id` and exact `text`. The last step requires an
expectation. In a previous ordinary capture, the application's startup
log may list clickable names in `PREVIEW_CONTROL` records. For text
fields use the resource names from the application's layout. A different
public MAIN entry also needs `--component` on the command line.

A `type` step names a visible, focused editor. The host sends actual
virtual keyboard events. Each step needs a text assertion. For plain
text, supply 1–48 Latin letters, digits or spaces. Optional `ime` values
are `pinyin` (1–24 lowercase letters), `kana` (1–40 lowercase letters
and hyphens) and `hangul` (1–46 two-set keys, including shifted keys).
Pinyin and kana require a candidate number from 1 through 5. Choose a
candidate available for the spelling. Each step returns to ABC. The
limit is 48 key presses per step and 96 per script, including mode
shortcuts and selections. For example, start with an empty editor.

```json
[
  {"type":"body","text":"BN ","expect":{"id":"body","text":"BN "}},
  {"type":"body","ime":"pinyin","text":"nihao","candidate":1,"expect":{"id":"body","text":"BN 你好"}},
  {"type":"body","ime":"kana","text":"nihongo","candidate":3,"expect":{"id":"body","text":"BN 你好日本語"}},
  {"type":"body","ime":"hangul","text":"gksrmf","expect":{"id":"body","text":"BN 你好日本語한글"}}
]
```

Put the array in the `steps` field. Use only sample text. The original
JSON contains the input and the screenshots can display it.

Use a UTF-8 JSON file up to 16 KiB with 1–16 steps and up to 256 Unicode
characters per expected value. The capture accepts a single visible,
enabled, clickable View for each tap. A visible application panel, missing
button, duplicate ID, hidden result or unmet expectation prevents the next
tap. Password-transformed fields are excluded. Compose semantics, WebView
content, custom canvas regions and scrolling off-screen are outside this
adapter. Each control waits at most 12 seconds and each typed character
waits up to eight seconds for a new frame within the capture deadline. A timeout attempts to save a local diagnostic image.

The host binds the script to the inspected install and sends the guest
control names, lengths and digests in the plan. Actual input is sent as
keyboard events. The guest computes the text
digest locally after frame presentation. The report rechecks the script
digest, app process, input sequence, display updates and file hashes.
History separates each script from a plain capture of the same app.
These checks assume a trusted APK and host. An app can control its own
View hierarchy and log messages. Screenshots and logs may expose private
information, and short text digests are guessable. Use sample input only.

## Compare local runs

The launcher displays the last observed startup or teardown stage on failure.
History cards and JSON also include the peak number of allocated worker
threads and any requests rejected at the limit, when the guest records them.
A request to start an Activity can appear before the first frame. Failed runs
retain these observations and never receive a verified feature label.

If an application finishes before presenting a frame, the controller
can still wait for all four lifecycle acknowledgments and process cleanup.
History labels this outcome 首屏前退出 (`apk-closed-before-frame`).
The command exits unsuccessfully and does not count a visible launch.
A runtime crash takes precedence. When the Framework reports that none
of the requested permissions could be requested, the launcher shows
that observation separately. It grants no additional permissions.

An app can draw a blocking message and exit cleanly. The report keeps the
runtime result separate from reviewed blockers. A blocker requires an exact
match on the install digest, component and verified capture digest. The
launcher returns a nonzero result on those captures and history excludes
them from passes. Missing optional services in the log alone never trigger
this classification. Unreviewed first frames still require visual inspection.

Choose option 9 or run `./Bndroid.command --history` to rebuild a searchable
local index without booting QEMU or reading the SDK. It checks APK identity,
the Framework receipt, capture hashes and successful guest completion.
Each new `.bndroid/art-runtime/history.*` directory contains a standalone HTML
view, a Markdown table and `history.json`. The view links to screenshots in
their original directories. It does not include raw app logs. Keep these
reports private when the package names or screens are sensitive.

The default view selects the newest receipt by local summary modification
time for each installation digest, package, entry point, Framework build,
factory flag digest, locale, time zone, execution mode, temporary contacts profile, import
digest and interaction script. SDK Contacts tab checks, sample searches
and plain captures are grouped separately. Earlier runs without Aconfig
storage have their own group. A missing XR package is recorded separately
from a failure to read platform storage.
Select all records to see earlier attempts. Filter by target API, mode, outcome or diagnostics. Diagnostics
are counted separately for passing and failing runs. A warning alone does
not establish a cause. Incomplete receipts and identified native termination
probes are listed separately. No missing run is inferred to be a success.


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
private provider queries, file checks, JNI, Activity start, frame presentation,
window attachment, keyboard input, verified taps or strokes, navigation, results and
Activity shutdown. The JSON includes full hashes, target SDK, build fingerprint and
Linux call count where available. Diagnostics group observed Binder calls,
syscalls, missing services, fatal exceptions and signals. Some calls are
optional. The report omits raw app messages. It still identifies packages
and builds, so review it before sharing.

## Implementation and limits

* A short-lived parser running the original Framework builds an explicit
  MAIN intent, ActivityInfo, configuration, task bounds and a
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
  [Instrumentation APK](../../../user/android-preview). Its target comes
  from the verified package snapshot. The app's ActivityThread runs the
  Activity on its main Looper. The [software window](../../../user/android-preview/SoftwareWindow.java)
  constructs an Android 16 ViewRootImpl and dispatches decor attachment,
  focus, window insets, global layout, pre-draw and detachment. Current
  and maximum WindowMetrics use the full portrait display. At startup,
  the available region covers the whole frame. Showing a docked keyboard
  updates the attached root and dispatches IME insets before layout.
  The static display metrics stay unchanged.
  The root has a local
  default window session. It never joins the system WindowManager.
  The adapter suppresses the optional hardware allocator prewarm during
  root construction. Its manual traversal draws the original Android
  Views into a software Bitmap. The adapter depends on private Framework
  interfaces from this exact image.
* A size-sealed shared buffer crosses Binder. The broker authenticates
  profile, UID and PID, and exclusively owns the display and input grants.
  It consumes virtio pointer packets. The adapter dispatches MotionEvents
  through Activity.dispatchTouchEvent, including down, move and release.
  The main Looper runs click callbacks before the next frame. The input
  service registers one client on display 0. The broker supplies the physical keyboard.
  The adapter disconnects the decor and releases the shared buffer before
  the broker exits. The broker also waits for a verified Activity destroy
  callback. Init then terminates the remaining app process under supervision.
* F12 asks the resumed Activity to finish. Esc sends Android Back to
  the current Activity, which can consume it. An unhandled Back returns
  through the Android request-finish callback. The manager schedules
  the original pause, stop and destroy transactions one at a time.
  Their acknowledgements must match the running app, task and launch.
* A foreground Activity can call `startActivity(new Intent(this, Page.class))`
  for an eligible target in its own package. The manager admits up to seven
  nested visits from up to 24 enabled same-process destinations with
  standard or [singleTop](#reusing-the-foreground-activity) launch mode.
  The active root may also use [singleTask](#returning-to-the-task-root).
  Private targets are available to their own app. Aliases, required
  permissions and unscoped implicit starts remain unsupported.
  A [package-directed action](#package-directed-activities) can select
  a unique declared default handler. Direct starts can also include
  a [local content address](#local-content-addresses).
  When opening a child, the caller stops and keeps its View tree. On child destruction the
  immediate caller restarts and receives focus again.
* `startActivityForResult` supports a nonnegative request code and a
  component or package-directed start. A child can use `setResult` with a code and
  an optional data Intent containing only extras. The immediate caller
  receives `onActivityResult` before resume. Launch and result extras
  accept up to 32 scalar values in 16 KiB, including strings, booleans,
  int, long, float and double. Keys have at most 128 UTF-16 code units,
  strings 4096. Nested Bundles, parcelables, descriptors, URI grants,
  and cross-package dispatch are excluded.
* A launcher can explicitly start a same-package Activity in onCreate
  and finish before it has a window. This one-time handoff allows a copy
  of the original MAIN Intent with scalar extras. The manager confirms
  the original Activity's destruction before starting the new root.
  The [task policy](../../../user/android-runtime/manager/README.md#same-package-navigation)
  keeps subsequent starts and result recipients tied to live tokens.
* System WindowManager registration, SurfaceFlinger, GPU surfaces, native
  input channels, multitouch, system IME, multiple tasks,
  background execution, general services and networking remain open.
  Timing, insets and animations can differ from system-composited windows.
  Apps requiring remote providers, on-demand features or other missing services
  may fail. `full_android_apps` stays false.

## Keep files between launches

Each boot uses a fresh temporary disk. By default all app files
disappear on exit. To carry files into the next guest, choose option
15 (notebook), option 16 (local APK), or the same profile name twice.

```sh
./Bndroid.command --demo notes --profile default
./Bndroid.command --apk /path/to/trusted.apk --profile work
```

The menu uses `default`. Profile names have 1 to 32 lowercase ASCII
letters, digits, hyphens or underscores and begin with a letter or digit.
Use another name to start fresh. A profile contains separate files for
each package. File restore requires the exact signing certificates
and installed APK set. Changing an app version, selecting a different
set of splits or rebuilding the APK may require another profile. The
runner refuses to replace an incompatible or broken save. The feature
supports trusted local APKs, Notebook, OpenCalc, SDK Clock and Paint.
It cannot be used with temporary contacts or vCard import.

Save inside the app first, then use F12 to finish. Wait for the
terminal to confirm that the files were saved. Closing QEMU directly,
losing power or a failed launch can lose the current session's changes.
The checkpoint is taken after supervised process shutdown. There is
no guarantee an app has finished all asynchronous writes. Android
services, permissions, jobs, clipboard contents, open descriptors and
unsaved UI state do not persist.

The [host runner](../../../scripts/android_checkpoint.py) stores an
unencrypted binary file at `.bndroid/app-files/<profile>/<package>.bnfiles`.
Use only sample data. The kernel restores it before the application
starts, using the original file mode, modification time and data for
each linked file and directory. Shared mappings are included and private
mapping edits are excluded. Storage stays within the same 8 MiB page
budget and 256 entries. File names remain inside the binary container.

The runner locks each slot, validates a SHA-256 checksum and supplies
the data through a private boot input. After shutdown it reads one fixed
transfer buffer using QMP. Its address and size come from the matching
kernel ELF on the host. It verifies file structure, byte and entry
limits, package ownership, generation, application lifecycle and
unchanged disk before atomically replacing the previous file. The
checksum is for accidental damage. Anyone with write access to this
host account can modify a save. This prototype provides no encryption,
anti-rollback protection or migration between versions.

### Reproduce a cold restart

Run `python3 scripts/check-android-checkpoint.py` from the repository
root. The script builds the signed interactive Notebook once and uses
two new guests. It enters `Bndroid 42`, saves it, appends ` demo` and
saves again. The second launch checks both revisions with Previous
and Next. The script removes its own random profile and retains the
run reports. The final marker is `APK_FILES_ROUND_TRIP_OK`.

For [OpenCalc 3.2.1](#opencalc-and-local-interaction-scripts), use a
new profile so the history contains a single calculation. Use the
same name for both commands.

```sh
./Bndroid.command --demo opencalc --profile calc-example --capture
./Bndroid.command --apk .bndroid/demos/OpenCalc.v3.2.1.apk --profile calc-example --locale zh-CN --capture --flow fixtures/art-runtime/opencalc-history.json
```

The first guest calculates 6 × 7. The second guest only opens the
history panel and checks that the result is 42. The profile remains
available for an interactive launch with `--demo opencalc --profile calc-example`.

## Temporary application files

The target Application runs as UID 10000. Its immutable launch profile names
the admitted package. Only that process has the two package directories
under /data/user/0 and /data/user_de/0. The /data/data alias refers to the
first directory. The same process has emulated storage beneath
`/storage/emulated/0/Android/{data,obb,media}/<package>`. The paths
`/sdcard` and `/storage/self/primary` refer to this primary volume.
Context exposes external files, cache, OBB and media directories.
With [XAPK expansion files](APK_BINDING.md#xapk-expansion-files), the
package OBB directory contains immutable files from the boot archive.
Without expansions the same directory uses the private writable volume.
The volume and Android parent directories are read-only. A different package,
a different user and shared locations such as Download are outside the
mount. Files can move within each root, including between external files
and cache. Cross-root renames return EXDEV.

The internal and emulated roots share one in-memory volume with an
8 MiB page budget and 256 entries including the default directories. The
volume uses charged guest pages and disappears when the app exits. The
separate 8 MiB disk overlay still protects the guest's base image.

Files support independent opens, shared duplicate offsets, append, truncate,
sync to guest memory, directory queries, rename, deletion and readback
through already-open descriptors. The package root cannot be removed.
Paths with parent traversal are rejected. Private file handles cannot be
sent to another process or mapped as executable code. Shared mappings of
regular private files alias the charged guest pages. MAP_POPULATE also
accepts a short shared file. Installation stops at the page containing
the last byte. Counter JNI opens two aliases of a four-byte counter,
closes the descriptor, increments through both mappings, unmaps them and
verifies the value through a fresh Java reader. A truncate removes
stale translations before freeing pages. A read-only descriptor cannot
obtain shared write permission via mprotect. Shared external storage
is unavailable. Use a [named profile](#keep-files-between-launches) for
files that should survive a clean exit. There is no
Android lock screen or data encryption here.

### Private file mappings

Android `FileChannel.MapMode.PRIVATE` and native `MAP_PRIVATE` views
start by sharing the file pages. The first write to a page creates a
private 4 KiB copy. The other pages can still see file changes.
A write from a system call such as `pread` follows the same rule.
Neither `msync` nor `MappedByteBuffer.force()` saves those edits.
Use a shared writable mapping or an explicit write to save changes
during the session. `MADV_DONTNEED` discards the affected copies and
the next access reads the file again. Truncating the file removes
complete pages past the new end from every view, including copies.

Counter v28 opens two unaligned Java views across the same page
boundary and verifies independent changes after close and unlink.
Its JNI library maps a read-only descriptor, edits a private page,
checks that the file still contains 42, then discards the edit.
The kernel rejects shared writes on that descriptor and executable
mappings of app data. See the [native checks](ART_MEMFD_0.md#private-file-mappings)
for the physical page counters and signal tests. File remapping and
process cloning remain outside this profile.

The private volume implements POSIX process-owned byte range locks
(F_GETLK, F_SETLK and F_SETLKW). One process owns the volume. Threads
and independent opens share its locks, and closing any ordinary
descriptor for an inode releases them. There are up to 128 ranges per
inode. Multi-process SQLite and cross-process lock contention are out of
scope. The notebook uses the platform SQLiteOpenHelper and WAL with an
ordinary database file in this in-memory namespace.

The Counter exercises Android file I/O, append, sync, atomic replacement,
directory listing, unlink and SharedPreferences XML reload. It reopens the
count file after every change before updating its label. A new run starts
at zero. The runtime checks the disk base before releasing the generated
rootfs and storage images. Set BNDROID_KEEP_RUNTIME_IMAGES=1 to keep them.

## Watching application files

The APK runtime resolves inotify paths against the current package's
temporary roots. Watches track inodes across moves. A directory watch
receives the immediate child's name and paired move cookies. Duplicated
descriptors share the close event. The [poll hub](../../../kernel/src/linux_poll/inotify.rs)
supports blocking and nonblocking read, FIONREAD, poll and epoll, including
edge notifications. A short buffer or a failed user copy leaves the unread
record queued. An instance holds up to 64 watches and 64 pending events
plus an overflow record. No more than 16 instances can be live.

[WatchCheck](../../../fixtures/art-runtime/app/WatchCheck.java) uses
Android FileObserver on its native observer thread. The example writes,
closes, renames and removes a file. The capture check requires the six
named callbacks in order and a drained removal notification. It also
checks that all poll objects and epoll registrations were released.
This covers ordinary file operations. Memory-mapped writes, watches of
system files, recursive watching and vectored inotify reads are outside
the supported paths.

## Local pipes and socket pairs

The [poll hub](../../../kernel/src/linux_poll/local.rs) provides one-way
pipes and anonymous AF_UNIX stream, datagram and sequenced-packet pairs.
The two descriptions share their lifetime across dup and descriptor
transfer. Each receiving endpoint holds up to 16 KiB and at most 64
packet records. Pipe writes through 4096 bytes are atomic. A longer
transfer can return a partial count. The scheduler retains the original
file when a thread blocks. It copies user data only on the caller’s stack.
Poll and epoll observe queued data, shutdown and peer closure.

The Counter uses ParcelFileDescriptor.createPipe with a worker thread,
poll, nonblocking reads, vectored I/O and a duplicated writer. It verifies
the status sent by closeWithError on a reliable pipe and a reply after a
stream half-close. There is no path-based socket server, descriptor
passing over Unix messages or external network adapter.

The [private loopback adapter](APK_BINDING.md#process-private-loopback)
adds IPv4 and IPv6 stream endpoints for applications declaring INTERNET.
Counter v26 exchanges a byte and a reply over each address family,
including half-close. Notebook v7 checks permission denial at socket
creation. With no [explicit mapping](APK_BINDING.md#one-tcp-service) the virtual machine stays offline.

## Native library checks

The native build packages a 16 KiB-aligned NDK arm64-v8a library in the signed
APK. Admission extracts the verified library under the app's read-only
`lib/arm64` directory. `System.loadLibrary` runs through the app class loader
and the original Android linker. The example checks the library path with
`dladdr`, JavaVM identity, UID, function result, executable code, writable
data, read-only relocated data inside PT_GNU_RELRO, and rejection of an RWX
mapping. The app uses the JNI function when its increment button is tapped.

The APK class loader can load the verified libandroid.so,
libjnigraphics.so, libnativewindow.so, libEGL.so, libGLESv1_CM.so,
libGLESv2.so and libGLESv3.so. A successful load does not establish
GPU rendering support. The launch receipt records a digest
of that list. [Counter JNI](../../../fixtures/art-runtime/app/native/lib.rs)
converts the Java AssetManager to an AAssetManager and reads
`assets/counter.txt` from the installed APK. It checks the exact bytes,
end of file and rejection of a missing asset before reporting JNI success.
This does not enable every Android service behind the NDK.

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

## Android 16 SDK application evidence

The unchanged com.android.egg APK had version code 12 and minimum and
target SDK 36. The launch selected com.android.egg.paint.PaintActivity
on display 0. Its two private providers were AndroidX FileProvider and
InitializationProvider. The main thread received down at (160, 800),
move events and up at (560, 800). The canvas showed the continuous
black stroke after release. The HVF capture in check.x6UuZ5 recorded
14 frames, 263,481 Linux calls, zero unknown syscalls, zero bad addresses,
179 Binder submissions, 165 replies, 14 one-way calls and 21 reaped
threads. All five children were reaped and the disk base was unchanged.

An earlier detached preview reached resume and then failed during layout
because the custom View had no Display. The next attempt required the
input method client registration. Both cases were fixed. The software
root also avoids an unusable hardware buffer prewarm. A fatal allocator
diagnostic now fails a run even if a frame reached the display. These
observations cover this Activity on this SDK build. Other entry points
and the full feature set of the original app remain unverified.

The original com.google.android.deskclock version code 76002074 (7.5)
has minimum SDK 23 and target SDK 33. The installed app opened
com.android.deskclock.DeskClock with its own data provider. The
[Clock capture](#original-sdk-clock) in check.ympXvj confirmed
a foreground stopwatch advancing, holding a paused reading, resetting,
then returning from the timer keypad to the clock. It logged 371,897
Linux calls, zero unknown calls, zero bad addresses and 36 reaped
threads. Eight screenshots and the final lifecycle callbacks were recorded.
This run did not set a timer or an alarm. Clock reported missing Play Store,
AppSearch and battery statistics services. A later run with
[temporary AppSearch](../../../user/android-runtime/manager/README.md#temporary-appsearch)
repeated these actions in `check.n45OBi`. Clock opened three sessions
and submitted document batches without its earlier connection errors.

## Earlier local evidence from December 13, 2026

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
