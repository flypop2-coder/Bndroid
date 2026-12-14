#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Library/Android/sdk}}"
TOOLS="$SDK/build-tools/36.1.0"
ANDROID="$SDK/platforms/android-36/android.jar"
OUT="${BNDROID_ART_PROBE_DIR:?missing output directory}"
SOURCE="$ROOT/fixtures/art-runtime/app"
KEYS="$ROOT/fixtures/androidbox-resource-demo"

sign_app() {
  local work="$1" output="$2"
  python3 - "$work" "${3:-include}" <<'PY'
from pathlib import Path
import sys
import zipfile
app = Path(sys.argv[1])
with zipfile.ZipFile(app / "unsigned.apk", "a") as archive:
    archive.writestr(zipfile.ZipInfo("classes.dex"), (app / "dex/classes.dex").read_bytes())
    library = app / "libcounter.so"
    if library.is_file() and sys.argv[2] == "include":
        archive.writestr(zipfile.ZipInfo("lib/arm64-v8a/libcounter.so"), library.read_bytes())
PY
  align_and_sign "$work/unsigned.apk" "$output"
}

align_and_sign() {
  local unsigned="$1" output="$2"
  local aligned="$unsigned.aligned"
  "$TOOLS/zipalign" -P 16 -f 4 "$unsigned" "$aligned"
  "$TOOLS/apksigner" sign --key "$KEYS/test-only-apk-signing-key.pk8" --cert "$KEYS/test-only-apk-signing-cert.pem" \
    --v4-signing-enabled false --out "$output" "$aligned"
}

if [[ "${1:-}" == --permissions ]]; then
  SOURCE="$ROOT/fixtures/art-runtime/permissions"
  mkdir -p "$OUT/classes" "$OUT/dex"
  javac --release 8 -classpath "$ANDROID" -d "$OUT/classes" "$SOURCE/"*.java
  "$TOOLS/d8" --min-api 28 --lib "$ANDROID" --output "$OUT/dex" "$OUT/classes/org/bndroid/permissions/"*.class
  for target in 32 36; do
    "$TOOLS/aapt2" link -I "$ANDROID" -o "$OUT/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
      --min-sdk-version 28 --target-sdk-version "$target"
    sign_app "$OUT" "$OUT/permissions-$target.apk"
  done
  exit 0
fi

if [[ "${1:-}" == --address || "${1:-}" == --relay || "${1:-}" == --expansion || "${1:-}" == --navigation ]]; then
  sample="${1#--}"
  SOURCE="$ROOT/fixtures/art-runtime/$sample"
  mkdir -p "$OUT/generated" "$OUT/classes" "$OUT/dex"
  resources="$SOURCE/res"
  if [[ "$sample" == relay ]]; then
    python3 "$ROOT/scripts/android_relay_tls.py" "$OUT"
    cp -R "$resources/." "$OUT/relay-res/"
    resources="$OUT/relay-res"
  fi
  "$TOOLS/aapt2" compile --dir "$resources" -o "$OUT/res.zip"
  "$TOOLS/aapt2" link -o "$OUT/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    --java "$OUT/generated" -I "$ANDROID" "$OUT/res.zip"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/classes" \
    "$SOURCE/"*.java "$OUT/generated/org/bndroid/$sample/R.java"
  "$TOOLS/d8" --min-api 30 --lib "$ANDROID" --output "$OUT/dex" "$OUT/classes/org/bndroid/$sample/"*.class
  sign_app "$OUT" "$OUT/$sample.apk"
  exit 0
fi

if [[ "${1:-}" == --bill || "${1:-}" == --bill-expanded ]]; then
  source "$ROOT/fixtures/art-runtime/bill/build.sh"
  exit 0
fi

# Optional SDK-only sharing bridge. Input bytes are transferred separately.
if [[ "${1:-}" == --android-transfer ]]; then
  SOURCE="$ROOT/user/android-transfer"
  DIR="$OUT/transfer"
  mkdir -p "$DIR/classes" "$DIR/dex" "$DIR/generated"
  "$TOOLS/aapt2" compile --dir "$SOURCE/res" -o "$DIR/res.zip"
  "$TOOLS/aapt2" link -o "$DIR/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    --java "$DIR/generated" -I "$ANDROID" "$DIR/res.zip"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$DIR/classes" \
    "$SOURCE/"*.java "$DIR/generated/org/bndroid/transfer/R.java"
  "$TOOLS/d8" --min-api 35 --lib "$ANDROID" --output "$DIR/dex" "$DIR/classes/org/bndroid/transfer/"*.class
  sign_app "$DIR" "$OUT/transfer.apk"
  exit 0
fi

