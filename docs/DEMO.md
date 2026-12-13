# Running the mobile demo

The demo is an interactive QEMU system running the Bndroid AArch64 kernel and userspace. It includes a lock screen, Home, All apps, Calculator, Settings, and the bundled AndroidBox Resources-1 APK. The disk uses a writable temporary overlay; closing QEMU discards its changes. Appearance and application state are also session-local.

## Prerequisites

- Rust 1.91.0 with the components and `aarch64-unknown-none` target in `rust-toolchain.toml`.
- `qemu-system-aarch64`, including Cocoa on macOS or GTK on Linux for a window.
- Python 3.10 or newer and the usual Unix shell utilities.

Dependencies must already be installed. Builds run offline, and the included demo APK does not need SDK/JDK tools or a download. Run commands from the repository root.

## Start

```sh
./Bndroid.command --demo desktop
```

Menu option 21 runs the same command. Apple Silicon uses HVF when QEMU provides it. Set `BNDROID_MOBILE_ACCEL=tcg` for software emulation. The script builds a release kernel, starts QEMU, checks guest readiness, and reports its log directory. On macOS the phone window scales to fit the display. Close the window or use Ctrl-C in the launching terminal to exit. The runner stops only the QEMU process it started.

```sh
# Automatically demonstrate the UI, then leave Home ready for interaction.
./scripts/run-mobile-ui.sh --tour

# Run the same checks without a window and exit with a success/failure status.
./scripts/run-mobile-ui.sh --headless

# Reuse the demo build after a successful initial run.
./scripts/run-mobile-ui.sh --skip-build --tour
```

`--help` prints usage without building or launching anything. The demo build lives in `target/mobile-ui-demo-build-hvf` or `target/mobile-ui-demo-build-tcg`, separate from the pure-mobile acceptance profile, so running that gate cannot silently replace the demo's AndroidBox-enabled kernel.

## Controls

Use the mouse as a single touch: hold the left button and drag for a swipe, and click for a tap. Allow a page transition to settle before the next gesture.

| Action | Control |
| --- | --- |
| Unlock | Swipe upward through the lower half of Lock |
| Open an app | Click a Home dock or All apps icon |
| Open All apps | Tap Library or Apps, or swipe upward through the middle of Home |
| Change language | Pull down the shade, or open Settings → Display. Tap English, 简体中文, 日本語 or 한국어. |
| Change appearance | Tap Theme or Colors on Home |
| Back | Drag right from the left edge of an app, below the status bar |
| Return Home | Click the bottom navigation bar |
| Open Overview | Drag upward 240–479 pixels from the bottom bar on the 720×1600 screen |
| Reopen or dismiss | Tap the card for Phone, Messages or Settings to reopen it, or swipe up on it to remove it |
| Home gesture | Drag upward at least 480 pixels from the bottom bar |
| Control Center | Pull down from the top edge to change theme, accent or screen dimming. Swipe up to close |
| Display preferences | Settings → Display |
| Text size / high contrast | Settings → Display → Accessibility |
| AndroidBox | Tap Android on Home, then tap its execution button |

Calculator supports bounded decimal arithmetic, signs, percentages, backspace, and clear-to-recover errors. Phone and Messages remain local previews; they do not place calls or deliver messages. AndroidBox executes only the included bounded APK/DEX/resource subset. This demo does not establish general APK compatibility or physical-phone support.

<p>
  <img width="31%" src="assets/bndroid-alpine-home.png" alt="Home">
  <img width="31%" src="assets/bndroid-alpine-library.png" alt="All apps">
  <img width="31%" src="assets/bndroid-alpine-recent.png" alt="Reopen Settings">
</p>

