#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Library/Android/sdk}}"
TOOLS="$SDK/build-tools/36.1.0"
ANDROID="$SDK/platforms/android-36/android.jar"
OUT="${BNDROID_ART_PROBE_DIR:?missing output directory}"
SOURCE="$ROOT/fixtures/art-runtime/app"
KEYS="$ROOT/fixtures/androidbox-resource-demo"
mkdir -p "$OUT/stage/classes" "$OUT/stage/dex"
javac --release 8 -classpath "$ANDROID" -d "$OUT/stage/classes" "$ROOT/user/app-manager/java/PackageStage.java"
"$TOOLS/d8" --min-api 35 --lib "$ANDROID" --output "$OUT/stage/dex" "$OUT/stage/classes/"*.class
if [[ -z "${BNDROID_APK:-}" ]]; then
  mkdir -p "$OUT/app/generated" "$OUT/app/classes" "$OUT/app/dex"
  "$TOOLS/aapt2" compile --dir "$SOURCE/res" -o "$OUT/app/res.zip"
  "$TOOLS/aapt2" link -o "$OUT/app/unsigned.apk" --manifest "$SOURCE/AndroidManifest.xml" \
    --java "$OUT/app/generated" -I "$ANDROID" "$OUT/app/res.zip"
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID" -d "$OUT/app/classes" \
    "$SOURCE/"*.java "$OUT/app/generated/org/bndroid/counter/R.java"
  "$TOOLS/d8" --min-api 28 --lib "$ANDROID" --output "$OUT/app/dex" "$OUT/app/classes/org/bndroid/counter/"*.class
  python3 - "$OUT/app" <<'PY'
from pathlib import Path
import sys
import zipfile
app = Path(sys.argv[1])
with zipfile.ZipFile(app / "unsigned.apk", "a") as archive:
    archive.writestr(zipfile.ZipInfo("classes.dex"), (app / "dex/classes.dex").read_bytes())
PY
  "$TOOLS/zipalign" -P 16 -f 4 "$OUT/app/unsigned.apk" "$OUT/app/aligned.apk"
  "$TOOLS/apksigner" sign --key "$KEYS/test-only-apk-signing-key.pk8" --cert "$KEYS/test-only-apk-signing-cert.pem" \
    --v4-signing-enabled false --out "$OUT/counter.apk" "$OUT/app/aligned.apk"
fi