# The disposable SDK device uses the native HOME role. Only the artwork
# and locale tables are shared with the custom kernel's display adapter.
if [[ "${1:-}" == --android-home ]]; then
  SOURCE="$ROOT/user/android-home"
  SHARED="$ROOT/user/android-preview"
  mkdir -p "$OUT/home/classes" "$OUT/home/dex"
  "$TOOLS/aapt2" compile --dir "$SOURCE/res" -o "$OUT/home/res.zip"
  "$TOOLS/aapt2" link -o "$OUT/home/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    -A "$SHARED/assets" -I "$ANDROID" "$OUT/home/res.zip"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/home/classes" \
    "$SHARED/Glass.java" "$SHARED/ControlGlyphs.java" "$SHARED/WidgetFace.java" \
    "$SHARED/DeskIcons.java" "$SHARED/PreviewLanguage.java" "$SHARED/CompositionBar.java" \
    "$SHARED/TouchKeyboard.java" "$SHARED/TouchKeys.java" "$SHARED/Pinyin.java" "$SHARED/PinyinData.java" \
    "$SHARED/Kana.java" "$SHARED/Hangul.java" "$SOURCE/"*.java "$OUT/Installed.java"
  "$TOOLS/d8" --min-api 35 --lib "$ANDROID" --output "$OUT/home/dex" "$OUT/home/classes/org/bndroid/preview/"*.class
  sign_app "$OUT/home" "$OUT/home.apk"
  exit 0
fi

# Called only after admission, using the name from the verified APK snapshot.
if [[ "${1:-}" == --preview ]]; then
  mkdir -p "$OUT/preview/classes" "$OUT/preview/dex"
  "$TOOLS/aapt2" link -o "$OUT/preview/unsigned.apk" --manifest "$ROOT/user/android-preview/AndroidManifest.xml" \
    -A "$ROOT/user/android-preview/assets" -I "$ANDROID" --rename-instrumentation-target-package "$2"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/preview/classes" "$ROOT/user/android-preview/"*.java
  "$TOOLS/d8" --min-api 35 --lib "$ANDROID" --output "$OUT/preview/dex" "$OUT/preview/classes/org/bndroid/preview/"*.class
  sign_app "$OUT/preview" "$OUT/preview.apk"
  exit 0
fi

# Build a separate test input with its own language, density and ABI packages.
split=false
if [[ "${1:-}" == --split-counter ]]; then
  split=true
  export BNDROID_APK_NATIVE=1
  unset BNDROID_APK_NOTES BNDROID_APK BNDROID_APK_CRASH_PROBE
fi

device=false
if [[ "${1:-}" == --android-notes ]]; then
  device=true
  export BNDROID_APK_NOTES=1 BNDROID_APK_PICKER=1
else
  mkdir -p "$OUT/stage/classes" "$OUT/stage/dex"
  # app_process needs a DEX entry class. Only the Binder declarations and
  # System.load bridge are emitted here. The implementation is Rust.
  host="$(rustc -vV | awk '/^host:/ {print $2}')"
  CARGO_TARGET_DIR="$ROOT/target/android-runtime" cargo run --quiet --locked \
    --manifest-path "$ROOT/user/android-runtime/Cargo.toml" --target "$host" \
    -p bndroid-stage-loader -- "$OUT/stage/classes/PackageStage.class"
  "$TOOLS/d8" --min-api 35 --lib "$ANDROID" --output "$OUT/stage/dex" "$OUT/stage/classes/PackageStage.class"
fi
if [[ "${BNDROID_APK_NOTES:-}" == 1 ]]; then
  SOURCE="$ROOT/fixtures/art-runtime/notes"
  mkdir -p "$OUT/notes/generated" "$OUT/notes/classes" "$OUT/notes/dex"
  "$TOOLS/aapt2" compile --dir "$SOURCE/res" -o "$OUT/notes/res.zip"
  "$TOOLS/aapt2" link -o "$OUT/notes/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    --java "$OUT/notes/generated" -I "$ANDROID" "$OUT/notes/res.zip"
  verify=false
  persistent=false
  if [[ -n "${BNDROID_APK_PROFILE:-}" ]]; then
    persistent=true
  elif [[ -z "${BNDROID_APK_NOTIFICATIONS:-}" && -z "${BNDROID_APK_PICKER:-}" && -z "${BNDROID_INBOX_CHECK:-}" && "${BNDROID_APK_SCREEN:-}" == --capture && -z "${BNDROID_APK_ENTRY:-}" && -z "${BNDROID_APK_GESTURES:-}" && -z "${BNDROID_APK_PAIR:-}" ]]; then
    verify=true
  fi
  inbox=false
  if [[ "${BNDROID_APK_SCREEN:-}" == --capture && ( "${BNDROID_APK_PAIR:-}" == demo || "${BNDROID_INBOX_CHECK:-}" == 1 ) ]]; then
    inbox=true
  fi
  notices=false
  if [[ "${BNDROID_APK_NOTIFICATIONS:-}" == 1 ]]; then notices=true; fi
  picker=false
  if [[ -n "${BNDROID_APK_PICKER:-}" ]]; then picker=true; fi
  picker_check=false
  if [[ "${BNDROID_APK_PICKER_DEMO:-}" == 1 && "${BNDROID_APK_SCREEN:-}" == --capture ]]; then picker_check=true; fi
  printf 'package org.bndroid.notes; final class BuildConfig { static final boolean CAPTURE = %s, PERSISTENT = %s, INBOX_CHECK = %s, PICKER = %s, PICKER_CHECK = %s, NOTICES = %s, SDK_DEVICE = %s; }\n' \
    "$verify" "$persistent" "$inbox" "$picker" "$picker_check" "$notices" "$device" > "$OUT/notes/generated/BuildConfig.java"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/notes/classes" \
    "$SOURCE/"*.java "$OUT/notes/generated/BuildConfig.java" "$OUT/notes/generated/org/bndroid/notes/R.java"
  "$TOOLS/d8" --min-api 28 --lib "$ANDROID" --output "$OUT/notes/dex" "$OUT/notes/classes/org/bndroid/notes/"*.class
  sign_app "$OUT/notes" "$OUT/notes.apk"