The desktop tracks one recent identity. Calculator and the bundled demo
run inside Launcher and do not register a separate task. The other
[Android session](milestones/androidbox/APK_PREVIEW.md#phone-gestures)
can pause a running app, show its current screen and resume the same editor.
That session has its own Home and calculator. It keeps the APK and
clipboard inside its Android guest. The offline desktop remains separate.

The wallpaper is an original generated landscape. The renderer samples
a 180×400 RGB texture into the full display. The Android overlay uses a
720×1600 WebP. The [eight SVG icons](../crates/bndr-ui/assets/alpine/icons.svg)
and their two packed atlases are checked in. To regenerate the atlases,
make `@resvg/resvg-js` 2.6.2 available to Node and run
`node scripts/pack-mobile-icons.cjs`. Normal builds do not need Node.

## Language and fonts

Start with `./Bndroid.command --demo desktop --locale ja-JP` or choose
`en-US` (default), `zh-CN` or `ko-KR`. Every choice uses a separate build
directory, including for `--skip-build`. Tapping a language applies it to both
desktop clients for this session. The choice resets when QEMU exits. APK names,
identifiers, and user content retain their original text.

The shell catalog is `crates/bndr-ui/assets/alpine/strings.tsv`. Keep the
English keys unique and add translations in Chinese, Japanese and Korean order.
Run `python3 scripts/pack-mobile-cjk.py /path/to/NotoSansCJK-Regular.ttc`
with freetype-py 2.5.1 to regenerate the 2-bit raster subset when the catalog
changes. The script checks the Android font digest and preserves regional glyph
variants. The bundled subset covers shell strings, not arbitrary CJK input.
Normal offline builds use the checked-in raster and require no font tools.

## Repeatable evidence

Every run gets a separate `target/mobile-ui/demo.*/` directory containing `serial.log` and `qemu.log`, plus build logs when building. A successful tour adds 30 PPM screenshots and `summary.json` with screenshot hashes. The final `MOBILE_UI_DEMO_OK` marker is emitted only after all checks pass.

The tour checks real QMP touch input, committed guest frames, and guest trace evidence:

- Unlock and navigation through Home and All apps.
- Calculator `12 + 7 = 19`, comparing the numeric display against independently entering `19`; division by zero and clear recovery.
- Dark/light and Ocean/Violet changes, large text, and high contrast reaching both Launcher and App; original appearance restored before the end.
- The bundled APK's manifest-selected Activity `onCreate`, compiled resource resolution, and DEX `onTap` result.
- Pulling down the shade, returning from Phone by swiping the edge, opening Overview from Settings and checking the restored controls against the first Settings frame.
- All four language choices reaching both clients, distinct Home labels and a return to the initial language.

These are smoke checks. The existing mobile and AndroidBox gates retain their deeper geometry, damage, identity, and lifecycle assertions:

```sh
python3 scripts/test_mobile_ui_demo.py
./scripts/check-mobile-ui-runtime.sh
./scripts/check-androidbox-dex0.sh  # Requires the local SDK aapt2 oracle.
```

## Troubleshooting

Startup, frame waits, and QMP calls have deadlines. Failures exit nonzero, stop the owned QEMU child, and retain logs with the last diagnostic lines printed in the terminal. A stalled QMP connection, mismatched response, or malformed reply cannot count as success.

- If a dependency is missing, install the listed prerequisites; no installer runs automatically.
- If a reused image has the wrong profile, rerun without `--skip-build`.
- For a display backend error, use `--headless`, or select a locally supported backend with `BNDROID_QEMU_DISPLAY`.
- For a slower host, set a larger positive `BNDROID_QEMU_TIMEOUT_SECONDS` (default 60 seconds per guest wait).
- `BNDROID_MOBILE_TARGET_DIR` selects a build directory. `BNDROID_QMP_SOCKET` can select an unused `.sock` path inside `target/mobile-ui`; existing paths are refused instead of unlinked, and Unix socket length limits are checked.

For example:

```sh
BNDROID_QEMU_TIMEOUT_SECONDS=120 ./scripts/run-mobile-ui.sh --headless
```
