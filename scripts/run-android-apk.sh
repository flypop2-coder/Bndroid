#!/usr/bin/env bash
# Admission and supervised Application startup on a per-run temporary disk.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ "$#" -gt 1 || "${1:-}" == "--help" || "${1:-}" == "-h" ]]; then
  echo "Usage: scripts/run-android-apk.sh [local-signed.apk]"
  echo "Omit the path for the built-in Counter APK. Runs headless with temporary storage."
  echo "BNDROID_ART_ACCEL=hvf selects Apple Silicon acceleration. Default is tcg."
  if [[ "$#" -gt 1 ]]; then exit 2; fi
  exit 0
fi
if [[ "$#" -eq 1 ]]; then
  if [[ ! -f "$1" || ! -r "$1" ]]; then echo "APK is not a readable file: $1" >&2; exit 2; fi
  export BNDROID_APK="$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
fi
cd "$ROOT"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Library/Android/sdk}}"
RUNTIME="${BNDROID_ART_RUNTIME_DIR:-$ROOT/.bndroid/runtime-inputs/framework}"
IMAGE="${BNDROID_ANDROID_IMAGE:-$SDK/system-images/android-36.1/google_apis_playstore/arm64-v8a}"
if ! PYTHONPATH="$ROOT/scripts" python3 - "$RUNTIME/art-provenance.json" <<'PY'
import json
from pathlib import Path
import sys
from android_framework_inputs import apk_inputs_complete
receipt = Path(sys.argv[1])
raise SystemExit(0 if receipt.is_file() and apk_inputs_complete(json.loads(receipt.read_text())) else 1)
PY
then
  echo "Preparing verified runtime inputs from the local Android SDK."
  options=(--include-framework)
  if [[ -f "$RUNTIME/art-provenance.json" ]]; then options+=(--resume-framework); fi
  python3 scripts/extract-bionic-runtime.py --sdk "$SDK" --system-image "$IMAGE" \
    --output "$RUNTIME" "${options[@]}"
  python3 scripts/extract-android-services.py --sdk "$SDK" --runtime "$RUNTIME" --system-image "$IMAGE"
  python3 scripts/extract-activitythread-inputs.py --sdk "$SDK" --runtime "$RUNTIME" \
    --system-image "$IMAGE" --include-apk
fi
export BNDROID_ART_RUNTIME_DIR="$RUNTIME"
export BNDROID_ART_MODE=framework-apk
exec "$ROOT/scripts/check-art-runtime.sh"