elif [[ -z "${BNDROID_APK:-}" ]]; then
  mkdir -p "$OUT/app/generated" "$OUT/app/classes" "$OUT/app/dex"
  "$TOOLS/aapt2" compile --dir "$SOURCE/res" -o "$OUT/app/res.zip"
  resources=(-A "$SOURCE/assets" "$OUT/app/res.zip")
  if [[ "$split" == true ]]; then
    mkdir "$OUT/split-counter"
    "$TOOLS/aapt2" compile --dir "$SOURCE/split/res" -o "$OUT/app/config.zip"
    resources+=("$OUT/app/config.zip" --split "$OUT/app/en.apk:en" --split "$OUT/app/density.apk:xhdpi")
  fi
  "$TOOLS/aapt2" link -o "$OUT/app/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    --java "$OUT/app/generated" -I "$ANDROID" "${resources[@]}"
  # Keep the application's independent PackageManager check synchronized
  # with the input manifest when a capture protocol changes.
  version=$(python3 - "$SOURCE/AndroidManifest.xml" <<'PY'
import sys
import xml.etree.ElementTree as ET
print(int(ET.parse(sys.argv[1]).getroot().attrib["{http://schemas.android.com/apk/res/android}versionCode"]))
PY
)
  printf 'package org.bndroid.counter; final class BuildConfig { static final long VERSION_CODE = %sL; static final boolean SPLIT = %s; }\n' \
    "$version" "$split" > "$OUT/app/generated/BuildConfig.java"
  math="$SOURCE/java/CounterMath.java"
  if [[ "${BNDROID_APK_NATIVE:-}" == 1 ]]; then
    math="$SOURCE/native/CounterMath.java"
    ndk="${BNDROID_NDK_ROOT:-$SDK/ndk/27.1.12297006}"
    case "$(uname -s)" in
      Darwin) host=darwin-x86_64 ;;
      Linux) host=linux-x86_64 ;;
      *) exit 2 ;;
    esac
    fault=0
    if [[ "${BNDROID_APK_CRASH_PROBE:-}" == 1 ]]; then fault=1; fi
    "$ndk/toolchains/llvm/prebuilt/$host/bin/aarch64-linux-android28-clang" -DBNDROID_CRASH_PROBE="$fault" \
      -O2 -Wall -Wextra -Werror -fPIC -shared -Wl,-z,relro,-z,now,-z,noexecstack \
      -Wl,-z,max-page-size=16384,-z,separate-loadable-segments,-soname,libcounter.so \
      "$SOURCE/native/counter.c" -landroid -ldl -o "$OUT/app/libcounter.so"
  fi
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/app/classes" \
    "$SOURCE/"*.java "$math" "$OUT/app/generated/BuildConfig.java" "$OUT/app/generated/org/bndroid/counter/R.java"
  "$TOOLS/d8" --min-api 28 --lib "$ANDROID" --output "$OUT/app/dex" "$OUT/app/classes/org/bndroid/counter/"*.class
  if [[ "$split" == true ]]; then
    "$TOOLS/aapt2" link -o "$OUT/app/abi.apk" -I "$ANDROID" --version-code "$version" \
      --manifest "$SOURCE/split/AndroidManifest.xml"
    python3 - "$OUT/app" <<'PY'
from pathlib import Path
import sys
import zipfile
folder = Path(sys.argv[1])
with zipfile.ZipFile(folder / "abi.apk", "a") as archive:
    archive.writestr(zipfile.ZipInfo("lib/arm64-v8a/libcounter.so"), (folder / "libcounter.so").read_bytes())
PY
    sign_app "$OUT/app" "$OUT/split-counter/base.apk" separate
    for name in en density abi; do
      align_and_sign "$OUT/app/$name.apk" "$OUT/split-counter/$name.apk"
    done
    echo "SPLIT_COUNTER_DIR=$OUT/split-counter"
  else
    sign_app "$OUT/app" "$OUT/counter.apk"
  fi
fi
